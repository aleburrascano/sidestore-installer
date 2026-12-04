use std::collections::HashMap;

use idevice::{
    IdeviceService, afc::opcode::AfcFopenMode, house_arrest::HouseArrestClient,
    installation_proxy::InstallationProxyClient, provider::IdeviceProvider, usbmuxd::UsbmuxdAddr,
};

use crate::error::{Failure, Result};

const APP_NAME: &str = "SideStore";
const BASE_BUNDLE_ID: &str = "com.SideStore.SideStore";

pub const PAIRING_FILES: [&str; 2] = ["ALTPairingFile.mobiledevicepairing", "PairingFile_Lockdown.plist"];

pub fn expected_bundle_id(team_id: &str) -> String {
    format!("{BASE_BUNDLE_ID}.{team_id}")
}

fn names_sidestore(info: &plist::Value) -> bool {
    let Some(dict) = info.as_dictionary() else {
        return false;
    };
    ["CFBundleName", "CFBundleDisplayName"]
        .iter()
        .any(|key| dict.get(key).and_then(|v| v.as_string()) == Some(APP_NAME))
}

pub fn resolve_bundle_id(apps: &HashMap<String, plist::Value>, expected: &str) -> Result<String> {
    if apps.contains_key(expected) {
        return Ok(expected.to_string());
    }
    let prefix = format!("{BASE_BUNDLE_ID}.");
    let mut look_alikes: Vec<&str> = apps
        .iter()
        .filter(|(id, info)| id.starts_with(&prefix) || names_sidestore(info))
        .map(|(id, _)| id.as_str())
        .collect();
    look_alikes.sort_unstable();
    let found = if look_alikes.is_empty() {
        "no app that looks like SideStore is installed".to_string()
    } else {
        format!(
            "these look like SideStore but belong to another team or source, so they were left alone: {}",
            look_alikes.join(", ")
        )
    };
    Err(Failure::new(format!(
        "SideStore ({expected}) is not on the iPhone after the install, and {found}. Rerun this installer; rerunning is safe"
    )))
}

pub fn pairing_plist(record_xml: &[u8], udid: &str) -> Result<Vec<u8>> {
    let mut record: plist::Dictionary = plist::from_bytes(record_xml)
        .map_err(|e| Failure::new(format!("the pair record is not a valid plist ({e}). Unpair and pair again (rerun this installer after 'Reset Location & Privacy' on the iPhone)")))?;
    for key in ["HostID", "HostPrivateKey", "HostCertificate", "RootCertificate"] {
        if !record.contains_key(key) {
            return Err(Failure::new(format!(
                "the pair record has no {key}. Unpair and pair again (Settings, General, Transfer or Reset iPhone, Reset, Reset Location & Privacy), then rerun"
            )));
        }
    }
    record.insert("UDID".to_string(), plist::Value::String(udid.to_string()));
    let mut out = Vec::new();
    plist::to_writer_xml(&mut out, &record).map_err(|e| Failure::new(format!("cannot write the pairing file ({e})")))?;
    Ok(out)
}

pub async fn pairing_bytes(addr: &UsbmuxdAddr, udid: &str) -> Result<Vec<u8>> {
    let record = addr
        .connect(0)
        .await
        .map_err(|e| Failure::new(format!("cannot talk to usbmuxd ({e}). {}", crate::device::usbmuxd_help())))?
        .get_pair_record(udid)
        .await
        .map_err(|e| Failure::new(format!("usbmuxd has no pair record for this iPhone ({e}). Rerun this installer to pair it")))?
        .serialize()
        .map_err(|e| Failure::new(format!("cannot read the pair record ({e})")))?;
    pairing_plist(&record, udid)
}

pub async fn installed_bundle_id(provider: &dyn IdeviceProvider, expected: &str) -> Result<String> {
    let device = |e: idevice::IdeviceError| Failure::new(format!("cannot list the apps on the iPhone ({e}). Unlock it and rerun"));
    let mut proxy = InstallationProxyClient::connect(provider).await.map_err(device)?;
    let exact = proxy.get_apps(Some("User"), Some(vec![expected.to_string()])).await.map_err(device)?;
    if exact.contains_key(expected) {
        return Ok(expected.to_string());
    }
    let all = proxy.get_apps(Some("User"), None).await.map_err(device)?;
    resolve_bundle_id(&all, expected)
}

