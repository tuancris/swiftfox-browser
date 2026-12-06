//! SwiftFox core — URL resolution, Google search, tab model.
//! Ported from the macOS SwiftFox architecture (shell + system WebView).

pub mod search {
    /// Strip common campaign parameters without re-encoding the remaining query or fragment.
    pub fn clean_page_link(link: &str) -> std::borrow::Cow<'_, str> {
        use std::borrow::Cow;

        let (before_fragment, fragment) = link.split_once('#').unwrap_or((link, ""));
        let Some((base, query)) = before_fragment.split_once('?') else {
            return Cow::Borrowed(link);
        };
        let mut fields = query.split('&').filter(|field| {
            let key = field.split_once('=').map_or(*field, |(key, _)| key);
            let Ok(key) = urlencoding::decode(key) else {
                return true;
            };
            let key = key.to_ascii_lowercase();
            !key.starts_with("utm_")
                && !matches!(key.as_str(), "fbclid" | "gclid" | "msclkid" | "dclid")
        });
        let first = fields.next();
        let mut result = String::with_capacity(link.len());
        result.push_str(base);
        if let Some(first) = first {
            result.push('?');
            result.push_str(first);
            for field in fields {
                result.push('&');
                result.push_str(field);
            }
        }
        if before_fragment.len() != link.len() {
            result.push('#');
            result.push_str(fragment);
        }
        if result == link {
            Cow::Borrowed(link)
        } else {
            Cow::Owned(result)
        }
    }

    /// Resolve omnibox input into a navigable URL.
    /// Same rules as macOS SwiftFox `BrowserViewController.navigate`.
    pub fn resolve_input(input: &str) -> String {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return "https://www.google.com".to_string();
        }
        if trimmed.split_once("://").is_some_and(|(scheme, _)| {
            !scheme.is_empty()
                && scheme
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"+-.".contains(&c))
        }) {
            if trimmed.split_once("://").is_some_and(|(_, authority)| {
                authority.is_empty() || authority.starts_with(['/', '\\', '?', '#'])
            }) {
                return String::new();
            }
            return url::Url::parse(trimmed)
                .ok()
                .filter(|url| matches!(url.scheme(), "http" | "https") && url.has_host())
                .map(|_| trimmed.to_string())
                .unwrap_or_default();
        }
        if !trimmed.contains(char::is_whitespace) {
            if let Ok(candidate) = url::Url::parse(&format!("https://{trimmed}")) {
                let local = match candidate.host() {
                    Some(url::Host::Domain(host)) => host.eq_ignore_ascii_case("localhost"),
                    Some(url::Host::Ipv4(host)) => host.is_loopback(),
                    Some(url::Host::Ipv6(host)) => host.is_loopback(),
                    None => false,
                };
                if local {
                    return format!("http://{trimmed}");
                }
                if candidate.host_str().is_some_and(|host| host.contains('.'))
                    && candidate.username().is_empty()
                    && candidate.password().is_none()
                {
                    if candidate.path() == "/"
                        && !trimmed.ends_with('/')
                        && candidate.query().is_none()
                        && candidate.fragment().is_none()
                    {
                        return candidate.as_str().trim_end_matches('/').to_string();
                    }
                    return candidate.to_string();
                }
            }
        }
        format!(
            "https://www.google.com/search?q={}",
            urlencoding::encode(trimmed)
        )
    }
}

#[cfg(test)]
mod clean_link_tests {
    use super::search::clean_page_link;

    #[test]
    fn strips_campaign_keys_and_preserves_url_structure() {
        for (original, expected) in [
            (
                "https://example.test?UTM_source=x&%67clid=y#topic",
                "https://example.test#topic",
            ),
            (
                "https://example.test?v=a%2fb+z&fbclid=x&v=&track=ok#?utm_source=keep",
                "https://example.test?v=a%2fb+z&v=&track=ok#?utm_source=keep",
            ),
            (
                "https://example.test?next=a?b#x",
                "https://example.test?next=a?b#x",
            ),
            (
                "https://example.test?msclkid=x&dclid=y#",
                "https://example.test#",
            ),
        ] {
            assert_eq!(clean_page_link(original), expected);
        }
    }
}

pub mod tab {
    use serde::{Deserialize, Serialize};
    use uuid::Uuid;

    #[derive(Debug, Clone, Serialize, Deserialize)]
    pub struct TabInfo {
        pub id: String,
        pub title: String,
        pub url: String,
        pub is_loading: bool,
        pub is_secure: bool,
        /// data:image URL of the page's own icon. Empty until WebView2 reports it.
        pub favicon: String,
    }

    #[derive(Debug, Clone)]
    pub struct Tab {
        pub id: Uuid,
        pub title: String,
        pub url: String,
        pub is_incognito: bool,
        pub is_loading: bool,
        pub can_go_back: bool,
        pub can_go_forward: bool,
        pub favicon: String,
    }

