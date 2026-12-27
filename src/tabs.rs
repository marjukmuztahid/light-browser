use std::net::IpAddr;

use url::{form_urlencoded, Url};

pub type TabId = u64;

pub const DEFAULT_SEARCH_URL: &str = "https://www.google.com/search?q={}";
pub const NEWTAB_URL: &str = "https://newtab.lightbrowser/index.html";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabLifecycle {
    Lazy,
    Loading,
    Ready,
}

#[derive(Debug, Clone)]
pub struct TabMeta {
    pub id: TabId,
    pub title: String,
    pub url: String,
    pub is_internal_newtab: bool,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub is_loading: bool,
    pub lifecycle: TabLifecycle,
}

pub struct TabManager {
    next_id: TabId,
    tabs: Vec<TabMeta>,
    active_id: Option<TabId>,
}

impl TabManager {
    pub fn new() -> Self {
        Self {
            next_id: 1,
            tabs: Vec::new(),
            active_id: None,
        }
    }

    pub fn create_tab(&mut self, url: impl Into<String>, is_internal_newtab: bool) -> TabId {
        let id = self.next_id;
        self.next_id += 1;

        let url = url.into();
        let title = if is_internal_newtab {
            "New Tab".to_string()
        } else {
            url.clone()
        };

        self.tabs.push(TabMeta {
            id,
            title,
            url,
            is_internal_newtab,
            can_go_back: false,
            can_go_forward: false,
            is_loading: false,
            lifecycle: TabLifecycle::Lazy,
        });
        if self.active_id.is_none() {
            self.active_id = Some(id);
        }
        id
    }

    pub fn active_id(&self) -> Option<TabId> {
        self.active_id
    }

    pub fn active_tab(&self) -> Option<&TabMeta> {
        let id = self.active_id?;
        self.tabs.iter().find(|t| t.id == id)
    }

    pub fn get_mut(&mut self, id: TabId) -> Option<&mut TabMeta> {
        self.tabs.iter_mut().find(|t| t.id == id)
    }
}

impl Default for TabManager {
    fn default() -> Self {
        Self::new()
    }
}

/// Resolves user input from the address bar into a navigable URL or search query URL.
/// Rejects executable/inline schemes (`javascript:`, `data:`) and treats them as search queries.
pub fn resolve_omnibox_input(input: &str, search_template: &str) -> Option<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }

    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("javascript:") || lower.starts_with("data:") {
        return Some(build_search_url(trimmed, search_template));
    }

    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("file://")
        || lower.starts_with("about:")
    {
        if let Ok(parsed) = Url::parse(trimmed) {
            return Some(parsed.to_string());
        }
    }

    if !trimmed.chars().any(char::is_whitespace) {
        if is_localhost_or_ip(trimmed) {
            let candidate = format!("http://{trimmed}");
            if let Ok(parsed) = Url::parse(&candidate) {
                return Some(parsed.to_string());
            }
        } else if looks_like_domain(trimmed) {
            let candidate = format!("https://{trimmed}");
            if let Ok(parsed) = Url::parse(&candidate) {
                return Some(parsed.to_string());
            }
        }
    }

    Some(build_search_url(trimmed, search_template))
}

fn build_search_url(query: &str, search_template: &str) -> String {
    let encoded: String = form_urlencoded::byte_serialize(query.as_bytes()).collect();
    search_template.replace("{}", &encoded)
}

fn extract_host_port(input: &str) -> &str {
    input.split(['/', '?', '#']).next().unwrap_or(input)
}

fn is_localhost_or_ip(input: &str) -> bool {
    let authority = extract_host_port(input);
    let authority = authority.rsplit('@').next().unwrap_or(authority);
    let lower = authority.to_ascii_lowercase();

    if lower == "localhost" || lower.starts_with("localhost:") {
        return true;
    }

    if let Some(rest) = authority.strip_prefix('[') {
        if let Some((ip_part, after)) = rest.split_once(']') {
            let port_ok = after.is_empty()
                || after
                    .strip_prefix(':')
                    .is_some_and(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()));
            return port_ok && ip_part.parse::<IpAddr>().is_ok();
        }
        return false;
    }

    let (host, port_ok) = match authority.rsplit_once(':') {
        Some((h, p)) => (h, !p.is_empty() && p.chars().all(|c| c.is_ascii_digit())),
        None => (authority, true),
    };
    port_ok && host.parse::<IpAddr>().is_ok()
}

