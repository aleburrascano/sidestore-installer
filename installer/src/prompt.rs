use std::io::{BufRead, Write};

use isideload::{
    auth::apple_account::{TwoFactorCallbackParams, TwoFactorCallbackResponse},
    dev::{certificates::DevelopmentCertificate, teams::DeveloperTeam},
};
use rootcause::Report;

use crate::error::{Failure, Result};

fn read_line(prompt: &str) -> Result<String> {
    print!("{prompt}");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    let read = std::io::stdin()
        .lock()
        .read_line(&mut line)
        .map_err(|e| Failure::new(format!("cannot read your answer ({e}). Run the installer in a normal terminal")))?;
    if read == 0 {
        return Err(Failure::new("input was closed before you answered. Run the installer in a terminal where you can type"));
    }
    Ok(line.trim().to_string())
}

pub fn valid_email(text: &str) -> bool {
    let Some((user, domain)) = text.split_once('@') else {
        return false;
    };
    !user.is_empty() && domain.contains('.') && !text.chars().any(char::is_whitespace)
}

pub fn ask_email() -> Result<String> {
    for _ in 0..3 {
        let email = read_line("Apple ID email (the one made for sideloading): ")?;
        if valid_email(&email) {
            return Ok(email.to_lowercase());
        }
        println!("That is not an email address. Type it like name@example.com.");
    }
    Err(Failure::new("no valid email was given. Rerun and type the Apple ID email"))
}

pub fn ask_password() -> Result<String> {
    let password = rpassword::prompt_password("Apple ID password (hidden): ")
        .map_err(|e| Failure::new(format!("cannot read the password ({e}). Run the installer in a normal terminal")))?;
    if password.is_empty() {
        return Err(Failure::new("the password was empty. Rerun and type the Apple ID password"));
    }
    Ok(password)
}

pub fn two_factor_text(params: &TwoFactorCallbackParams) -> String {
    let mut text = String::new();
    if let Some(error) = &params.last_error {
        text.push_str(&format!("Apple said: {error}\n"));
    }
    if params.unknown {
        text.push_str("Apple could not use the last method. Type d to get a code on your trusted Apple devices.");
    } else if params.sms {
        let number = params
            .selected_number_id
            .and_then(|id| params.numbers.iter().find(|n| n.id == id))
            .map(|n| n.number_with_dial_code.as_str())
            .unwrap_or("your phone number");
        text.push_str(&format!(
            "Apple texted a 6-digit code to {number}. Type it, or type d to get the code on your trusted Apple devices instead (preferred)."
        ));
    } else {
        text.push_str("Type the 6-digit code shown on your trusted Apple device (type r to send it again).");
    }
    text
}

pub fn parse_two_factor(input: &str, params: &TwoFactorCallbackParams) -> std::result::Result<TwoFactorCallbackResponse, String> {
    let answer = input.trim().to_lowercase();
    match answer.as_str() {
        "" => Err("Nothing typed. Type the 6-digit code, or d for a code on your trusted devices.".to_string()),
        "d" => Ok(TwoFactorCallbackResponse::SendToDevices),
        "r" if params.unknown => Err("Type d first, so Apple knows where to send the code.".to_string()),
        "r" => Ok(TwoFactorCallbackResponse::ResendCode),
        _ => {
            let digits: String = answer.chars().filter(|c| !c.is_whitespace() && *c != '-').collect();
            if digits.len() == 6 && digits.chars().all(|c| c.is_ascii_digit()) {
                Ok(TwoFactorCallbackResponse::SubmitCode(digits))
            } else {
                Err("A code is 6 digits. Type it again, or d for a code on your trusted devices.".to_string())
            }
        }
    }
}

pub async fn ask_two_factor(params: TwoFactorCallbackParams) -> std::result::Result<TwoFactorCallbackResponse, Report> {
    println!("{}", two_factor_text(&params));
    loop {
        let line = match read_line("Code: ") {
            Ok(line) => line,
            Err(_) => return Ok(TwoFactorCallbackResponse::Abort),
        };
        match parse_two_factor(&line, &params) {
            Ok(response) => return Ok(response),
            Err(message) => println!("{message}"),
        }
    }
}