    impl Tab {
        pub fn new(url: String, is_incognito: bool) -> Self {
            Self {
                id: Uuid::new_v4(),
                title: "New Tab".to_string(),
                url,
                is_incognito,
                is_loading: false,
                can_go_back: false,
                can_go_forward: false,
                favicon: String::new(),
            }
        }

        pub fn info(&self) -> TabInfo {
            TabInfo {
                id: self.id.to_string(),
                title: if self.title.is_empty() {
                    "New Tab".into()
                } else {
                    self.title.clone()
                },
                url: self.url.clone(),
                is_loading: self.is_loading,
                is_secure: self.url.starts_with("https://"),
                favicon: self.favicon.clone(),
            }
        }
    }
}

pub mod origin {
    /// The origin a saved password belongs to, e.g. `https://accounts.example.com`.
    /// Only secure pages (https) and local development servers (http://localhost)
    /// may save or receive passwords.
    pub fn password_origin(page_url: &str) -> Option<String> {
        let url = url::Url::parse(page_url).ok()?;
        let host = url.host()?;
        let local = match &host {
            url::Host::Domain(name) => name.eq_ignore_ascii_case("localhost"),
            url::Host::Ipv4(ip) => ip.is_loopback(),
            url::Host::Ipv6(ip) => ip.is_loopback(),
        };
        match url.scheme() {
            "https" => {}
            "http" if local => {}
            _ => return None,
        }
        Some(url.origin().ascii_serialization())
    }

    /// Host shown to the user for an origin (`https://a.com:8443` -> `a.com:8443`).
    pub fn display_host(origin: &str) -> String {
        url::Url::parse(origin)
            .ok()
            .and_then(|url| {
                let host = url.host_str()?.to_owned();
                Some(match url.port() {
                    Some(port) => format!("{host}:{port}"),
                    None => host,
                })
            })
            .unwrap_or_else(|| origin.to_owned())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn secure_and_local_pages_have_an_origin() {
            assert_eq!(
                password_origin("https://Accounts.Example.com/login?next=/"),
                Some("https://accounts.example.com".into())
            );
            assert_eq!(
                password_origin("https://example.com:8443/a"),
                Some("https://example.com:8443".into())
            );
            assert_eq!(
                password_origin("http://localhost:3000/signin"),
                Some("http://localhost:3000".into())
            );
            assert_eq!(
                password_origin("http://127.0.0.1/"),
                Some("http://127.0.0.1".into())
            );
        }

        #[test]
        fn insecure_and_internal_pages_have_none() {
            for url in [
                "http://example.com/login",
                "file:///C:/login.html",
                "about:blank",
                "data:text/html,hi",
                "http://swiftfox-passwords.local/",
                "javascript:alert(1)",
                "",
            ] {
                assert_eq!(password_origin(url), None, "{url}");
            }
        }

        #[test]
        fn display_host_keeps_ports() {
            assert_eq!(display_host("https://a.com"), "a.com");
            assert_eq!(display_host("http://localhost:3000"), "localhost:3000");
        }
    }
}

pub mod constants {
    pub const APP_NAME: &str = "SwiftFox";
    pub const HOME_URL: &str = "https://www.google.com";
    // tabstrip 40 + toolbar 42. The loading line is overlaid and does not add height.
    pub const CHROME_HEIGHT_BASE: f64 = 82.0;
    pub const BOOKMARK_BAR_HEIGHT: f64 = 28.0;
    pub const CHROME_HEIGHT: f64 = 110.0;
}

#[cfg(test)]
mod tests {
    use super::search::resolve_input;

    #[test]
    fn resolves_urls_and_search() {
        assert_eq!(resolve_input("https://example.com"), "https://example.com");
        assert_eq!(resolve_input("github.com"), "https://github.com");
        assert!(resolve_input("rust ownership").contains("google.com/search"));
        assert_eq!(resolve_input("localhost:3000"), "http://localhost:3000");
    }
}

#[cfg(test)]
mod omnibox_regressions {
    use super::search::resolve_input;

    #[test]
    fn recognizes_loopback_paths_and_ports() {
        assert_eq!(resolve_input("localhost/docs"), "http://localhost/docs");
        assert_eq!(
            resolve_input("127.0.0.1:8080/path"),
            "http://127.0.0.1:8080/path"
        );
        assert_eq!(resolve_input("[::1]:3000"), "http://[::1]:3000");
    }

    #[test]
    fn accepts_mixed_case_and_rejects_incomplete_explicit_urls() {
        assert_eq!(
            resolve_input("HTTPS://example.test"),
            "HTTPS://example.test"
        );
        assert!(resolve_input("https://").is_empty());
        assert!(resolve_input("https:///example.test").is_empty());
        assert!(resolve_input("https://example.test:99999").is_empty());
    }

    #[test]
    fn encodes_vietnamese_search_and_preserves_query_and_fragment() {
        assert!(resolve_input("tìm trên web").contains("q=t%C3%ACm%20tr%C3%AAn%20web"));
        assert_eq!(
            resolve_input("example.test?q=one#two"),
            "https://example.test/?q=one#two"
        );
    }
}
