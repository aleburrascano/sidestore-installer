use std::{path::PathBuf, time::Duration};

use idevice::usbmuxd::UsbmuxdAddr;

use crate::error::{Failure, Result};

pub const DEFAULT_ANISETTE_URL: &str = "https://anisette.altune.app";
pub const ANISETTE_URL_VAR: &str = "SIDESTORE_ANISETTE_URL";
pub const PAIR_TIMEOUT: Duration = Duration::from_secs(180);
pub const PAIR_RETRY_EVERY: Duration = Duration::from_secs(2);
pub const DOWNLOAD_CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
pub const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(900);
pub const DOWNLOAD_MAX_BYTES: u64 = 512 * 1024 * 1024;
pub const DOWNLOAD_MAX_REDIRECTS: usize = 5;
pub const DEVICE_LABEL: &str = "sidestore-installer";

#[derive(Debug)]
pub struct Config {
    pub anisette_url: String,
    pub cache_dir: PathBuf,
    pub data_dir: PathBuf,
    pub usbmuxd: UsbmuxdAddr,
}

impl Config {
    pub fn load() -> Result<Self> {
        Self::from_env(&|name| std::env::var(name).ok(), dirs::cache_dir(), dirs::data_dir())
    }

    pub fn from_env(env: &dyn Fn(&str) -> Option<String>, cache_base: Option<PathBuf>, data_base: Option<PathBuf>) -> Result<Self> {
        let anisette_url = match env(ANISETTE_URL_VAR) {
            Some(value) => parse_anisette_url(&value)?,
            None => DEFAULT_ANISETTE_URL.to_string(),
        };
        let cache_dir = cache_base
            .ok_or_else(|| Failure::new("cannot find a cache folder for this user. Set XDG_CACHE_HOME (Linux) or LOCALAPPDATA (Windows) and rerun"))?
            .join("sidestore-installer");
        let data_dir = data_base
            .ok_or_else(|| Failure::new("cannot find a data folder for this user. Set XDG_DATA_HOME (Linux) or APPDATA (Windows) and rerun"))?
            .join("sidestore-installer");
        let usbmuxd = match UsbmuxdAddr::from_env_var() {
            Ok(addr) => addr,
            Err(e) => {
                return Err(Failure::new(format!(
                    "USBMUXD_SOCKET_ADDRESS is not a socket path or host:port ({e}). Unset it or fix it, then rerun"
                )));
            }
        };
        Ok(Self {
            anisette_url,
            cache_dir,
            data_dir,
            usbmuxd,
        })
    }
}

pub fn parse_anisette_url(value: &str) -> Result<String> {
    let value = value.trim().trim_end_matches('/');
    let bad = |why: &str| {
        Failure::new(format!(
            "{ANISETTE_URL_VAR} is '{value}': {why}. Use an address like {DEFAULT_ANISETTE_URL}, or unset it"
        ))
    };
    let Some(host) = value.strip_prefix("https://") else {
        return Err(bad("it must start with https://"));
    };
    if host.is_empty() || host.starts_with('/') || host.starts_with(':') {
        return Err(bad("it has no host name"));
    }
    if host.chars().any(|c| c.is_whitespace() || c.is_control() || c == '?' || c == '#' || c == '@') {
        return Err(bad("it must be just a host name, with no spaces, user, query or fragment"));
    }
    Ok(value.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn no_env(_: &str) -> Option<String> {
        None
    }

    #[test]
    fn default_anisette_url_is_ours() {
        let config = Config::from_env(&no_env, Some(PathBuf::from("/c")), Some(PathBuf::from("/d"))).unwrap();
        assert_eq!(config.anisette_url, "https://anisette.altune.app");
        assert_eq!(config.cache_dir, PathBuf::from("/c/sidestore-installer"));
        assert_eq!(config.data_dir, PathBuf::from("/d/sidestore-installer"));
    }

    #[test]
    fn env_overrides_the_anisette_url_and_drops_a_trailing_slash() {
        let env = |name: &str| (name == ANISETTE_URL_VAR).then(|| "https://ani.example.org/".to_string());
        let config = Config::from_env(&env, Some(PathBuf::from("/c")), Some(PathBuf::from("/d"))).unwrap();
        assert_eq!(config.anisette_url, "https://ani.example.org");
    }

    #[test]
    fn a_plain_http_or_malformed_anisette_url_is_refused_with_the_variable_name() {
        for bad in ["http://ani.example.org", "ani.example.org", "https://", "https:///x", "https://a b", "https://u@h", "https://h/?q", ""] {
            let err = parse_anisette_url(bad).unwrap_err().to_string();
            assert!(err.contains(ANISETTE_URL_VAR), "{bad}: {err}");
        }
    }

    #[test]
    fn a_missing_cache_folder_is_a_failure_that_says_what_to_set() {
        let err = Config::from_env(&no_env, None, Some(PathBuf::from("/d"))).unwrap_err().to_string();
        assert!(err.contains("XDG_CACHE_HOME"));
    }

    #[test]
    fn a_missing_data_folder_is_a_failure_that_says_what_to_set() {
        let err = Config::from_env(&no_env, Some(PathBuf::from("/c")), None).unwrap_err().to_string();
        assert!(err.contains("XDG_DATA_HOME"));
    }
}
