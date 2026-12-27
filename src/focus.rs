use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use url::{form_urlencoded, Url};
use windows::Win32::System::SystemInformation::GetLocalTime;

pub const UNLOCK_WAIT_SECS: u64 = 30;
const UNLOCK_CONFIRM_WINDOW_SECS: u64 = 20;
pub const BLOCKED_PAGE_PREFIX: &str = "https://newtab.lightbrowser/blocked.html";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalClockTime {
    pub date_key: String,
    pub weekday: u8, // 0 = Sunday .. 6 = Saturday
    pub minute_of_day: u16,
}

pub fn current_local_time() -> LocalClockTime {
    let st = unsafe { GetLocalTime() };
    LocalClockTime {
        date_key: format!("{:04}-{:02}-{:02}", st.wYear, st.wMonth, st.wDay),
        weekday: (st.wDayOfWeek % 7) as u8,
        minute_of_day: st.wHour.saturating_mul(60).saturating_add(st.wMinute),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlatformRule {
    pub id: String,
    pub platform: String,
    pub label: String,
    pub hosts: Vec<String>,
    #[serde(default)]
    pub block_whole_site: bool,
    #[serde(default)]
    pub block_paths: Vec<String>,
    #[serde(default)]
    pub hide_selectors: Vec<String>,
    #[serde(default)]
    pub disable_autoplay: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FocusRuleFile {
    pub version: u32,
    pub rules: Vec<PlatformRule>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FocusSchedule {
    pub id: u64,
    pub name: String,
    pub enabled: bool,
    pub start_minute: u16,
    pub end_minute: u16,
    pub days: [bool; 7],
    pub rule_ids: Vec<String>,
    pub include_custom_blocklist: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SiteTimeLimit {
    pub host: String,
    pub daily_limit_minutes: u32,
    pub used_seconds: u32,
    pub last_reset_date: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FocusConfig {
    pub master_enabled: bool,
    pub toggles: HashMap<String, bool>,
    pub custom_blocklist: Vec<String>,
    pub schedules: Vec<FocusSchedule>,
    pub time_limits: Vec<SiteTimeLimit>,
    pub next_schedule_id: u64,
}

impl Default for FocusConfig {
    fn default() -> Self {
        let mut toggles = HashMap::new();
        for rule in default_rule_file().rules {
            toggles.insert(rule.id, true);
        }
        Self {
            master_enabled: false,
            toggles,
            custom_blocklist: Vec::new(),
            schedules: Vec::new(),
            time_limits: Vec::new(),
            next_schedule_id: 1,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnlockAction {
    DisableMaster,
    DisableRule { rule_id: String },
    RemoveCustomPattern { pattern: String },
    DisableSchedule { schedule_id: u64 },
    DeleteSchedule { schedule_id: u64 },
    RaiseOrRemoveLimit {
        host: String,
        new_minutes: Option<u32>,
    },
}

pub struct PendingUnlock {
    pub id: u64,
    pub description: String,
    pub action: UnlockAction,
    pub ready_at: Instant,
    pub expires_at: Instant,
}

#[derive(Debug, Clone, Serialize)]
pub struct PendingUnlockDto {
    pub id: u64,
    pub description: String,
    pub remaining_secs: u64,
    pub ready: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FocusBlockDecision {
    pub reason: String,
    pub rule_label: String,
}

#[derive(Debug, Default)]
pub struct TickOutcome {
    pub dirty_persist: bool,
    pub newly_exhausted: bool,
}

pub struct FocusEngine {
    pub rules_path: PathBuf,
    pub rules: Vec<PlatformRule>,
    pub config: FocusConfig,
    pending_unlock: Option<PendingUnlock>,
    next_unlock_id: u64,
    ticks_since_persist: u32,
}

impl FocusEngine {
    pub fn new(rules_path: PathBuf, saved_config_json: Option<&str>) -> Self {
        let rules = load_or_seed_rules(&rules_path);
        let mut config: FocusConfig = saved_config_json
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or_default();

        for r in &rules {
            config.toggles.entry(r.id.clone()).or_insert(true);
        }

        Self {
            rules_path,
            rules,
            config,
            pending_unlock: None,
            next_unlock_id: 1,
            ticks_since_persist: 0,
        }
    }

    pub fn reload_rules_from_disk(&mut self) -> Result<usize, String> {
        let text = fs::read_to_string(&self.rules_path)
            .map_err(|e| format!("Failed to read {}: {e}", self.rules_path.display()))?;
        let parsed: FocusRuleFile = serde_json::from_str(&text)
            .map_err(|e| format!("Invalid focus_rules.json: {e}"))?;
        for r in &parsed.rules {
            self.config.toggles.entry(r.id.clone()).or_insert(true);
        }
        let count = parsed.rules.len();
        self.rules = parsed.rules;
        Ok(count)
    }

    pub fn serialize_config(&self) -> String {
        serde_json::to_string(&self.config).unwrap_or_default()
    }

    pub fn is_any_blocking_active(&self, now: &LocalClockTime) -> bool {
        self.config.master_enabled
            || self.config.schedules.iter().any(|s| schedule_matches(s, now))
            || !self.config.time_limits.is_empty()
    }

    pub fn active_rule_ids(&self, now: &LocalClockTime) -> HashSet<&str> {
        let mut active = HashSet::new();
        if self.config.master_enabled {
            for r in &self.rules {
                if self.config.toggles.get(&r.id).copied().unwrap_or(false) {
                    active.insert(r.id.as_str());
                }
            }
        }
        for sched in &self.config.schedules {
            if schedule_matches(sched, now) {
                for id in &sched.rule_ids {
                    active.insert(id.as_str());
                }
            }
        }
        active
    }

    pub fn is_custom_blocklist_active(&self, now: &LocalClockTime) -> bool {
        self.config.master_enabled
            || self
                .config
                .schedules
                .iter()
                .any(|s| s.include_custom_blocklist && schedule_matches(s, now))
    }

    pub fn is_rule_currently_enforced(&self, rule_id: &str, now: &LocalClockTime) -> bool {
        self.active_rule_ids(now).contains(rule_id)
    }

    pub fn is_schedule_currently_active(&self, schedule_id: u64, now: &LocalClockTime) -> bool {
        self.config
            .schedules
            .iter()
            .find(|s| s.id == schedule_id)
            .is_some_and(|s| schedule_matches(s, now))
    }

    /// Evaluates whether `url` must be blocked by platform rules, custom blocklist, schedules,
    /// or daily time limits. Applied identically across every profile and private window.
    pub fn check_url_blocked(
        &self,
        url: &str,
        now: &LocalClockTime,
    ) -> Option<FocusBlockDecision> {
        if is_exempt_internal_url(url) {
            return None;
        }
        let parsed = Url::parse(url).ok()?;
        let scheme = parsed.scheme();
        if scheme != "http" && scheme != "https" {
            return None;
        }
        let host = parsed.host_str()?.to_ascii_lowercase();
        let path = parsed.path();

        // 1. Daily time limits (always active across all profiles and private windows)
        for limit in &self.config.time_limits {
            if host_matches(&host, &limit.host)
                && limit.used_seconds >= limit.daily_limit_minutes.saturating_mul(60)
            {
                return Some(FocusBlockDecision {
                    reason: format!(
                        "Daily time limit reached for {} ({} min/day). Resets at midnight.",
                        limit.host, limit.daily_limit_minutes
                    ),
                    rule_label: format!("Time limit: {}", limit.host),
                });
            }
        }

        // 2. Active platform rules (master switch OR active schedule)
        let active_ids = self.active_rule_ids(now);
        for rule in &self.rules {
            if !active_ids.contains(rule.id.as_str()) {
                continue;
            }
            if !rule.hosts.iter().any(|h| host_matches(&host, h)) {
                continue;
            }
            if rule.block_whole_site {
                return Some(FocusBlockDecision {
                    reason: format!("{} is blocked while Focus Mode is active.", rule.platform),
                    rule_label: format!("{} · {}", rule.platform, rule.label),
                });
            }
            if rule.block_paths.iter().any(|p| path_matches_rule(path, p)) {
                return Some(FocusBlockDecision {
                    reason: format!(
                        "{} ({}) is blocked while Focus Mode is active.",
                        rule.platform, rule.label
                    ),
                    rule_label: format!("{} · {}", rule.platform, rule.label),
                });
            }
        }

        // 3. Custom blocklist (active under master switch OR schedule with custom blocklist)
        if self.is_custom_blocklist_active(now) {
            for pattern in &self.config.custom_blocklist {
                if custom_pattern_matches(url, &host, path, pattern) {
                    return Some(FocusBlockDecision {
                        reason: format!("Blocked by custom Focus Mode rule \"{pattern}\"."),
                        rule_label: format!("Custom block: {pattern}"),
                    });
                }
            }
        }

        None
    }

    /// Generates an idempotent page CSS/JS injection for allowed pages on monitored platforms
    /// (e.g., hiding Shorts shelves, recommendations, feeds, or disabling YouTube autoplay).
    pub fn page_script_for_url(&self, url: &str, now: &LocalClockTime) -> Option<String> {
        if is_exempt_internal_url(url) {
            return None;
        }
        let parsed = Url::parse(url).ok()?;
        let host = parsed.host_str()?.to_ascii_lowercase();
        let active_ids = self.active_rule_ids(now);

        let mut selectors: Vec<&str> = Vec::new();
        let mut disable_autoplay = false;

        for rule in &self.rules {
            if !active_ids.contains(rule.id.as_str()) {
                continue;
            }
            if !rule.hosts.iter().any(|h| host_matches(&host, h)) {
                continue;
            }
            for sel in &rule.hide_selectors {
                selectors.push(sel.as_str());
            }
            if rule.disable_autoplay {
                disable_autoplay = true;
            }
        }

        if selectors.is_empty() && !disable_autoplay {
            return None;
        }

        let css = if selectors.is_empty() {
            String::new()
        } else {
            format!("{} {{ display: none !important; }}", selectors.join(", "))
        };
        let css_json = serde_json::to_string(&css).unwrap_or_else(|_| "\"\"".to_string());
        let stop_autoplay = if disable_autoplay { "true" } else { "false" };

        Some(format!(
            r#"(function(){{
  const css = {css_json};
  const stopAutoplay = {stop_autoplay};
  function applyCss() {{
    const root = document.head || document.documentElement;
    if (!root) return false;
    let el = document.getElementById("__lb_focus_css");
    if (!el) {{
      el = document.createElement("style");
      el.id = "__lb_focus_css";
      root.appendChild(el);
    }}
    el.textContent = css;
    return true;
  }}
  if (!applyCss()) {{
    document.addEventListener("DOMContentLoaded", applyCss, {{ once: true }});
  }}
  if (stopAutoplay && !window.__lbFocusAutoplayGuard) {{
    window.__lbFocusAutoplayGuard = true;
    const disable = () => {{
      const btn = document.querySelector(".ytp-autonav-toggle-button[aria-checked='true']");
      if (btn) btn.click();
      const cancel = document.querySelector(".ytp-autonav-endscreen-upnext-cancel-button");
      if (cancel) cancel.click();
    }};
    disable();
    setInterval(disable, 1500);
  }}
}})();"#
        ))
    }

    /// Advances daily timers by 1 second ONLY for `foreground_active_url` (when the browser window
    /// is the Win32 foreground window and the matching tab is visible & active). Resets at midnight.
    pub fn tick_second(
        &mut self,
        foreground_active_url: Option<&str>,
        now: &LocalClockTime,
    ) -> TickOutcome {
        let mut outcome = TickOutcome::default();

        // Midnight reset check
        for limit in &mut self.config.time_limits {
            if limit.last_reset_date != now.date_key {
                limit.used_seconds = 0;
                limit.last_reset_date = now.date_key.clone();
                outcome.dirty_persist = true;
            }
        }

        if let Some(url) = foreground_active_url {
            if !is_exempt_internal_url(url) {
                if let Ok(parsed) = Url::parse(url) {
                    if let Some(host) = parsed.host_str().map(|h| h.to_ascii_lowercase()) {
                        let mut ticked = false;
                        for limit in &mut self.config.time_limits {
                            if host_matches(&host, &limit.host) {
                                let max_secs = limit.daily_limit_minutes.saturating_mul(60);
                                let was_exhausted = limit.used_seconds >= max_secs;
                                if !was_exhausted {
                                    limit.used_seconds = limit.used_seconds.saturating_add(1);
                                    ticked = true;
                                    if limit.used_seconds >= max_secs {
                                        outcome.newly_exhausted = true;
                                        outcome.dirty_persist = true;
                                    }
                                }
                            }
                        }
                        if ticked {
                            self.ticks_since_persist += 1;
                            if self.ticks_since_persist >= 10 {
                                self.ticks_since_persist = 0;
                                outcome.dirty_persist = true;
                            }
                        }
                    }
                }
            }
        }

        outcome
    }

    // ---- 30-second unlock wait ----

    pub fn start_unlock(
        &mut self,
        action: UnlockAction,
        description: String,
        now: Instant,
    ) -> u64 {
        let id = self.next_unlock_id;
        self.next_unlock_id += 1;
        let ready_at = now + Duration::from_secs(UNLOCK_WAIT_SECS);
        let expires_at = ready_at + Duration::from_secs(UNLOCK_CONFIRM_WINDOW_SECS);
        self.pending_unlock = Some(PendingUnlock {
            id,
            description,
            action,
            ready_at,
            expires_at,
        });
        id
    }

    pub fn cancel_unlock(&mut self) {
        self.pending_unlock = None;
    }

    pub fn confirm_unlock(&mut self, id: u64, now: Instant) -> Result<UnlockAction, String> {
        let Some(pending) = &self.pending_unlock else {
            return Err("No unlock countdown is active.".to_string());
        };
        if pending.id != id {
            return Err("Unlock request expired or superseded.".to_string());
        }
        if now < pending.ready_at {
            let rem = pending.ready_at.saturating_duration_since(now).as_secs() + 1;
            return Err(format!("Please wait {rem} more second(s) before unlocking."));
        }
        if now > pending.expires_at {
            self.pending_unlock = None;
            return Err("Unlock window expired; please start again.".to_string());
        }
        Ok(self.pending_unlock.take().unwrap().action)
    }

    pub fn pending_unlock_dto(&mut self, now: Instant) -> Option<PendingUnlockDto> {
        if let Some(p) = &self.pending_unlock {
            if now > p.expires_at {
                self.pending_unlock = None;
                return None;
            }
            let ready = now >= p.ready_at;
            let remaining_secs = if ready {
                0
            } else {
                let d = p.ready_at.saturating_duration_since(now);
                d.as_secs() + u64::from(d.subsec_nanos() > 0)
            };
            return Some(PendingUnlockDto {
                id: p.id,
                description: p.description.clone(),
                remaining_secs,
                ready,
            });
        }
        None
    }

    pub fn has_pending_unlock(&self) -> bool {
        self.pending_unlock.is_some()
    }
}

pub fn build_blocked_page_url(blocked_url: &str, reason: &str, rule_label: &str) -> String {
    let mut qs = form_urlencoded::Serializer::new(String::new());
    qs.append_pair("reason", reason);
    qs.append_pair("rule", rule_label);
    qs.append_pair("url", blocked_url);
    format!("{BLOCKED_PAGE_PREFIX}?{}", qs.finish())
}

pub fn normalize_host_input(raw: &str) -> Option<String> {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(u) = Url::parse(&trimmed) {
        if let Some(h) = u.host_str() {
            return Some(h.trim_start_matches("www.").to_string());
        }
    }
    let stripped = trimmed
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .trim_start_matches("www.");
    if stripped.contains('.') && !stripped.chars().any(char::is_whitespace) {
        Some(stripped.to_string())
    } else {
        None
    }
}

fn is_exempt_internal_url(url: &str) -> bool {
    url.is_empty()
        || url.starts_with("https://newtab.lightbrowser/")
        || url.starts_with("https://appassets.lightbrowser/")
        || url.starts_with("about:")
}

fn host_matches(actual_host: &str, rule_host: &str) -> bool {
    let h = actual_host.to_ascii_lowercase();
    let r = rule_host.trim().to_ascii_lowercase();
    let r = r.trim_start_matches("www.");
    !r.is_empty() && (h == r || h.ends_with(&format!(".{r}")))
}

fn path_matches_rule(actual_path: &str, rule_path: &str) -> bool {
    let ap = actual_path.to_ascii_lowercase();
    let rp = rule_path.trim().to_ascii_lowercase();
    if rp == "/" {
        return ap.is_empty() || ap == "/";
    }
    let clean = rp.trim_end_matches('/');
    ap == clean || ap.starts_with(&format!("{clean}/"))
}

fn schedule_matches(sched: &FocusSchedule, now: &LocalClockTime) -> bool {
    if !sched.enabled {
        return false;
    }
    let day_idx = (now.weekday as usize) % 7;
    if !sched.days[day_idx] {
        return false;
    }
    if sched.start_minute == sched.end_minute {
        return true;
    }
    if sched.start_minute < sched.end_minute {
        now.minute_of_day >= sched.start_minute && now.minute_of_day < sched.end_minute
    } else {
        // Overnight schedule (e.g., 22:00 to 06:00)
        now.minute_of_day >= sched.start_minute || now.minute_of_day < sched.end_minute
    }
}

fn custom_pattern_matches(full_url: &str, host: &str, path: &str, raw_pattern: &str) -> bool {
    let pat = raw_pattern.trim().to_ascii_lowercase();
    if pat.is_empty() {
        return false;
    }
    if pat.contains('*') {
        let lower_full = full_url.to_ascii_lowercase();
        let host_path = format!("{host}{}", path.to_ascii_lowercase());
        return wildcard_match(&pat, &lower_full) || wildcard_match(&pat, &host_path);
    }
    let no_scheme = pat
        .strip_prefix("https://")
        .or_else(|| pat.strip_prefix("http://"))
        .unwrap_or(&pat);
    if let Some((pat_host, pat_path)) = no_scheme.split_once('/') {
        let wanted_path = format!("/{pat_path}");
        host_matches(host, pat_host) && path_matches_rule(path, &wanted_path)
    } else {
        host_matches(host, no_scheme)
    }
}

fn wildcard_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star_idx, mut match_idx) = (None, 0usize);

    while ti < t.len() {
        if pi < p.len() && p[pi] == t[ti] {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star_idx = Some(pi);
            match_idx = ti;
            pi += 1;
        } else if let Some(si) = star_idx {
            pi = si + 1;
            match_idx += 1;
            ti = match_idx;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

fn load_or_seed_rules(path: &PathBuf) -> Vec<PlatformRule> {
    if let Ok(text) = fs::read_to_string(path) {
        if let Ok(parsed) = serde_json::from_str::<FocusRuleFile>(&text) {
            return parsed.rules;
        }
    }
    let defaults = default_rule_file();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(pretty) = serde_json::to_string_pretty(&defaults) {
        let _ = fs::write(path, pretty);
    }
    defaults.rules
}

pub fn default_rule_file() -> FocusRuleFile {
    FocusRuleFile {
        version: 1,
        rules: vec![
            PlatformRule {
                id: "yt_shorts".into(),
                platform: "YouTube".into(),
                label: "Shorts (/shorts/ & Shorts sections)".into(),
                hosts: vec!["youtube.com".into()],
                block_whole_site: false,
                block_paths: vec!["/shorts".into()],
                hide_selectors: vec![
                    "ytd-reel-shelf-renderer".into(),
                    "ytd-rich-shelf-renderer[is-shorts]".into(),
                    "ytd-mini-guide-entry-renderer a[title=\"Shorts\"]".into(),
                    "ytd-guide-entry-renderer a[title=\"Shorts\"]".into(),
                    "a[href^=\"/shorts\"]".into(),
                    "ytm-reel-shelf-renderer".into(),
                ],
                disable_autoplay: false,
            },
            PlatformRule {
                id: "yt_home_recs".into(),
                platform: "YouTube".into(),
                label: "Home recommendations".into(),
                hosts: vec!["youtube.com".into()],
                block_whole_site: false,
                block_paths: vec![],
                hide_selectors: vec![
                    "ytd-browse[page-subtype=\"home\"] ytd-rich-grid-renderer".into(),
                    "ytd-browse[page-subtype=\"home\"] #contents".into(),
                    "#related".into(),
                ],
                disable_autoplay: false,
            },
            PlatformRule {
                id: "yt_autoplay".into(),
                platform: "YouTube".into(),
                label: "Stop autoplay".into(),
                hosts: vec!["youtube.com".into()],
                block_whole_site: false,
                block_paths: vec![],
                hide_selectors: vec![
                    "button[data-tooltip-target-id=\"ytp-autonav-toggle-button\"]".into(),
                    ".ytp-autonav-endscreen-upnext-container".into(),
                ],
                disable_autoplay: true,
            },
            PlatformRule {
                id: "ig_reels".into(),
                platform: "Instagram".into(),
                label: "Reels (/reels/, /reel/ & Reels button)".into(),
                hosts: vec!["instagram.com".into()],
                block_whole_site: false,
                block_paths: vec!["/reels".into(), "/reel".into()],
                hide_selectors: vec![
                    "a[href*=\"/reels\"]".into(),
                    "a[href*=\"/reel/\"]".into(),
                ],
                disable_autoplay: false,
            },
            PlatformRule {
                id: "ig_explore".into(),
                platform: "Instagram".into(),
                label: "Explore (/explore/ & Explore button)".into(),
                hosts: vec!["instagram.com".into()],
                block_whole_site: false,
                block_paths: vec!["/explore".into()],
                hide_selectors: vec![
                    "a[href=\"/explore/\"]".into(),
                    "a[href^=\"/explore\"]".into(),
                ],
                disable_autoplay: false,
            },
            PlatformRule {
                id: "fb_reels".into(),
                platform: "Facebook".into(),
                label: "Reels (/reel/ & Reels sections)".into(),
                hosts: vec!["facebook.com".into()],
                block_whole_site: false,
                block_paths: vec!["/reel".into(), "/reels".into()],
                hide_selectors: vec![
                    "a[href*=\"/reel\"]".into(),
                    "[aria-label*=\"Reels\"]".into(),
                    "div[data-pagelet*=\"Reels\"]".into(),
                ],
                disable_autoplay: false,
            },
            PlatformRule {
                id: "fb_feed".into(),
                platform: "Facebook".into(),
                label: "News feed".into(),
                hosts: vec!["facebook.com".into()],
                block_whole_site: false,
                block_paths: vec![],
                hide_selectors: vec![
                    "div[role=\"feed\"]".into(),
                    "div[data-pagelet^=\"FeedUnit\"]".into(),
                ],
                disable_autoplay: false,
            },
            PlatformRule {
                id: "tt_whole_site".into(),
                platform: "TikTok".into(),
                label: "Block whole site".into(),
                hosts: vec!["tiktok.com".into()],
                block_whole_site: true,
                block_paths: vec![],
                hide_selectors: vec![],
                disable_autoplay: false,
            },
            PlatformRule {
                id: "tt_foryou".into(),
                platform: "TikTok".into(),
                label: "For You (/ and /foryou & button)".into(),
                hosts: vec!["tiktok.com".into()],
                block_whole_site: false,
                block_paths: vec!["/".into(), "/foryou".into()],
                hide_selectors: vec![
                    "a[href=\"/foryou\"]".into(),
                    "[data-e2e=\"nav-foryou\"]".into(),
                ],
                disable_autoplay: false,
            },
            PlatformRule {
                id: "rd_popular".into(),
                platform: "Reddit".into(),
                label: "Popular (/r/popular & Popular button)".into(),
                hosts: vec!["reddit.com".into()],
                block_whole_site: false,
                block_paths: vec!["/r/popular".into()],
                hide_selectors: vec![
                    "a[href=\"/r/popular/\"]".into(),
                    "a[href=\"/r/popular\"]".into(),
                    "left-nav-popular-item".into(),
                    "[data-testid=\"popular-link\"]".into(),
                ],
                disable_autoplay: false,
            },
            PlatformRule {
                id: "rd_suggested".into(),
                platform: "Reddit".into(),
                label: "Suggested posts".into(),
                hosts: vec!["reddit.com".into()],
                block_whole_site: false,
                block_paths: vec![],
                hide_selectors: vec![
                    "shreddit-post[recommendation-source]".into(),
                    "community-recommendation-card".into(),
                    "shreddit-async-loader[bundlename*=\"recommended\"]".into(),
                ],
                disable_autoplay: false,
            },
            PlatformRule {
                id: "x_explore".into(),
                platform: "X".into(),
                label: "Explore (/explore)".into(),
                hosts: vec!["x.com".into(), "twitter.com".into()],
                block_whole_site: false,
                block_paths: vec!["/explore".into()],
                hide_selectors: vec![
                    "a[href=\"/explore\"]".into(),
                    "[data-testid=\"AppTabBar_Explore_Link\"]".into(),
                ],
                disable_autoplay: false,
            },
            PlatformRule {
                id: "x_trending".into(),
                platform: "X".into(),
                label: "Trending panel".into(),
                hosts: vec!["x.com".into(), "twitter.com".into()],
                block_whole_site: false,
                block_paths: vec![],
                hide_selectors: vec![
                    "[aria-label=\"Timeline: Trending now\"]".into(),
                    "[data-testid=\"trend\"]".into(),
                    "[aria-label=\"Timeline: Explore\"]".into(),
                ],
                disable_autoplay: false,
            },
            PlatformRule {
                id: "x_recommended".into(),
                platform: "X".into(),
                label: "Recommended posts".into(),
                hosts: vec!["x.com".into(), "twitter.com".into()],
                block_whole_site: false,
                block_paths: vec![],
                hide_selectors: vec![
                    "[aria-label=\"Who to follow\"]".into(),
                    "[data-testid=\"sidebarColumn\"] [data-testid=\"UserCell\"]".into(),
                ],
                disable_autoplay: false,
            },
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_ID: AtomicU64 = AtomicU64::new(0);

    fn temp_rules_path() -> PathBuf {
        let id = TEST_ID.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "light_browser_focus_rules_{}_{}.json",
            std::process::id(),
            id
        ))
    }

    fn sample_clock(date: &str, weekday: u8, hour: u16, min: u16) -> LocalClockTime {
        LocalClockTime {
            date_key: date.to_string(),
            weekday,
            minute_of_day: hour * 60 + min,
        }
    }

    #[test]
    fn blocks_all_spec_platform_paths_and_honors_individual_toggles() {
        let path = temp_rules_path();
        let mut engine = FocusEngine::new(path.clone(), None);
        engine.config.master_enabled = true;
        // Turn off TikTok whole-site first to test / and /foryou separately
        engine.config.toggles.insert("tt_whole_site".into(), false);
        let now = sample_clock("2026-12-27", 0, 14, 0);

        assert!(engine
            .check_url_blocked("https://www.youtube.com/shorts/abc123", &now)
            .is_some());
        assert!(engine
            .check_url_blocked("https://www.youtube.com/watch?v=abc123", &now)
            .is_none());

        assert!(engine
            .check_url_blocked("https://www.instagram.com/reels/xyz/", &now)
            .is_some());
        assert!(engine
            .check_url_blocked("https://www.instagram.com/reel/xyz/", &now)
            .is_some());
        assert!(engine
            .check_url_blocked("https://www.instagram.com/explore/", &now)
            .is_some());

        assert!(engine
            .check_url_blocked("https://www.facebook.com/reel/999", &now)
            .is_some());

        assert!(engine
            .check_url_blocked("https://www.tiktok.com/", &now)
            .is_some());
        assert!(engine
            .check_url_blocked("https://www.tiktok.com/foryou", &now)
            .is_some());
        assert!(engine
            .check_url_blocked("https://www.tiktok.com/@creator/video/123", &now)
            .is_none());

        engine.config.toggles.insert("tt_whole_site".into(), true);
        assert!(engine
            .check_url_blocked("https://www.tiktok.com/@creator/video/123", &now)
            .is_some());

        assert!(engine
            .check_url_blocked("https://www.reddit.com/r/popular", &now)
            .is_some());
        assert!(engine
            .check_url_blocked("https://www.reddit.com/r/rust", &now)
            .is_none());

        assert!(engine
            .check_url_blocked("https://x.com/explore", &now)
            .is_some());
        assert!(engine
            .check_url_blocked("https://x.com/home", &now)
            .is_none());

        // Page script hides elements & stops autoplay on YouTube
        let script = engine
            .page_script_for_url("https://www.youtube.com/watch?v=1", &now)
            .unwrap();
        assert!(script.contains("ytd-reel-shelf-renderer"));
        assert!(script.contains("stopAutoplay = true"));

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn schedules_and_custom_blocklist_work_including_overnight() {
        let path = temp_rules_path();
        let mut engine = FocusEngine::new(path.clone(), None);
        engine.config.master_enabled = false;
        engine.config.custom_blocklist.push("twitch.tv".into());
        engine
            .config
            .custom_blocklist
            .push("example.com/games/*".into());
        engine.config.schedules.push(FocusSchedule {
            id: 1,
            name: "Night Study".into(),
            enabled: true,
            start_minute: 22 * 60,
            end_minute: 6 * 60,
            days: [true; 7],
            rule_ids: vec!["yt_shorts".into()],
            include_custom_blocklist: true,
        });

        let noon = sample_clock("2026-12-27", 0, 12, 0);
        let late = sample_clock("2026-12-27", 0, 23, 30);

        assert!(engine
            .check_url_blocked("https://www.youtube.com/shorts/1", &noon)
            .is_none());
        assert!(engine
            .check_url_blocked("https://www.youtube.com/shorts/1", &late)
            .is_some());
        assert!(engine
            .check_url_blocked("https://www.twitch.tv/channel", &late)
            .is_some());
        assert!(engine
            .check_url_blocked("https://example.com/games/chess", &late)
            .is_some());

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn foreground_daily_limit_counts_blocks_and_resets_at_midnight() {
        let path = temp_rules_path();
        let mut engine = FocusEngine::new(path.clone(), None);
        let day1 = sample_clock("2026-12-27", 0, 23, 58);
        engine.config.time_limits.push(SiteTimeLimit {
            host: "youtube.com".into(),
            daily_limit_minutes: 1,
            used_seconds: 0,
            last_reset_date: day1.date_key.clone(),
        });

        // Unfocused window (None) never increments timer
        for _ in 0..30 {
            engine.tick_second(None, &day1);
        }
        assert_eq!(engine.config.time_limits[0].used_seconds, 0);

        // Focused window on matching site counts up to 60s and then blocks
        for _ in 0..59 {
            let out = engine.tick_second(Some("https://www.youtube.com/watch?v=1"), &day1);
            assert!(!out.newly_exhausted);
        }
        assert!(engine
            .check_url_blocked("https://www.youtube.com/watch?v=1", &day1)
            .is_none());

        let out60 = engine.tick_second(Some("https://www.youtube.com/watch?v=1"), &day1);
        assert!(out60.newly_exhausted);
        assert!(engine
            .check_url_blocked("https://www.youtube.com/watch?v=1", &day1)
            .is_some());

        // Midnight reset clears usage
        let day2 = sample_clock("2026-12-28", 1, 0, 0);
        let reset = engine.tick_second(None, &day2);
        assert!(reset.dirty_persist);
        assert_eq!(engine.config.time_limits[0].used_seconds, 0);
        assert!(engine
            .check_url_blocked("https://www.youtube.com/watch?v=1", &day2)
            .is_none());

        let _ = fs::remove_file(&path);
    }

    #[test]
    fn enforces_thirty_second_unlock_pause_and_reloads_json_rules() {
        let path = temp_rules_path();
        let mut engine = FocusEngine::new(path.clone(), None);
        let t0 = Instant::now();
        let id = engine.start_unlock(
            UnlockAction::DisableMaster,
            "Disable Focus Mode".into(),
            t0,
        );

        assert!(engine.confirm_unlock(id, t0 + Duration::from_secs(10)).is_err());
        assert!(engine.confirm_unlock(id, t0 + Duration::from_secs(29)).is_err());
        assert_eq!(
            engine
                .confirm_unlock(id, t0 + Duration::from_secs(30))
                .unwrap(),
            UnlockAction::DisableMaster
        );

        // Verify external JSON rules file was seeded and reloads cleanly
        assert!(path.is_file());
        let count = engine.reload_rules_from_disk().unwrap();
        assert_eq!(count, 14);

        let _ = fs::remove_file(&path);
    }
}
