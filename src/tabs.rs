use std::collections::{HashSet, VecDeque};
use std::net::IpAddr;
use std::time::{Duration, Instant};

use serde::Serialize;
use url::{form_urlencoded, Url};

use crate::db::SavedTabRow;

pub type TabId = u64;

pub const DEFAULT_SEARCH_URL: &str = "https://www.google.com/search?q={}";
pub const NEWTAB_URL: &str = "https://newtab.lightbrowser/index.html";
pub const MAX_CLOSED_TABS: usize = 20;
pub const SLEEP_SUSPEND_SECS: u64 = 10 * 60;
pub const SLEEP_UNLOAD_SECS: u64 = 60 * 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SleepAction {
    None,
    Suspend,
    Unload,
}

/// Evaluates whether a hidden tab should be natively suspended (10m) or unloaded (1h).
/// Never sleeps active tabs, audio-playing tabs, downloading tabs, or when disabled.
pub fn evaluate_sleep_action(
    is_active: bool,
    lifecycle: TabLifecycle,
    suspend_in_flight: bool,
    hidden_for: Option<Duration>,
    is_playing_audio: bool,
    is_downloading: bool,
    sleeping_enabled: bool,
) -> SleepAction {
    if !sleeping_enabled
        || is_active
        || is_playing_audio
        || is_downloading
        || lifecycle == TabLifecycle::Lazy
    {
        return SleepAction::None;
    }
    let Some(elapsed) = hidden_for else {
        return SleepAction::None;
    };
    let secs = elapsed.as_secs();
    if secs >= SLEEP_UNLOAD_SECS {
        SleepAction::Unload
    } else if secs >= SLEEP_SUSPEND_SECS && lifecycle == TabLifecycle::Ready && !suspend_in_flight {
        SleepAction::Suspend
    } else {
        SleepAction::None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SecurityState {
    Internal,
    Secure,
    NotSecure,
    CertWarning,
}

pub fn classify_url_security(url: &str) -> SecurityState {
    if url.is_empty()
        || url.starts_with("https://newtab.lightbrowser/")
        || url.starts_with("about:")
    {
        SecurityState::Internal
    } else if url.starts_with("https://") {
        SecurityState::Secure
    } else {
        SecurityState::NotSecure
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabLifecycle {
    Lazy,
    Loading,
    Ready,
    Suspended,
}

#[derive(Debug, Clone)]
pub struct TabMeta {
    pub id: TabId,
    pub title: String,
    pub url: String,
    pub favicon_url: String,
    pub is_internal_newtab: bool,
    pub pinned: bool,
    pub is_playing_audio: bool,
    pub is_muted: bool,
    pub is_fullscreen: bool,
    pub opener_id: Option<TabId>,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub is_loading: bool,
    pub security_state: SecurityState,
    pub blocked_count: u32,
    pub cosmetic_exceptions: HashSet<String>,
    pub cosmetic_generichide: bool,
    pub doc_script_id: Option<String>,
    pub hidden_since: Option<Instant>,
    pub suspend_in_flight: bool,
    pub lifecycle: TabLifecycle,
}

#[derive(Debug, Clone)]
pub struct ClosedTab {
    pub url: String,
    pub title: String,
    pub favicon_url: String,
    pub is_internal_newtab: bool,
    pub pinned: bool,
    pub index: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CloseTabOutcome {
    pub closed_id: TabId,
    pub replacement_new_tab: Option<TabId>,
    pub new_active_id: TabId,
}

pub struct TabManager {
    next_id: TabId,
    tabs: Vec<TabMeta>,
    active_id: Option<TabId>,
    closed_tabs: VecDeque<ClosedTab>,
}

impl TabManager {
    pub fn new() -> Self {
        Self {
            next_id: 1,
            tabs: Vec::new(),
            active_id: None,
            closed_tabs: VecDeque::with_capacity(MAX_CLOSED_TABS),
        }
    }

    pub fn restore_tabs(&mut self, rows: Vec<SavedTabRow>) -> TabId {
        self.tabs.clear();
        self.active_id = None;

        if rows.is_empty() {
            return self.create_tab(NEWTAB_URL, true, None, true);
        }

        let mut active_id = None;
        for row in rows {
            let id = self.next_id;
            self.next_id += 1;
            let is_newtab = row.url.starts_with("https://newtab.lightbrowser/");
            let title = if row.title.is_empty() {
                if is_newtab {
                    "New Tab".to_string()
                } else {
                    row.url.clone()
                }
            } else {
                row.title
            };
            if row.is_active {
                active_id = Some(id);
            }
            let security_state = classify_url_security(&row.url);
            self.tabs.push(TabMeta {
                id,
                title,
                url: row.url,
                favicon_url: row.favicon_url,
                is_internal_newtab: is_newtab,
                pinned: row.pinned,
                is_playing_audio: false,
                is_muted: false,
                is_fullscreen: false,
                opener_id: None,
                can_go_back: false,
                can_go_forward: false,
                is_loading: false,
                security_state,
                blocked_count: 0,
                cosmetic_exceptions: HashSet::new(),
                cosmetic_generichide: false,
                doc_script_id: None,
                hidden_since: None,
                suspend_in_flight: false,
                lifecycle: TabLifecycle::Lazy,
            });
        }

        let chosen = active_id.unwrap_or(self.tabs[0].id);
        self.set_active_internal(Some(chosen));
        chosen
    }

    pub fn to_saved_rows(&self) -> Vec<SavedTabRow> {
        self.tabs
            .iter()
            .map(|t| SavedTabRow {
                url: t.url.clone(),
                title: t.title.clone(),
                favicon_url: t.favicon_url.clone(),
                pinned: t.pinned,
                is_active: Some(t.id) == self.active_id,
            })
            .collect()
    }

    pub fn create_tab(
        &mut self,
        url: impl Into<String>,
        is_internal_newtab: bool,
        opener_id: Option<TabId>,
        activate: bool,
    ) -> TabId {
        let id = self.next_id;
        self.next_id += 1;

        let url = url.into();
        let title = if is_internal_newtab {
            "New Tab".to_string()
        } else if url.is_empty() {
            "Loading...".to_string()
        } else {
            url.clone()
        };

        let security_state = classify_url_security(&url);
        self.tabs.push(TabMeta {
            id,
            title,
            url,
            favicon_url: String::new(),
            is_internal_newtab,
            pinned: false,
            is_playing_audio: false,
            is_muted: false,
            is_fullscreen: false,
            opener_id,
            can_go_back: false,
            can_go_forward: false,
            is_loading: false,
            security_state,
            blocked_count: 0,
            cosmetic_exceptions: HashSet::new(),
            cosmetic_generichide: false,
            doc_script_id: None,
            hidden_since: if activate || self.active_id.is_none() {
                None
            } else {
                Some(Instant::now())
            },
            suspend_in_flight: false,
            lifecycle: TabLifecycle::Lazy,
        });
        if activate || self.active_id.is_none() {
            self.set_active_internal(Some(id));
        }
        id
    }

    pub fn tabs(&self) -> &[TabMeta] {
        &self.tabs
    }

    pub fn active_id(&self) -> Option<TabId> {
        self.active_id
    }

    pub fn active_tab(&self) -> Option<&TabMeta> {
        let id = self.active_id?;
        self.get(id)
    }

    pub fn get(&self, id: TabId) -> Option<&TabMeta> {
        self.tabs.iter().find(|t| t.id == id)
    }

    pub fn get_mut(&mut self, id: TabId) -> Option<&mut TabMeta> {
        self.tabs.iter_mut().find(|t| t.id == id)
    }

    pub fn has_closed_tabs(&self) -> bool {
        !self.closed_tabs.is_empty()
    }

    pub fn activate_tab(&mut self, id: TabId) -> bool {
        if self.tabs.iter().any(|t| t.id == id) {
            self.set_active_internal(Some(id));
            true
        } else {
            false
        }
    }

    pub fn activate_next(&mut self) -> Option<TabId> {
        if self.tabs.is_empty() {
            return None;
        }
        let next_idx = self
            .active_index()
            .map_or(0, |i| (i + 1) % self.tabs.len());
        let id = self.tabs[next_idx].id;
        self.set_active_internal(Some(id));
        Some(id)
    }

    pub fn activate_prev(&mut self) -> Option<TabId> {
        if self.tabs.is_empty() {
            return None;
        }
        let prev_idx = self
            .active_index()
            .map_or(0, |i| if i == 0 { self.tabs.len() - 1 } else { i - 1 });
        let id = self.tabs[prev_idx].id;
        self.set_active_internal(Some(id));
        Some(id)
    }

    /// Slots 1..=8 jump to 1-based position if present; slot 9 jumps to the last tab.
    pub fn activate_slot(&mut self, slot: u8) -> Option<TabId> {
        if self.tabs.is_empty() {
            return None;
        }
        let idx = match slot {
            1..=8 => {
                let i = (slot - 1) as usize;
                if i < self.tabs.len() {
                    i
                } else {
                    return None;
                }
            }
            9 => self.tabs.len() - 1,
            _ => return None,
        };
        let id = self.tabs[idx].id;
        self.set_active_internal(Some(id));
        Some(id)
    }

    pub fn close_tab(&mut self, id: TabId) -> Option<CloseTabOutcome> {
        let index = self.tabs.iter().position(|t| t.id == id)?;
        let removed = self.tabs.remove(index);

        if self.closed_tabs.len() == MAX_CLOSED_TABS {
            self.closed_tabs.pop_front();
        }
        self.closed_tabs.push_back(ClosedTab {
            url: removed.url,
            title: removed.title,
            favicon_url: removed.favicon_url,
            is_internal_newtab: removed.is_internal_newtab,
            pinned: removed.pinned,
            index,
        });

        let mut replacement_new_tab = None;
        let new_active_id = if self.tabs.is_empty() {
            let new_id = self.create_tab(NEWTAB_URL, true, None, true);
            replacement_new_tab = Some(new_id);
            new_id
        } else if self.active_id == Some(id) {
            let preferred = removed
                .opener_id
                .filter(|opener| self.tabs.iter().any(|t| t.id == *opener));
            let next_id = preferred.unwrap_or_else(|| self.tabs[index.min(self.tabs.len() - 1)].id);
            self.set_active_internal(Some(next_id));
            next_id
        } else {
            self.active_id.unwrap_or(self.tabs[0].id)
        };

        Some(CloseTabOutcome {
            closed_id: id,
            replacement_new_tab,
            new_active_id,
        })
    }

    pub fn reopen_closed_tab(&mut self) -> Option<TabId> {
        let closed = self.closed_tabs.pop_back()?;
        let id = self.next_id;
        self.next_id += 1;

        let pinned_count = self.pinned_count();
        let insert_idx = if closed.pinned {
            closed.index.min(pinned_count)
        } else {
            closed.index.clamp(pinned_count, self.tabs.len())
        };

        let security_state = classify_url_security(&closed.url);
        self.tabs.insert(
            insert_idx,
            TabMeta {
                id,
                title: closed.title,
                url: closed.url,
                favicon_url: closed.favicon_url,
                is_internal_newtab: closed.is_internal_newtab,
                pinned: closed.pinned,
                is_playing_audio: false,
                is_muted: false,
                is_fullscreen: false,
                opener_id: None,
                can_go_back: false,
                can_go_forward: false,
                is_loading: false,
                security_state,
                blocked_count: 0,
                cosmetic_exceptions: HashSet::new(),
                cosmetic_generichide: false,
                doc_script_id: None,
                hidden_since: None,
                suspend_in_flight: false,
                lifecycle: TabLifecycle::Lazy,
            },
        );
        self.set_active_internal(Some(id));
        Some(id)
    }

    pub fn toggle_pin(&mut self, id: TabId) -> bool {
        let Some(pos) = self.tabs.iter().position(|t| t.id == id) else {
            return false;
        };
        let mut tab = self.tabs.remove(pos);
        tab.pinned = !tab.pinned;
        let pinned_count = self.pinned_count();
        self.tabs.insert(pinned_count, tab);
        true
    }

    /// Reorders `dragged_id` to `target_id`'s index while preserving the pinned-before-unpinned invariant.
    pub fn reorder_tab(&mut self, dragged_id: TabId, target_id: TabId) -> bool {
        if dragged_id == target_id {
            return false;
        }
        let Some(from_idx) = self.tabs.iter().position(|t| t.id == dragged_id) else {
            return false;
        };
        let Some(target_idx) = self.tabs.iter().position(|t| t.id == target_id) else {
            return false;
        };

        let dragged_pinned = self.tabs[from_idx].pinned;
        let target_pinned = self.tabs[target_idx].pinned;

        let tab = self.tabs.remove(from_idx);
        let pinned_count_after = self.pinned_count();

        let insert_idx = if dragged_pinned == target_pinned {
            target_idx.min(self.tabs.len())
        } else {
            pinned_count_after
        };

        let clamped = if dragged_pinned {
            insert_idx.min(pinned_count_after)
        } else {
            insert_idx.clamp(pinned_count_after, self.tabs.len())
        };

        self.tabs.insert(clamped, tab);
        true
    }

    fn set_active_internal(&mut self, next: Option<TabId>) {
        let prev = self.active_id;
        let now = Instant::now();
        if prev != next {
            if let Some(prev_id) = prev {
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == prev_id) {
                    tab.hidden_since = Some(now);
                }
            }
        }
        if let Some(next_id) = next {
            if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == next_id) {
                tab.hidden_since = None;
            }
        }
        self.active_id = next;
    }

    fn active_index(&self) -> Option<usize> {
        let active = self.active_id?;
        self.tabs.iter().position(|t| t.id == active)
    }

    fn pinned_count(&self) -> usize {
        self.tabs.iter().take_while(|t| t.pinned).count()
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
    fn cycles_and_jumps_to_tab_slots() {
        let mut mgr = TabManager::new();
        let t1 = mgr.create_tab("https://one.test", false, None, true);
        let t2 = mgr.create_tab("https://two.test", false, None, false);
        let t3 = mgr.create_tab("https://three.test", false, None, false);

        assert_eq!(mgr.active_id(), Some(t1));
        assert_eq!(mgr.activate_next(), Some(t2));
        assert_eq!(mgr.activate_next(), Some(t3));
        assert_eq!(mgr.activate_next(), Some(t1));
        assert_eq!(mgr.activate_prev(), Some(t3));

        assert_eq!(mgr.activate_slot(1), Some(t1));
        assert_eq!(mgr.activate_slot(2), Some(t2));
        assert_eq!(mgr.activate_slot(8), None);
        assert_eq!(mgr.activate_slot(9), Some(t3));
    }

    #[test]
    fn closes_tabs_returns_to_opener_and_replaces_last() {
        let mut mgr = TabManager::new();
        let opener = mgr.create_tab("https://app.test", false, None, true);
        let other = mgr.create_tab("https://other.test", false, None, false);
        let popup = mgr.create_tab("https://oauth.test", false, Some(opener), true);

        let out = mgr.close_tab(popup).unwrap();
        assert_eq!(out.new_active_id, opener);
        assert_eq!(out.replacement_new_tab, None);

        let out2 = mgr.close_tab(opener).unwrap();
        assert_eq!(out2.new_active_id, other);

        let out3 = mgr.close_tab(other).unwrap();
        assert!(out3.replacement_new_tab.is_some());
        assert_eq!(out3.new_active_id, out3.replacement_new_tab.unwrap());
        assert_eq!(mgr.tabs().len(), 1);
        assert!(mgr.active_tab().unwrap().is_internal_newtab);
    }

    #[test]
    fn reopens_closed_tabs_and_caps_at_twenty() {
        let mut mgr = TabManager::new();
        let anchor = mgr.create_tab(NEWTAB_URL, true, None, true);

        for i in 1..=25 {
            let id = mgr.create_tab(format!("https://site{i}.test"), false, None, true);
            mgr.close_tab(id);
        }

        let mut reopened_urls = Vec::new();
        while let Some(id) = mgr.reopen_closed_tab() {
            reopened_urls.push(mgr.get(id).unwrap().url.clone());
        }

        assert_eq!(reopened_urls.len(), MAX_CLOSED_TABS);
        assert_eq!(reopened_urls.first().unwrap(), "https://site25.test");
        assert_eq!(reopened_urls.last().unwrap(), "https://site6.test");
        assert!(mgr.get(anchor).is_some());
    }

    #[test]
    fn pins_and_reorders_preserving_pinned_block() {
        let mut mgr = TabManager::new();
        let a = mgr.create_tab("https://a.test", false, None, true);
        let b = mgr.create_tab("https://b.test", false, None, false);
        let c = mgr.create_tab("https://c.test", false, None, false);
        let d = mgr.create_tab("https://d.test", false, None, false);

        assert!(mgr.toggle_pin(c));
        assert!(mgr.toggle_pin(a));
        let ids: Vec<TabId> = mgr.tabs().iter().map(|t| t.id).collect();
        assert_eq!(ids, vec![c, a, b, d]);

        // Reorder within pinned group
        assert!(mgr.reorder_tab(a, c));
        let ids: Vec<TabId> = mgr.tabs().iter().map(|t| t.id).collect();
        assert_eq!(ids, vec![a, c, b, d]);

        // Reorder within unpinned group
        assert!(mgr.reorder_tab(d, b));
        let ids: Vec<TabId> = mgr.tabs().iter().map(|t| t.id).collect();
        assert_eq!(ids, vec![a, c, d, b]);

        // Cross-group drag keeps pinned invariant intact
        assert!(mgr.reorder_tab(b, a));
        let ids: Vec<TabId> = mgr.tabs().iter().map(|t| t.id).collect();
        assert_eq!(ids, vec![a, c, b, d]);
        assert!(mgr.get(a).unwrap().pinned);
        assert!(mgr.get(c).unwrap().pinned);
        assert!(!mgr.get(b).unwrap().pinned);

        // Unpin moves to start of unpinned block
        assert!(mgr.toggle_pin(a));
        let ids: Vec<TabId> = mgr.tabs().iter().map(|t| t.id).collect();
        assert_eq!(ids, vec![c, a, b, d]);
        assert!(!mgr.get(a).unwrap().pinned);
    }

    #[test]
    fn restores_tabs_lazily_preserving_order_pin_and_active() {
        let mut mgr = TabManager::new();
        let active = mgr.restore_tabs(vec![
            SavedTabRow {
                url: "https://one.test/".into(),
                title: "One".into(),
                favicon_url: String::new(),
                pinned: true,
                is_active: false,
            },
            SavedTabRow {
                url: "https://two.test/".into(),
                title: "Two".into(),
                favicon_url: String::new(),
                pinned: false,
                is_active: true,
            },
        ]);
        assert_eq!(mgr.tabs().len(), 2);
        assert_eq!(mgr.active_id(), Some(active));
        assert_eq!(mgr.active_tab().unwrap().url, "https://two.test/");
        assert!(mgr.tabs().iter().all(|t| t.lifecycle == TabLifecycle::Lazy));
        assert!(mgr.tabs()[0].pinned);
        assert_eq!(mgr.to_saved_rows().len(), 2);
    }

    #[test]
    fn classifies_url_security_states() {
        assert_eq!(classify_url_security(NEWTAB_URL), SecurityState::Internal);
        assert_eq!(classify_url_security("about:blank"), SecurityState::Internal);
        assert_eq!(
            classify_url_security("https://example.com/"),
            SecurityState::Secure
        );
        assert_eq!(
            classify_url_security("http://example.com/"),
            SecurityState::NotSecure
        );
    }

    #[test]
    fn enforces_sleeping_tab_policy() {
        let m9 = Some(Duration::from_secs(9 * 60 + 59));
        let m10 = Some(Duration::from_secs(10 * 60));
        let h1 = Some(Duration::from_secs(60 * 60));
        let h2 = Some(Duration::from_secs(120 * 60));

        // Active tab, disabled setting, audio, and downloading never sleep
        assert_eq!(
            evaluate_sleep_action(true, TabLifecycle::Ready, false, h2, false, false, true),
            SleepAction::None
        );
        assert_eq!(
            evaluate_sleep_action(false, TabLifecycle::Ready, false, h2, false, false, false),
            SleepAction::None
        );
        assert_eq!(
            evaluate_sleep_action(false, TabLifecycle::Ready, false, h2, true, false, true),
            SleepAction::None
        );
        assert_eq!(
            evaluate_sleep_action(false, TabLifecycle::Ready, false, h2, false, true, true),
            SleepAction::None
        );

        // Hidden thresholds: <10m None, 10m Suspend, 1h Unload
        assert_eq!(
            evaluate_sleep_action(false, TabLifecycle::Ready, false, m9, false, false, true),
            SleepAction::None
        );
        assert_eq!(
            evaluate_sleep_action(false, TabLifecycle::Ready, false, m10, false, false, true),
            SleepAction::Suspend
        );
        assert_eq!(
            evaluate_sleep_action(false, TabLifecycle::Suspended, false, m10, false, false, true),
            SleepAction::None
        );
        assert_eq!(
            evaluate_sleep_action(false, TabLifecycle::Suspended, false, h1, false, false, true),
            SleepAction::Unload
        );
        assert_eq!(
            evaluate_sleep_action(false, TabLifecycle::Ready, false, h1, false, false, true),
            SleepAction::Unload
        );
        assert_eq!(
            evaluate_sleep_action(false, TabLifecycle::Lazy, false, h2, false, false, true),
            SleepAction::None
        );
    }
}