pub async fn place_pairing_file(provider: &dyn IdeviceProvider, bundle_id: &str, pairing: &[u8]) -> Result<()> {
    let device = |what: &str| {
        let what = what.to_string();
        move |e: idevice::IdeviceError| {
            Failure::new(format!(
                "cannot put the pairing file into SideStore ({what}: {e}). Unlock the iPhone and rerun; rerunning is safe"
            ))
        }
    };
    let mut afc = HouseArrestClient::connect(provider)
        .await
        .map_err(device("house arrest"))?
        .vend_documents(bundle_id)
        .await
        .map_err(device("opening SideStore's Documents"))?;
    for name in PAIRING_FILES {
        let mut file = afc
            .open(format!("/Documents/{name}"), AfcFopenMode::Wr)
            .await
            .map_err(device("opening the file"))?;
        file.write_entire(pairing).await.map_err(device("writing the file"))?;
        file.close().await.map_err(device("closing the file"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXPECTED: &str = "com.SideStore.SideStore.ABCDE12345";

    fn info(keys: &[(&str, &str)]) -> plist::Value {
        let mut dict = plist::Dictionary::new();
        for (key, value) in keys {
            dict.insert(key.to_string(), plist::Value::String(value.to_string()));
        }
        plist::Value::Dictionary(dict)
    }

    fn real_ipa_info(bundle_id: &str) -> plist::Value {
        info(&[("CFBundleIdentifier", bundle_id), ("CFBundleName", "SideStore")])
    }

    fn apps(entries: Vec<(&str, plist::Value)>) -> HashMap<String, plist::Value> {
        entries.into_iter().map(|(id, v)| (id.to_string(), v)).collect()
    }

    fn record(keys: &[&str]) -> Vec<u8> {
        let mut dict = plist::Dictionary::new();
        for key in keys {
            dict.insert(key.to_string(), plist::Value::String(format!("value-of-{key}")));
        }
        let mut out = Vec::new();
        plist::to_writer_xml(&mut out, &dict).unwrap();
        out
    }

    const FULL: [&str; 5] = ["HostID", "HostPrivateKey", "HostCertificate", "RootCertificate", "SystemBUID"];

    #[test]
    fn the_expected_id_is_the_base_id_plus_the_team() {
        assert_eq!(expected_bundle_id("ABCDE12345"), EXPECTED);
    }

    #[test]
    fn the_installed_id_is_found_when_the_app_has_no_display_name_like_the_real_ipa() {
        let all = apps(vec![(EXPECTED, real_ipa_info(EXPECTED)), ("com.example.other", info(&[("CFBundleName", "Other")]))]);
        assert_eq!(resolve_bundle_id(&all, EXPECTED).unwrap(), EXPECTED);
    }

    #[test]
    fn the_expected_id_wins_over_look_alikes() {
        let all = apps(vec![
            (EXPECTED, real_ipa_info(EXPECTED)),
            ("com.imposter.app", info(&[("CFBundleName", "SideStore")])),
        ]);
        assert_eq!(resolve_bundle_id(&all, EXPECTED).unwrap(), EXPECTED);
    }

    #[test]
    fn a_sidestore_from_another_team_is_never_used_and_is_listed_in_the_error() {
        let other = "com.SideStore.SideStore.OTHERTEAM1";
        let all = apps(vec![(other, real_ipa_info(other)), ("org.custom.id", info(&[("CFBundleName", "SideStore")]))]);
        let err = resolve_bundle_id(&all, EXPECTED).unwrap_err().to_string();
        assert!(err.contains(EXPECTED) && err.contains(other) && err.contains("org.custom.id") && err.contains("left alone"), "{err}");
    }

    #[test]
    fn no_sidestore_at_all_is_an_error_that_says_to_rerun() {
        let all = apps(vec![("com.example.other", info(&[("CFBundleName", "Other")]))]);
        let err = resolve_bundle_id(&all, EXPECTED).unwrap_err().to_string();
        assert!(err.contains("not on the iPhone") && err.contains("Rerun") && err.contains(EXPECTED) && err.contains("no app that looks like"), "{err}");
    }

    #[test]
    fn the_pairing_plist_is_the_pair_record_plus_a_udid_key() {
        let out = pairing_plist(&record(&FULL), "00008030-001234567890802E").unwrap();
        let parsed: plist::Dictionary = plist::from_bytes(&out).unwrap();
        assert_eq!(parsed.get("UDID").and_then(|v| v.as_string()), Some("00008030-001234567890802E"));
        for key in FULL {
            assert_eq!(parsed.get(key).and_then(|v| v.as_string()), Some(format!("value-of-{key}").as_str()), "{key}");
        }
        assert_eq!(parsed.len(), FULL.len() + 1);
    }

    #[test]
    fn an_existing_udid_in_the_record_is_replaced_not_duplicated() {
        let mut keys = FULL.to_vec();
        keys.push("UDID");
        let out = pairing_plist(&record(&keys), "NEW").unwrap();
        let parsed: plist::Dictionary = plist::from_bytes(&out).unwrap();
        assert_eq!(parsed.get("UDID").and_then(|v| v.as_string()), Some("NEW"));
    }

    #[test]
    fn a_record_missing_the_private_key_is_refused_with_the_key_named() {
        let err = pairing_plist(&record(&["HostID", "HostCertificate", "RootCertificate"]), "U").unwrap_err().to_string();
        assert!(err.contains("HostPrivateKey"), "{err}");
    }

    #[test]
    fn something_that_is_not_a_plist_is_refused() {
        assert!(pairing_plist(b"not a plist", "U").is_err());
    }

    #[test]
    fn both_files_sidestore_reads_from_the_pair_record_are_written() {
        assert_eq!(PAIRING_FILES, ["ALTPairingFile.mobiledevicepairing", "PairingFile_Lockdown.plist"]);
    }
}
