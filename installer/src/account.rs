use isideload::{
    SideloadError,
    anisette::remote_v3::RemoteV3AnisetteProvider,
    auth::apple_account::AppleAccount,
    dev::developer_session::DeveloperSession,
    util::storage::SideloadingStorage,
};
use rootcause::Report;

use crate::{
    error::{Failure, Result},
    prompt,
};

const ANISETTE_SERIAL: &str = "0";

pub fn anisette_provider(url: &str, storage: Box<dyn SideloadingStorage>) -> Result<RemoteV3AnisetteProvider> {
    let provider = RemoteV3AnisetteProvider::new(url, storage, ANISETTE_SERIAL.to_string())
        .map_err(|e| Failure::new(format!("cannot set up the anisette client ({})", one_line(&e))))?;
    Ok(provider.set_url(url).set_client_info_override(None))
}

#[derive(Debug, Clone)]
pub struct Cause {
    pub auth: Option<(i64, String)>,
    pub text: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Problem {
    WrongCredentials,
    EnvironmentMismatch,
    SmsRefused,
    Other(String),
}

pub fn causes(report: &Report) -> Vec<Cause> {
    report
        .iter_reports()
        .map(|r| Cause {
            auth: match r.downcast_current_context::<SideloadError>() {
                Some(SideloadError::AuthWithMessage(code, message)) => Some((*code, message.clone())),
                _ => None,
            },
            text: r.format_current_context().to_string(),
        })
        .collect()
}

pub fn one_line(report: &Report) -> String {
    let mut parts: Vec<String> = Vec::new();
    for cause in causes(report) {
        let text = cause.text.trim().replace('\n', " ");
        if !text.is_empty() && !parts.contains(&text) {
            parts.push(text);
        }
    }
    parts.join(": ")
}

pub fn classify(causes: &[Cause]) -> Problem {
    for cause in causes {
        match &cause.auth {
            Some((-29003, _)) => return Problem::EnvironmentMismatch,
            Some((-20101 | -20970, _)) => return Problem::WrongCredentials,
            _ => {}
        }
    }
    if causes.iter().any(|c| c.text.contains("SMS 2FA")) {
        return Problem::SmsRefused;
    }
    let text = causes.iter().map(|c| c.text.trim()).collect::<Vec<_>>().join(": ");
    let code = causes.iter().find_map(|c| c.auth.as_ref().map(|(code, message)| format!("Apple error {code}: {message}")));
    Problem::Other(code.unwrap_or(text))
}

pub fn explain(problem: &Problem) -> String {
    match problem {
        Problem::WrongCredentials => "Apple says the Apple ID or password is wrong. Check both (sign in at https://account.apple.com to be sure), then rerun".to_string(),
        Problem::EnvironmentMismatch => "Apple refused this sign-in as an environment mismatch (-29003): the anisette server's identity does not match what the installer sent. Check SIDESTORE_ANISETTE_URL is unset or points at a server this installer supports, then run `sidestore-installer check`".to_string(),
        Problem::SmsRefused => "Apple refused to text a code. Our anisette server identifies as Windows, and Apple refuses SMS codes to that identity. Rerun, and when asked for the code type d to get it on a trusted Apple device (an iPhone, iPad or Mac signed in to this Apple ID)".to_string(),
        Problem::Other(detail) => format!("signing in to Apple failed ({detail}). Rerun; if it repeats, run `sidestore-installer check`"),
    }
}

pub async fn sign_in(url: &str, email: &str, password: &str, storage: Box<dyn SideloadingStorage>) -> Result<AppleAccount> {
    let provider = anisette_provider(url, storage)?;
    AppleAccount::builder(email)
        .anisette_provider(provider)
        .login(password, prompt::ask_two_factor)
        .await
        .map_err(|report| Failure::new(explain(&classify(&causes(&report)))))
}

pub async fn developer_session(account: &mut AppleAccount) -> Result<DeveloperSession> {
    DeveloperSession::from_account(account)
        .await
        .map_err(|report| Failure::new(format!("Apple signed you in but would not open a developer session ({}). Rerun; a free Apple ID may first need to accept the developer terms at https://developer.apple.com/account", one_line(&report))))
}

#[cfg(test)]
mod tests {
    use isideload::anisette::AnisetteProvider;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };

    use super::*;

    fn auth(code: i64) -> Cause {
        Cause {
            auth: Some((code, "m".to_string())),
            text: "t".to_string(),
        }
    }

    fn text(text: &str) -> Cause {
        Cause {
            auth: None,
            text: text.to_string(),
        }
    }

    #[test]
    fn unknown_account_and_wrong_password_codes_are_wrong_credentials() {
        assert_eq!(classify(&[text("Failed to log in"), auth(-20101)]), Problem::WrongCredentials);
        assert_eq!(classify(&[auth(-20970)]), Problem::WrongCredentials);
    }

    #[test]
    fn minus_29003_is_an_environment_mismatch_and_never_wrong_credentials() {
        assert_eq!(classify(&[auth(-29003)]), Problem::EnvironmentMismatch);
    }

    #[test]
    fn an_sms_failure_is_named_as_apple_refusing_sms() {
        let problem = classify(&[text("Failed to log in"), text("Failed to complete SMS 2FA")]);
        assert_eq!(problem, Problem::SmsRefused);
        let message = explain(&problem);
        assert!(message.contains("refused to text") && message.contains("type d"), "{message}");
    }

    #[test]
    fn an_unrecognised_apple_code_is_reported_with_its_code() {
        match classify(&[auth(-12345)]) {
            Problem::Other(detail) => assert!(detail.contains("-12345")),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_report_is_read_for_its_apple_code() {
        let report: Report = rootcause::report!(SideloadError::AuthWithMessage(-20101, "bad".to_string())).into_dynamic();
        assert_eq!(classify(&causes(&report)), Problem::WrongCredentials);
    }

    #[tokio::test]
    async fn the_provider_uses_the_servers_own_client_info_not_a_hardcoded_mac_identity() {
        assert!(crate::install_tls());
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 2048];
            let n = stream.read(&mut buf).await.unwrap();
            assert!(String::from_utf8_lossy(&buf[..n]).starts_with("GET /v3/client_info "));
            let body = r#"{"client_info":"<PC> <Windows;10.0;19045> <com.apple.AuthKit/1 (com.apple.dt.Xcode/3594.4.19)>","user_agent":"Xcode"}"#;
            let reply = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            stream.write_all(reply.as_bytes()).await.unwrap();
        });
        let storage = Box::new(isideload::util::storage::InMemoryStorage::new());
        let provider = anisette_provider(&format!("http://127.0.0.1:{port}"), storage).unwrap();
        let info = provider.get_client_info().await.unwrap();
        assert!(info.client_info.starts_with("<PC> <Windows;"), "{}", info.client_info);
        assert!(!info.client_info.contains("Mac"));
    }
}
