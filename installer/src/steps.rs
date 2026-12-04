use crate::release::ALTUNE_SOURCE_URL;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeveloperMode {
    On,
    Off,
    Unknown,
}

pub struct Remaining {
    pub certificate_trusted: bool,
    pub developer_mode: DeveloperMode,
}

pub const TRUST_STEP: &str = "Trust the developer certificate: Settings, General, VPN & Device Management, tap your Apple ID under Developer App, then Trust.";

pub fn phone_steps(remaining: &Remaining) -> Vec<String> {
    let mut steps = Vec::new();
    if !remaining.certificate_trusted {
        steps.push(TRUST_STEP.to_string());
    }
    if remaining.developer_mode != DeveloperMode::On {
        steps.push("Turn on Developer Mode: Settings, Privacy & Security, Developer Mode, On. The phone restarts; tap Turn On after it boots.".to_string());
    }
    steps.push("Install LocalDevVPN from the App Store, open it, and tap Connect. Leave it connected.".to_string());
    steps.push("Open SideStore and sign in with the same Apple ID.".to_string());
    steps.push(format!("In SideStore: Sources, +, {ALTUNE_SOURCE_URL}, then install Altune."));
    steps.push("Open the Shortcut link you were sent and add it. Then create the daily automation as the checklist says.".to_string());
    steps
}

pub fn render(steps: &[String]) -> String {
    steps
        .iter()
        .enumerate()
        .map(|(i, step)| format!("  {}. {step}", i + 1))
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn steps(trusted: bool, mode: DeveloperMode) -> Vec<String> {
        phone_steps(&Remaining {
            certificate_trusted: trusted,
            developer_mode: mode,
        })
    }

    #[test]
    fn when_everything_worked_only_the_phone_only_steps_remain() {
        let s = steps(true, DeveloperMode::On);
        assert_eq!(s.len(), 4);
        assert!(s[0].starts_with("Install LocalDevVPN"));
        assert!(s[1].starts_with("Open SideStore"));
        assert!(s[2].contains("https://sidestore.altune.app/apps.json"));
        assert!(s[3].contains("Shortcut"));
    }

    #[test]
    fn a_failed_trust_puts_the_manual_trust_steps_first() {
        let s = steps(false, DeveloperMode::On);
        assert_eq!(s[0], TRUST_STEP);
        assert!(s[0].contains("VPN & Device Management") && s[0].contains("Trust"));
    }

    #[test]
    fn developer_mode_that_is_off_or_unknown_is_listed_and_on_is_not() {
        for mode in [DeveloperMode::Off, DeveloperMode::Unknown] {
            assert!(steps(true, mode).iter().any(|s| s.contains("Privacy & Security, Developer Mode")));
        }
        assert!(!steps(true, DeveloperMode::On).iter().any(|s| s.contains("Developer Mode")));
    }

    #[test]
    fn steps_are_numbered_from_one_in_order() {
        let text = render(&steps(false, DeveloperMode::Off));
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 6);
        for (i, line) in lines.iter().enumerate() {
            assert!(line.starts_with(&format!("  {}. ", i + 1)), "{line}");
        }
    }
}
