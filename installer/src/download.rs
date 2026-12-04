use std::path::{Path, PathBuf};

use reqwest::redirect::Policy;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::{
    config::{
        DOWNLOAD_CONNECT_TIMEOUT, DOWNLOAD_MAX_BYTES, DOWNLOAD_MAX_REDIRECTS, DOWNLOAD_TIMEOUT,
    },
    error::{Failure, Result},
    release::Pin,
};

pub fn allowed_host(host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    ["github.com", "githubusercontent.com"]
        .iter()
        .any(|base| host == *base || host.ends_with(&format!(".{base}")))
}

#[cfg(test)]
pub fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

pub async fn sha256_file(path: &Path) -> std::io::Result<String> {
    let mut file = tokio::fs::File::open(path).await?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

async fn cached_copy_is_good(path: &Path, want: &str) -> bool {
    matches!(sha256_file(path).await, Ok(got) if got == want)
}

pub async fn ensure_cached(pin: &Pin, cache_dir: &Path) -> Result<PathBuf> {
    let dest = cache_dir.join(pin.cache_file_name());
    if cached_copy_is_good(&dest, pin.sha256).await {
        println!("using the cached {}", dest.display());
        return Ok(dest);
    }
    tokio::fs::create_dir_all(cache_dir).await.map_err(|e| {
        Failure::new(format!(
            "cannot create the cache folder {} ({e}). Make it writable, then rerun",
            cache_dir.display()
        ))
    })?;
    let part = dest.with_extension("ipa.part");
    let outcome = download_to(pin, &part).await;
    let outcome = match outcome {
        Ok(()) => verify_and_move(pin, &part, &dest).await,
        Err(e) => Err(e),
    };
    if outcome.is_err() {
        let _ = tokio::fs::remove_file(&part).await;
    }
    outcome.map(|()| dest)
}

async fn verify_and_move(pin: &Pin, part: &Path, dest: &Path) -> Result<()> {
    let got = sha256_file(part)
        .await
        .map_err(|e| Failure::new(format!("cannot read the downloaded file back ({e}). Rerun")))?;
    if got != pin.sha256 {
        return Err(Failure::new(format!(
            "the file downloaded from {} has the wrong checksum (got {got}, expected {}). It was deleted and nothing was installed. Rerun; if it repeats, the release was changed and this installer needs updating",
            pin.url, pin.sha256
        )));
    }
    let _ = tokio::fs::remove_file(dest).await;
    tokio::fs::rename(part, dest).await.map_err(|e| {
        Failure::new(format!("cannot save {} ({e}). Check the folder is writable, then rerun", dest.display()))
    })
}

fn http_client() -> Result<reqwest::Client> {
    let policy = Policy::custom(|attempt| {
        let ok = attempt.url().scheme() == "https"
            && attempt.url().host_str().is_some_and(allowed_host)
            && attempt.previous().len() < DOWNLOAD_MAX_REDIRECTS;
        if ok {
            attempt.follow()
        } else {
            attempt.error("redirected somewhere that is not GitHub over https")
        }
    });
    reqwest::Client::builder()
        .redirect(policy)
        .connect_timeout(DOWNLOAD_CONNECT_TIMEOUT)
        .timeout(DOWNLOAD_TIMEOUT)
        .user_agent(concat!("sidestore-installer/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| Failure::new(format!("cannot set up the download ({e})")))
}

async fn download_to(pin: &Pin, part: &Path) -> Result<()> {
    let network = |e: reqwest::Error| {
        Failure::new(format!(
            "cannot download SideStore from {} ({e}). Check this computer is online, then rerun",
            pin.url
        ))
    };
    let mut response = http_client()?.get(pin.url).send().await.map_err(network)?;
    if !response.status().is_success() {
        return Err(Failure::new(format!(
            "GitHub answered {} for {}. Rerun in a minute; if it repeats, the release was removed and this installer needs updating",
            response.status(),
            pin.url
        )));
    }
    if response.content_length().is_some_and(|n| n > DOWNLOAD_MAX_BYTES) {
        return Err(Failure::new(format!(
            "the file at {} is larger than {} MiB, which is far more than SideStore. Nothing was downloaded",
            pin.url,
            DOWNLOAD_MAX_BYTES / 1024 / 1024
        )));
    }
    println!("downloading SideStore {} ...", pin.release);
    let io = |e: std::io::Error| {
        Failure::new(format!(
            "cannot write {} ({e}). Free some disk space or fix the folder, then rerun",
            part.display()
        ))
    };
    let mut file = tokio::fs::File::create(part).await.map_err(io)?;
    let mut written: u64 = 0;
    while let Some(chunk) = response.chunk().await.map_err(network)? {
        written += chunk.len() as u64;
        if written > DOWNLOAD_MAX_BYTES {
            return Err(Failure::new(format!(
                "the download from {} passed {} MiB and was stopped. Nothing was installed",
                pin.url,
                DOWNLOAD_MAX_BYTES / 1024 / 1024
            )));
        }
        file.write_all(&chunk).await.map_err(io)?;
    }
    file.flush().await.map_err(io)?;
    println!("downloaded {} MiB", written / 1024 / 1024);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ABC_SHA256: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    fn pin_for(sha256: &'static str) -> Pin {
        Pin {
            release: "test",
            url: "https://github.com/x/y/releases/download/test/a.ipa",
            sha256,
        }
    }

    #[test]
    fn sha256_of_abc_matches_the_published_test_vector() {
        assert_eq!(sha256_hex(b"abc"), ABC_SHA256);
    }

    #[test]
    fn only_github_hosts_may_be_followed() {
        for ok in ["github.com", "objects.githubusercontent.com", "release-assets.githubusercontent.com", "GITHUB.COM"] {
            assert!(allowed_host(ok), "{ok}");
        }
        for bad in ["evil-github.com", "github.com.evil.example", "githubusercontent.com.evil.example", "example.com", "", "notgithub.com"] {
            assert!(!allowed_host(bad), "{bad}");
        }
    }

    #[tokio::test]
    async fn a_cached_file_with_the_right_checksum_is_used_without_the_network() {
        let dir = tempfile::tempdir().unwrap();
        let pin = pin_for(ABC_SHA256);
        let path = dir.path().join(pin.cache_file_name());
        std::fs::write(&path, b"abc").unwrap();
        assert_eq!(ensure_cached(&pin, dir.path()).await.unwrap(), path);
    }

    #[tokio::test]
    async fn a_downloaded_file_with_the_wrong_checksum_is_refused_and_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let pin = pin_for(ABC_SHA256);
        let part = dir.path().join("x.ipa.part");
        let dest = dir.path().join("x.ipa");
        std::fs::write(&part, b"not abc").unwrap();
        let err = verify_and_move(&pin, &part, &dest).await.unwrap_err().to_string();
        assert!(err.contains("wrong checksum"), "{err}");
        assert!(!dest.exists());
    }

    #[tokio::test]
    async fn a_downloaded_file_with_the_right_checksum_replaces_a_corrupt_cached_copy() {
        let dir = tempfile::tempdir().unwrap();
        let pin = pin_for(ABC_SHA256);
        let part = dir.path().join("x.ipa.part");
        let dest = dir.path().join("x.ipa");
        std::fs::write(&part, b"abc").unwrap();
        std::fs::write(&dest, b"corrupt").unwrap();
        verify_and_move(&pin, &part, &dest).await.unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"abc");
        assert!(!part.exists());
    }

    #[tokio::test]
    async fn a_corrupt_cached_copy_is_not_trusted() {
        let dir = tempfile::tempdir().unwrap();
        let pin = pin_for(ABC_SHA256);
        let path = dir.path().join(pin.cache_file_name());
        std::fs::write(&path, b"corrupt").unwrap();
        assert!(!cached_copy_is_good(&path, pin.sha256).await);
    }

    #[tokio::test]
    #[ignore = "downloads the real pinned IPA from GitHub"]
    async fn the_real_pinned_ipa_downloads_and_matches_its_checksum() {
        assert!(crate::install_tls());
        let dir = tempfile::tempdir().unwrap();
        let path = ensure_cached(&crate::release::SIDESTORE_IPA, dir.path()).await.unwrap();
        assert!(path.exists());
        let second = ensure_cached(&crate::release::SIDESTORE_IPA, dir.path()).await.unwrap();
        assert_eq!(path, second);
    }
}