fn looks_like_domain(input: &str) -> bool {
    let authority = extract_host_port(input);
    let authority = authority.rsplit('@').next().unwrap_or(authority);
    let (host, port_ok) = match authority.rsplit_once(':') {
        Some((h, p)) => (h, !p.is_empty() && p.chars().all(|c| c.is_ascii_digit())),
        None => (authority, true),
    };
    if !port_ok || host.starts_with('.') || host.ends_with('.') || !host.contains('.') {
        return false;
    }

    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() < 2 {
        return false;
    }

    let all_labels_valid = labels.iter().all(|label| {
        !label.is_empty()
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-')
    });
    if !all_labels_valid {
        return false;
    }

    let tld = labels[labels.len() - 1];
    tld.len() >= 2 && tld.chars().all(|c| c.is_ascii_alphabetic())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_full_urls() {
        assert_eq!(
            resolve_omnibox_input("https://example.com/path?a=1", DEFAULT_SEARCH_URL).as_deref(),
            Some("https://example.com/path?a=1")
        );
        assert_eq!(
            resolve_omnibox_input("http://example.org", DEFAULT_SEARCH_URL).as_deref(),
            Some("http://example.org/")
        );
        assert_eq!(
            resolve_omnibox_input("about:blank", DEFAULT_SEARCH_URL).as_deref(),
            Some("about:blank")
        );
    }

    #[test]
    fn resolves_bare_domains_and_paths() {
        assert_eq!(
            resolve_omnibox_input("example.com", DEFAULT_SEARCH_URL).as_deref(),
            Some("https://example.com/")
        );
        assert_eq!(
            resolve_omnibox_input("docs.rs/webview2-com/latest", DEFAULT_SEARCH_URL).as_deref(),
            Some("https://docs.rs/webview2-com/latest")
        );
        assert_eq!(
            resolve_omnibox_input("sub.domain.co.uk:8443/login", DEFAULT_SEARCH_URL).as_deref(),
            Some("https://sub.domain.co.uk:8443/login")
        );
    }

    #[test]
    fn resolves_localhost_and_ips() {
        assert_eq!(
            resolve_omnibox_input("localhost:3000", DEFAULT_SEARCH_URL).as_deref(),
            Some("http://localhost:3000/")
        );
        assert_eq!(
            resolve_omnibox_input("127.0.0.1:8080/api", DEFAULT_SEARCH_URL).as_deref(),
            Some("http://127.0.0.1:8080/api")
        );
        assert_eq!(
            resolve_omnibox_input("[::1]:5173", DEFAULT_SEARCH_URL).as_deref(),
            Some("http://[::1]:5173/")
        );
    }

    #[test]
    fn falls_back_to_search_for_queries_and_unsafe_schemes() {
        assert_eq!(
            resolve_omnibox_input("rust webview2 tutorial", DEFAULT_SEARCH_URL).as_deref(),
            Some("https://www.google.com/search?q=rust+webview2+tutorial")
        );
        assert_eq!(
            resolve_omnibox_input("rust", DEFAULT_SEARCH_URL).as_deref(),
            Some("https://www.google.com/search?q=rust")
        );
        assert_eq!(
            resolve_omnibox_input("javascript:alert(1)", DEFAULT_SEARCH_URL).as_deref(),
            Some("https://www.google.com/search?q=javascript%3Aalert%281%29")
        );
        assert_eq!(
            resolve_omnibox_input("data:text/html,<script>", DEFAULT_SEARCH_URL).as_deref(),
            Some("https://www.google.com/search?q=data%3Atext%2Fhtml%2C%3Cscript%3E")
        );
        assert_eq!(resolve_omnibox_input("   ", DEFAULT_SEARCH_URL), None);
    }

    #[test]
    fn rejects_invalid_domain_shapes() {
        assert_eq!(
            resolve_omnibox_input("foo.", DEFAULT_SEARCH_URL).as_deref(),
            Some("https://www.google.com/search?q=foo.")
        );
        assert_eq!(
            resolve_omnibox_input(".foo", DEFAULT_SEARCH_URL).as_deref(),
            Some("https://www.google.com/search?q=.foo")
        );
        assert_eq!(
            resolve_omnibox_input("1.2", DEFAULT_SEARCH_URL).as_deref(),
            Some("https://www.google.com/search?q=1.2")
        );
    }

    #[test]
    fn manages_tab_state() {
        let mut mgr = TabManager::new();
        let id = mgr.create_tab(NEWTAB_URL, true);
        assert_eq!(mgr.active_id(), Some(id));
        assert_eq!(mgr.active_tab().unwrap().title, "New Tab");
        assert_eq!(mgr.active_tab().unwrap().lifecycle, TabLifecycle::Lazy);

        let tab = mgr.get_mut(id).unwrap();
        tab.url = "https://example.com/".to_string();
        tab.is_internal_newtab = false;
        tab.title = "Example Domain".to_string();
        tab.can_go_back = true;
        tab.lifecycle = TabLifecycle::Ready;

        assert_eq!(mgr.active_tab().unwrap().url, "https://example.com/");
        assert!(mgr.active_tab().unwrap().can_go_back);
    }
}
