use idevice::{IdeviceService, amfi::AmfiClient, provider::IdeviceProvider};

use crate::steps::DeveloperMode;

pub async fn reveal_if_off(provider: &dyn IdeviceProvider) -> (DeveloperMode, String) {
    let mut amfi = match AmfiClient::connect(provider).await {
        Ok(amfi) => amfi,
        Err(e) => return (DeveloperMode::Unknown, format!("could not reach the iPhone's Developer Mode service ({e})")),
    };
    match amfi.get_developer_mode_status().await {
        Ok(true) => (DeveloperMode::On, "Developer Mode is already on".to_string()),
        Ok(false) => match amfi.reveal_developer_mode_option_in_ui().await {
            Ok(()) => (DeveloperMode::Off, "Developer Mode is off; its switch is now visible in Settings".to_string()),
            Err(e) => (DeveloperMode::Off, format!("Developer Mode is off, and the iPhone would not show its switch ({e})")),
        },
        Err(e) => (DeveloperMode::Unknown, format!("could not read the Developer Mode status ({e}); it only exists on iOS 16 and later")),
    }
}
