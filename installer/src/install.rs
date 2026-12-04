use std::path::PathBuf;

use idevice::provider::UsbmuxdProvider;
use isideload::{
    dev::developer_session::DeveloperSession,
    sideload::{
        SideloaderBuilder, TeamSelection,
        application::SpecialApp,
        builder::{ExtensionsBehavior, ExtensionsBehaviorSelection, MaxCertsBehavior},
    },
    util::{
        callbacks::{ExtensionsBehaviorCallbackBox, MaxCertsCallbackBox},
        storage::SideloadingStorage,
    },
};

use crate::{
    account::one_line,
    error::{Failure, Result},
    prompt,
    sidestore::expected_bundle_id,
};

const MACHINE_NAME: &str = "sidestore-installer";

pub fn require_sidestore(special: Option<&SpecialApp>) -> Result<()> {
    match special {
        Some(SpecialApp::SideStore) => Ok(()),
        Some(other) => Err(Failure::new(format!(
            "the downloaded app was recognised as {other}, not SideStore. Nothing more was done. The pinned release in this installer is wrong; update the installer"
        ))),
        None => Err(Failure::new(
            "the downloaded app was not recognised as SideStore. Nothing more was done. The pinned release in this installer is wrong; update the installer",
        )),
    }
}

pub async fn sign_and_install(
    session: DeveloperSession,
    email: &str,
    provider: &UsbmuxdProvider,
    ipa: PathBuf,
    storage: Box<dyn SideloadingStorage>,
) -> Result<String> {
    let max_certs: MaxCertsCallbackBox = Box::new(|certs| Box::pin(async move { Ok(prompt::certificates_to_revoke(&certs)) }));
    let mut sideloader = SideloaderBuilder::<MaxCertsCallbackBox, ExtensionsBehaviorCallbackBox>::new(session, email.to_string())
        .team_selection(TeamSelection::PromptOnce(prompt::pick_team))
        .max_certs_behavior(MaxCertsBehavior::Prompt(max_certs))
        .extensions_behavior(ExtensionsBehaviorSelection::Fixed(ExtensionsBehavior::ReuseMain))
        .storage(storage)
        .machine_name(MACHINE_NAME.to_string())
        .build();
    let failed = |report: rootcause::Report| {
        Failure::new(format!(
            "signing or installing SideStore failed ({}). Unlock the iPhone, keep it plugged in, and rerun; rerunning is safe",
            one_line(&report)
        ))
    };
    let special = sideloader
        .install_app(provider, ipa, true, None::<fn(f32) -> std::future::Ready<()>>, None)
        .await
        .map_err(failed)?;
    require_sidestore(special.as_ref())?;
    let team = sideloader.get_team().await.map_err(failed)?;
    Ok(expected_bundle_id(&team.team_id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_sidestore_result_is_accepted() {
        assert!(require_sidestore(Some(&SpecialApp::SideStore)).is_ok());
    }

    #[test]
    fn another_app_or_an_unrecognised_one_is_a_clear_failure() {
        let other = require_sidestore(Some(&SpecialApp::AltStore)).unwrap_err().to_string();
        assert!(other.contains("AltStore") && other.contains("not SideStore"), "{other}");
        let none = require_sidestore(None).unwrap_err().to_string();
        assert!(none.contains("not recognised"), "{none}");
    }
}