pub fn parse_numbers(input: &str, count: usize) -> std::result::Result<Vec<usize>, String> {
    let mut picked = Vec::new();
    for token in input.split(|c: char| c == ',' || c.is_whitespace()).filter(|t| !t.is_empty()) {
        match token.parse::<usize>() {
            Ok(n) if (1..=count).contains(&n) => picked.push(n - 1),
            _ => return Err(format!("'{token}' is not a number from 1 to {count}. Type numbers like 1 or 1,2 or 1 2.")),
        }
    }
    if picked.is_empty() {
        return Err(format!("No number found. Type numbers from 1 to {count}, like 1 or 1,2 or 1 2."));
    }
    picked.sort_unstable();
    picked.dedup();
    Ok(picked)
}

pub fn is_yes(answer: &str) -> bool {
    matches!(answer.trim().to_lowercase().as_str(), "y" | "yes")
}

#[allow(clippy::ptr_arg)]
pub fn pick_team(teams: &Vec<DeveloperTeam>) -> Option<String> {
    println!("This Apple ID has several developer teams. Pick the one to sign with:");
    for (index, team) in teams.iter().enumerate() {
        println!("  {}: {} ({})", index + 1, team.name.as_deref().unwrap_or("unnamed"), team.team_id);
    }
    loop {
        let answer = read_line("Team number (empty to stop): ").ok()?;
        if answer.is_empty() {
            return None;
        }
        match parse_numbers(&answer, teams.len()) {
            Ok(picked) if picked.len() == 1 => return Some(teams[picked[0]].team_id.clone()),
            Ok(_) => println!("Pick exactly one team."),
            Err(message) => println!("{message}"),
        }
    }
}

pub fn certificate_line(number: usize, cert: &DevelopmentCertificate) -> String {
    let expires = cert
        .expiration_date
        .as_ref()
        .map(|d| d.to_xml_format())
        .unwrap_or_else(|| "unknown".to_string());
    format!(
        "  {number}: {} | serial {} | made on {} | expires {expires}",
        cert.name.as_deref().unwrap_or("unnamed"),
        cert.serial_number.as_deref().unwrap_or("unknown"),
        cert.machine_name.as_deref().unwrap_or("an unknown computer"),
    )
}

pub fn certificates_to_revoke(certs: &[DevelopmentCertificate]) -> Option<Vec<String>> {
    println!("This Apple ID already has the maximum number of development certificates.");
    println!("To continue, revoke at least one. Apps signed with a revoked certificate stop opening until they are installed again.");
    for (index, cert) in certs.iter().enumerate() {
        println!("{}", certificate_line(index + 1, cert));
    }
    loop {
        let answer = read_line("Numbers to revoke, like 1 or 1,2 (empty to stop): ").ok()?;
        if answer.is_empty() {
            return None;
        }
        let picked = match parse_numbers(&answer, certs.len()) {
            Ok(picked) => picked,
            Err(message) => {
                println!("{message}");
                continue;
            }
        };
        let serials: Vec<String> = picked.iter().filter_map(|i| certs[*i].serial_number.clone()).collect();
        if serials.len() != picked.len() {
            println!("One of those certificates has no serial number, so it cannot be revoked from here. Pick others, or revoke it at https://developer.apple.com/account.");
            continue;
        }
        println!("These will be revoked:");
        for i in &picked {
            println!("{}", certificate_line(i + 1, &certs[*i]));
        }
        let confirmed = read_line("Revoke them? [y/N]: ").ok()?;
        if is_yes(&confirmed) {
            return Some(serials);
        }
        println!("Nothing was revoked. Pick again.");
    }
}

#[cfg(test)]
mod tests {
    use isideload::auth::apple_account::TrustedNumber;

    use super::*;

    fn params(unknown: bool, sms: bool) -> TwoFactorCallbackParams {
        TwoFactorCallbackParams {
            last_error: None,
            unknown,
            sms,
            numbers: vec![TrustedNumber {
                number_with_dial_code: "+1 (514) 555-0100".to_string(),
                last_two_digits: "00".to_string(),
                push_mode: "sms".to_string(),
                id: 3,
            }],
            selected_number_id: sms.then_some(3),
        }
    }

    #[test]
    fn emails_need_a_user_a_dotted_domain_and_no_spaces() {
        assert!(valid_email("a@b.co"));
        for bad in ["", "ab.co", "@b.co", "a@b", "a b@c.co", "a@b .co"] {
            assert!(!valid_email(bad), "{bad}");
        }
    }

