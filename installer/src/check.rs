use isideload::{
    anisette::AnisetteProvider,
    auth::apple_account::{AppleAccount, TwoFactorCallbackParams, TwoFactorCallbackResponse},
    util::storage::InMemoryStorage,
};
use rootcause::Report;

use crate::{
    account::{self, Cause, Problem},
    error::{Failure, Result},
};

#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    Accepted(String),
    Rejected(String),
    Unknown(String),
}

pub fn verdict(causes: &[Cause]) -> Verdict {
    let apple_message = causes
        .iter()
        .find_map(|c| c.auth.as_ref().map(|(code, message)| format!("{message} ({code})")))
        .unwrap_or_default();
    match account::classify(causes) {
        Problem::WrongCredentials => Verdict::Accepted(apple_message),
        Problem::EnvironmentMismatch => Verdict::Rejected(apple_message),
        Problem::SmsRefused | Problem::Other(_) => {
            let chain: Vec<&str> = causes.iter().map(|c| c.text.trim()).filter(|t| !t.is_empty()).collect();
            Verdict::Unknown(if apple_message.is_empty() { chain.join(": ") } else { apple_message })
        }
    }
}

pub async fn run(url: &str) -> Result<()> {
    println!("anisette server: {url}");
    let info = account::anisette_provider(url, Box::new(InMemoryStorage::new()))?
        .get_client_info()
        .await
        .map_err(|e| Failure::new(format!("cannot read {url}/v3/client_info ({}). Is the anisette server up? Rerun in a minute", account::one_line(&e))))?;
    println!("server identity: {}", info.client_info);

    let suffix = uuid::Uuid::new_v4().simple().to_string();
    let email = format!("sidestore-installer-check-{}@example.invalid", &suffix[..12]);
    let password = format!("not-a-real-password-{}", &suffix[12..]);
    println!("asking Apple to sign in a made-up account ({email}) with that data ...");
    let abort = |_: TwoFactorCallbackParams| async { Ok::<_, Report>(TwoFactorCallbackResponse::Abort) };
    let result = AppleAccount::builder(&email)
        .anisette_provider(account::anisette_provider(url, Box::new(InMemoryStorage::new()))?)
        .login(&password, abort)
        .await;
    let report = match result {
        Ok(_) => return Err(Failure::new("Apple signed in a made-up account, which should be impossible. Do not trust this result")),
        Err(report) => report,
    };
    match verdict(&account::causes(&report)) {
        Verdict::Accepted(message) => {
            println!("Apple answered: {message}");
            println!("RESULT: Apple ACCEPTS this anisette server (it only rejected the made-up account).");
            Ok(())
        }
        Verdict::Rejected(message) => Err(Failure::new(format!(
            "Apple REJECTS this anisette server's data: {message}. Real sign-ins will fail until the server or its identity is fixed"
        ))),
        Verdict::Unknown(detail) => Err(Failure::new(format!(
            "could not tell whether Apple accepts this server: {detail}. Check the server is up, then rerun"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn auth(code: i64, message: &str) -> Cause {
        Cause {
            auth: Some((code, message.to_string())),
            text: "t".to_string(),
        }
    }

    #[test]
    fn a_wrong_credentials_answer_means_apple_accepted_the_anisette_data() {
        let v = verdict(&[auth(-20101, "Your Apple ID or password is incorrect.")]);
        assert_eq!(v, Verdict::Accepted("Your Apple ID or password is incorrect. (-20101)".to_string()));
    }

    #[test]
    fn an_environment_mismatch_means_apple_rejected_it() {
        assert!(matches!(verdict(&[auth(-29003, "env")]), Verdict::Rejected(_)));
    }

    #[test]
    fn any_other_answer_is_unknown_never_accepted() {
        assert!(matches!(verdict(&[auth(-1, "x")]), Verdict::Unknown(_)));
        let no_apple = Cause {
            auth: None,
            text: "Failed to provision".to_string(),
        };
        assert_eq!(verdict(&[no_apple]), Verdict::Unknown("Failed to provision".to_string()));
    }
}
