//! Named pages of the website. The webview names one; it never passes a URL.

use serde::Deserialize;
use url::Url;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SitePage {
    Home,
    Account,
    Billing,
    Services,
    Licenses,
    Store,
    Support,
}

impl SitePage {
    pub fn path(self) -> &'static str {
        match self {
            Self::Home => "/",
            Self::Account => "/account",
            Self::Billing => "/account/billing",
            Self::Services => "/account/services",
            Self::Licenses => "/account/licenses",
            Self::Store => "/account/store",
            Self::Support => "/ticket",
        }
    }

    pub fn url(self, base: &str) -> String {
        format!("{base}{}", self.path())
    }
}

/// The address for a site-relative path the server sent (a notification's
/// `path`), or `None` if it is anything else: another host, a scheme, a
/// backslash or control character that a browser would reinterpret.
pub fn site_path_url(base: &str, path: &str) -> Option<String> {
    let plain = path.len() <= 512
        && path.starts_with('/')
        && !path.starts_with("//")
        && !path
            .chars()
            .any(|c| c == '\\' || c.is_control() || c.is_whitespace());

    if !plain {
        return None;
    }

    let base = Url::parse(base).ok()?;
    let url = base.join(path).ok()?;

    (url.origin() == base.origin() && url.username().is_empty() && url.password().is_none())
        .then(|| url.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_are_named_and_stay_on_the_base() {
        let page: SitePage = serde_json::from_str("\"billing\"").unwrap();
        assert_eq!(
            page.url("https://x.example"),
            "https://x.example/account/billing"
        );
        assert!(serde_json::from_str::<SitePage>("\"https://evil\"").is_err());
    }

    #[test]
    fn notification_paths_cannot_leave_the_site() {
        let base = "https://x.example";

        assert_eq!(
            site_path_url(base, "/account/billing?x=1#y").unwrap(),
            "https://x.example/account/billing?x=1#y"
        );

        for bad in [
            "",
            "account",
            "//evil.example",
            "/\\evil.example",
            "\\\\evil.example",
            "https://evil.example/",
            "javascript:alert(1)",
            "/a b",
            "/\t/evil.example",
            "/\n/evil.example",
        ] {
            assert_eq!(site_path_url(base, bad), None, "{bad:?}");
        }

        let long = format!("/{}", "a".repeat(600));
        assert_eq!(site_path_url(base, &long), None);
    }
}