    #[test]
    fn a_six_digit_code_is_submitted_with_spaces_and_dashes_removed() {
        for input in ["123456", " 123 456 ", "123-456\n"] {
            match parse_two_factor(input, &params(false, false)).unwrap() {
                TwoFactorCallbackResponse::SubmitCode(code) => assert_eq!(code, "123456"),
                other => panic!("{other:?}"),
            }
        }
    }

    #[test]
    fn a_wrong_length_or_non_digit_code_is_asked_again_not_sent_to_apple() {
        for input in ["", "12345", "1234567", "abcdef", "12345a"] {
            assert!(parse_two_factor(input, &params(false, false)).is_err(), "{input}");
        }
    }

    #[test]
    fn d_asks_for_a_code_on_the_devices_and_r_resends() {
        assert!(matches!(parse_two_factor("D", &params(false, true)), Ok(TwoFactorCallbackResponse::SendToDevices)));
        assert!(matches!(parse_two_factor("r", &params(false, false)), Ok(TwoFactorCallbackResponse::ResendCode)));
    }

    #[test]
    fn resend_is_refused_until_a_method_is_chosen() {
        assert!(parse_two_factor("r", &params(true, false)).is_err());
    }

    #[test]
    fn the_text_prefers_trusted_devices_and_names_the_sms_number() {
        assert!(two_factor_text(&params(false, false)).contains("trusted Apple device"));
        let sms = two_factor_text(&params(false, true));
        assert!(sms.contains("+1 (514) 555-0100") && sms.contains("preferred"), "{sms}");
        assert!(two_factor_text(&params(true, false)).contains("Type d"));
    }

    #[test]
    fn a_previous_error_is_shown_before_the_instruction() {
        let mut p = params(false, false);
        p.last_error = Some("-21669 - Incorrect verification code".to_string());
        assert!(two_factor_text(&p).starts_with("Apple said: -21669"));
    }

    #[test]
    fn numbers_are_one_based_sorted_and_deduplicated_with_commas_or_spaces() {
        assert_eq!(parse_numbers("2, 1,2", 3), Ok(vec![0, 1]));
        assert_eq!(parse_numbers("1 2", 2), Ok(vec![0, 1]));
        assert_eq!(parse_numbers("1,2", 2), Ok(vec![0, 1]));
        assert_eq!(parse_numbers(" 3 ", 3), Ok(vec![2]));
    }

    #[test]
    fn anything_unparsable_or_out_of_range_is_an_error_naming_the_bad_part_never_a_partial_pick() {
        for bad in ["1 x", "0", "3", "1,4", "-1", "1.5", "one"] {
            let err = parse_numbers(bad, 2).unwrap_err();
            assert!(err.contains("not a number from 1 to 2"), "{bad}: {err}");
        }
    }

    #[test]
    fn an_input_with_no_numbers_is_an_error_never_an_empty_pick() {
        for empty in [",", "  ", ", ,", "\t", ""] {
            let err = parse_numbers(empty, 2).unwrap_err();
            assert!(err.starts_with("No number found"), "{empty:?}: {err}");
        }
    }

    #[test]
    fn only_y_or_yes_confirms_a_revoke() {
        assert!(is_yes("y") && is_yes(" YES\n"));
        for no in ["", "n", "no", "yep", "1"] {
            assert!(!is_yes(no), "{no}");
        }
    }

    #[test]
    fn a_certificate_line_shows_name_serial_machine_and_expiry() {
        let cert = DevelopmentCertificate {
            name: Some("Apple Development: Sam".to_string()),
            certificate_id: None,
            serial_number: Some("5A3B".to_string()),
            machine_id: None,
            machine_name: Some("sidestore-installer".to_string()),
            cert_content: None,
            certificate_platform: None,
            certificate_type: None,
            status: None,
            status_code: None,
            expiration_date: Some(plist::Date::from(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_796_983_200))),
        };
        let line = certificate_line(2, &cert);
        assert_eq!(
            line,
            "  2: Apple Development: Sam | serial 5A3B | made on sidestore-installer | expires 2026-12-11T10:00:00Z"
        );
    }
}
