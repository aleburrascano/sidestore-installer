pub struct Pin {
    pub release: &'static str,
    pub url: &'static str,
    pub sha256: &'static str,
}

impl Pin {
    pub fn cache_file_name(&self) -> String {
        format!("SideStore-{}.ipa", self.release)
    }
}

pub const SIDESTORE_IPA: Pin = Pin {
    release: "altune-0.7.0-alpha.2",
    url: "https://github.com/aleburrascano/SideStore/releases/download/altune-0.7.0-alpha.2/SideStore.ipa",
    sha256: "8995fd97835b9e4e6e4737f6e4c9faeb75519c91aba3b096274c77ff5c05ffe2",
};

pub const ALTUNE_SOURCE_URL: &str = "https://sidestore.altune.app/apps.json";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pin_is_the_agreed_release() {
        assert_eq!(SIDESTORE_IPA.release, "altune-0.7.0-alpha.2");
        assert_eq!(
            SIDESTORE_IPA.url,
            "https://github.com/aleburrascano/SideStore/releases/download/altune-0.7.0-alpha.2/SideStore.ipa"
        );
        assert_eq!(
            SIDESTORE_IPA.sha256,
            "8995fd97835b9e4e6e4737f6e4c9faeb75519c91aba3b096274c77ff5c05ffe2"
        );
    }

    #[test]
    fn pin_url_names_the_pinned_release_and_the_checksum_is_hex_sha256() {
        assert!(SIDESTORE_IPA.url.starts_with("https://github.com/"));
        assert!(SIDESTORE_IPA.url.contains(SIDESTORE_IPA.release));
        assert_eq!(SIDESTORE_IPA.sha256.len(), 64);
        assert!(SIDESTORE_IPA.sha256.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()));
    }

    #[test]
    fn cache_file_name_carries_the_release_so_a_new_pin_never_reuses_an_old_file() {
        assert_eq!(SIDESTORE_IPA.cache_file_name(), "SideStore-altune-0.7.0-alpha.2.ipa");
    }
}
