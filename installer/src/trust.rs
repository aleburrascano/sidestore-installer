use std::time::SystemTime;

use idevice::{IdeviceService, amfi::AmfiClient, misagent::MisagentClient, provider::IdeviceProvider};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    pub uuid: String,
    pub name: String,
    pub app_id: String,
    pub teams: Vec<String>,
    pub expires: Option<SystemTime>,
}

pub fn parse_profile(raw: &[u8]) -> Option<Profile> {
    let start = raw.windows(5).position(|w| w == b"<?xml")?;
    let end_tag = b"</plist>";
    let end = raw.windows(end_tag.len()).rposition(|w| w == end_tag)? + end_tag.len();
    let dict: plist::Dictionary = plist::from_bytes(raw.get(start..end)?).ok()?;
    let teams = dict
        .get("TeamIdentifier")?
        .as_array()?
        .iter()
        .filter_map(|v| v.as_string().map(str::to_string))
        .collect();
    Some(Profile {
        uuid: dict.get("UUID")?.as_string()?.to_string(),
        name: dict.get("Name").and_then(|v| v.as_string()).unwrap_or_default().to_string(),
        app_id: dict
            .get("Entitlements")?
            .as_dictionary()?
            .get("application-identifier")?
            .as_string()?
            .to_string(),
        teams,
        expires: dict.get("ExpirationDate").and_then(|v| v.as_date()).map(SystemTime::from),
    })
}

pub fn select_for_app<'a>(profiles: &'a [Profile], bundle_id: &str) -> Option<&'a Profile> {
    profiles
        .iter()
        .filter(|p| p.teams.iter().any(|team| p.app_id == format!("{team}.{bundle_id}")))
        .max_by_key(|p| p.expires)
}

pub async fn trust_signer(provider: &dyn IdeviceProvider, bundle_id: &str) -> Result<String, String> {
    let mut misagent = MisagentClient::connect(provider)
        .await
        .map_err(|e| format!("cannot read the iPhone's provisioning profiles ({e})"))?;
    let raw = misagent
        .copy_all()
        .await
        .map_err(|e| format!("cannot list the iPhone's provisioning profiles ({e})"))?;
    let profiles: Vec<Profile> = raw.iter().filter_map(|p| parse_profile(p)).collect();
    let profile = select_for_app(&profiles, bundle_id)
        .ok_or_else(|| format!("the iPhone has no provisioning profile for {bundle_id} (checked {} profiles)", profiles.len()))?;
    let mut amfi = AmfiClient::connect(provider)
        .await
        .map_err(|e| format!("cannot reach the iPhone's trust service ({e})"))?;
    match amfi.trust_app_signer(profile.uuid.clone()).await {
        Ok(true) => Ok(profile.name.clone()),
        Ok(false) => Err("the iPhone answered but did not mark the developer as trusted".to_string()),
        Err(e) => Err(format!("the iPhone refused the trust request ({e})")),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn profile_bytes(uuid: &str, app_id: &str, team: &str, expires: &str) -> Vec<u8> {
        let xml = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>UUID</key><string>{uuid}</string>
<key>Name</key><string>iOS Team Provisioning Profile: {app_id}</string>
<key>TeamIdentifier</key><array><string>{team}</string></array>
<key>ExpirationDate</key><date>{expires}</date>
<key>Entitlements</key><dict><key>application-identifier</key><string>{app_id}</string></dict>
</dict></plist>"#
        );
        let mut raw = vec![0x30, 0x82, 0x0a, 0xbc, 0x06, 0x09, 0x2a, 0x86, 0x48];
        raw.extend_from_slice(xml.as_bytes());
        raw.extend_from_slice(&[0xa0, 0x82, 0x01, 0x00, 0x30, 0x0d]);
        raw
    }

    fn parsed(uuid: &str, app_id: &str, team: &str, expires: &str) -> Profile {
        parse_profile(&profile_bytes(uuid, app_id, team, expires)).unwrap()
    }

    #[test]
    fn a_profile_is_read_out_of_its_signed_wrapper() {
        let p = parsed("UUID-1", "ABCDE12345.com.SideStore.SideStore.ABCDE12345", "ABCDE12345", "2026-12-11T10:00:00Z");
        assert_eq!(p.uuid, "UUID-1");
        assert_eq!(p.app_id, "ABCDE12345.com.SideStore.SideStore.ABCDE12345");
        assert_eq!(p.teams, vec!["ABCDE12345".to_string()]);
        assert_eq!(p.expires, Some(SystemTime::UNIX_EPOCH + Duration::from_secs(1_796_983_200)));
    }

    #[test]
    fn bytes_that_hold_no_profile_are_skipped_not_fatal() {
        assert!(parse_profile(b"").is_none());
        assert!(parse_profile(b"\x30\x82 no xml here").is_none());
        assert!(parse_profile(b"<?xml version=\"1.0\"?><plist><dict></dict></plist>").is_none());
    }

    #[test]
    fn only_the_profile_for_the_installed_app_and_team_matches() {
        let wanted = parsed("MINE", "ABCDE12345.com.SideStore.SideStore.ABCDE12345", "ABCDE12345", "2026-12-11T10:00:00Z");
        let other_app = parsed("OTHER", "ABCDE12345.com.example.app", "ABCDE12345", "2027-01-01T00:00:00Z");
        let other_team = parsed("TEAM", "ZZZZZ99999.com.SideStore.SideStore.ABCDE12345", "ABCDE12345", "2027-01-01T00:00:00Z");
        let all = [other_app, other_team, wanted];
        let picked = select_for_app(&all, "com.SideStore.SideStore.ABCDE12345").unwrap();
        assert_eq!(picked.uuid, "MINE");
    }

    #[test]
    fn a_suffix_of_the_bundle_id_does_not_match() {
        let p = parsed("X", "ABCDE12345.xcom.SideStore.SideStore.ABCDE12345", "ABCDE12345", "2027-01-01T00:00:00Z");
        assert!(select_for_app(&[p], "com.SideStore.SideStore.ABCDE12345").is_none());
    }

    #[test]
    fn the_newest_profile_wins_when_several_match() {
        let id = "ABCDE12345.com.SideStore.SideStore.ABCDE12345";
        let old = parsed("OLD", id, "ABCDE12345", "2026-12-01T00:00:00Z");
        let new = parsed("NEW", id, "ABCDE12345", "2026-12-08T00:00:00Z");
        let all = [old, new];
        assert_eq!(select_for_app(&all, "com.SideStore.SideStore.ABCDE12345").unwrap().uuid, "NEW");
    }

    #[test]
    fn no_profiles_means_no_match() {
        assert!(select_for_app(&[], "com.SideStore.SideStore.X").is_none());
    }
}
