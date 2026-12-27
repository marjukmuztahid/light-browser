use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use url::{form_urlencoded, Url};
use windows::Win32::System::SystemInformation::GetLocalTime;

pub const UNLOCK_WAIT_SECS: u64 = 30;
pub const BLOCKED_PAGE_PREFIX: &str = "https://newtab.lightbrowser/blocked.html";

const GRID_SHAPES: [&str; 9] = [
    "triangle", "hexagon", "star", "moon", "key", "lock", "clock", "shield", "arrow",
];
const GRID_COLORS: [&str; 4] = ["blue", "green", "amber", "coral"];
const TYPING_ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789";
const TYPING_CODE_LEN: usize = 20;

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UnlockStage {
    Grid,
    Typing,
    Cooldown,
}

#[derive(Debug, Clone, Serialize)]
pub struct GridTileDto {
    pub index: usize,
    pub shape: &'static str,
    pub color: &'static str,
    pub selected: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct UnlockModalDto {
    pub id: u64,
    pub description: String,
    pub stage: UnlockStage,
    pub error: Option<String>,
    pub target_shape: &'static str,
    pub target_color: &'static str,
    pub target_count: usize,
    pub selected_count: usize,
    pub grid: Vec<GridTileDto>,
    pub typing_prompt: String,
    pub remaining_secs: u64,
    pub total_secs: u64,
    pub paused: bool,
    pub ready: bool,
}

struct PendingUnlock {
    id: u64,
    description: String,
    action: UnlockAction,
    stage: UnlockStage,
    error: Option<String>,
    target_shape: &'static str,
    target_color: &'static str,
    target_indices: HashSet<usize>,
    selected_indices: HashSet<usize>,
    grid_tiles: Vec<(&'static str, &'static str)>,
    typing_code: String,
    typing_mistakes: u32,
    cooldown_remaining_secs: u64,
    cooldown_paused: bool,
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
    rng_state: u64,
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

        let seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x9E37_79B9_7F4A_7C15)
            ^ (u64::from(std::process::id()).wrapping_mul(0xBF58_476D_1CE4_E5B9));

        Self {
            rules_path,
            rules,
            config,
            pending_unlock: None,
            next_unlock_id: 1,
            rng_state: seed.max(1),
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

    // ---- 3-Step Anti-Impulse Hard Unlock Verification ----

    fn next_rand(&mut self) -> u64 {
        let time_mix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.subsec_nanos() as u64)
            .unwrap_or(0);
        self.rng_state = self
            .rng_state
            .wrapping_add(0x9E37_79B9_7F4A_7C15)
            ^ time_mix;
        let mut z = self.rng_state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn build_grid(&mut self) -> (&'static str, &'static str, HashSet<usize>, Vec<(&'static str, &'static str)>) {
        let target_shape = GRID_SHAPES[(self.next_rand() as usize) % GRID_SHAPES.len()];
        let target_color = GRID_COLORS[(self.next_rand() as usize) % GRID_COLORS.len()];
        let target_count = 3 + ((self.next_rand() as usize) % 2); // 3 or 4 targets

        let mut positions: Vec<usize> = (0..9).collect();
        for i in (1..positions.len()).rev() {
            let j = (self.next_rand() as usize) % (i + 1);
            positions.swap(i, j);
        }
        let target_indices: HashSet<usize> = positions[..target_count].iter().copied().collect();

        let mut tiles = vec![(GRID_SHAPES[0], GRID_COLORS[0]); 9];
        for (idx, slot) in tiles.iter_mut().enumerate() {
            if target_indices.contains(&idx) {
                *slot = (target_shape, target_color);
            } else {
                // Mix distractors: same-shape/diff-color, diff-shape/same-color, and diff-both.
                let mode = (self.next_rand() as usize) % 3;
                let (shape, color) = match mode {
                    0 => {
                        let mut c = GRID_COLORS[(self.next_rand() as usize) % GRID_COLORS.len()];
                        if c == target_color {
                            let ci = GRID_COLORS.iter().position(|&x| x == target_color).unwrap_or(0);
                            c = GRID_COLORS[(ci + 1) % GRID_COLORS.len()];
                        }
                        (target_shape, c)
                    }
                    1 => {
                        let mut s = GRID_SHAPES[(self.next_rand() as usize) % GRID_SHAPES.len()];
                        if s == target_shape {
                            let si = GRID_SHAPES.iter().position(|&x| x == target_shape).unwrap_or(0);
                            s = GRID_SHAPES[(si + 1) % GRID_SHAPES.len()];
                        }
                        (s, target_color)
                    }
                    _ => {
                        let mut s = GRID_SHAPES[(self.next_rand() as usize) % GRID_SHAPES.len()];
                        if s == target_shape {
                            let si = GRID_SHAPES.iter().position(|&x| x == target_shape).unwrap_or(0);
                            s = GRID_SHAPES[(si + 2) % GRID_SHAPES.len()];
                        }
                        let mut c = GRID_COLORS[(self.next_rand() as usize) % GRID_COLORS.len()];
                        if c == target_color {
                            let ci = GRID_COLORS.iter().position(|&x| x == target_color).unwrap_or(0);
                            c = GRID_COLORS[(ci + 2) % GRID_COLORS.len()];
                        }
                        (s, c)
                    }
                };
                *slot = (shape, color);
            }
        }
        (target_shape, target_color, target_indices, tiles)
    }

    fn build_typing_code(&mut self) -> String {
        let mut out = String::with_capacity(TYPING_CODE_LEN);
        for _ in 0..TYPING_CODE_LEN {
            let idx = (self.next_rand() as usize) % TYPING_ALPHABET.len();
            out.push(TYPING_ALPHABET[idx] as char);
        }
        out
    }

    pub fn start_unlock(&mut self, action: UnlockAction, description: String) -> UnlockModalDto {
        let id = self.next_unlock_id;
        self.next_unlock_id += 1;
        let (target_shape, target_color, target_indices, grid_tiles) = self.build_grid();

        self.pending_unlock = Some(PendingUnlock {
            id,
            description,
            action,
            stage: UnlockStage::Grid,
            error: None,
            target_shape,
            target_color,
            target_indices,
            selected_indices: HashSet::new(),
            grid_tiles,
            typing_code: String::new(),
            typing_mistakes: 0,
            cooldown_remaining_secs: UNLOCK_WAIT_SECS,
            cooldown_paused: false,
        });
        self.unlock_modal_dto().expect("just inserted")
    }

    pub fn pick_grid_tile(&mut self, id: u64, tile_index: usize) -> Option<UnlockModalDto> {
        let (is_valid_req, is_target) = {
            let p = self.pending_unlock.as_ref()?;
            if p.id != id || p.stage != UnlockStage::Grid || tile_index >= 9 {
                return self.unlock_modal_dto();
            }
            (true, p.target_indices.contains(&tile_index))
        };
        if !is_valid_req {
            return None;
        }

        if !is_target {
            let (target_shape, target_color, target_indices, grid_tiles) = self.build_grid();
            if let Some(p) = self.pending_unlock.as_mut() {
                p.target_shape = target_shape;
                p.target_color = target_color;
                p.target_indices = target_indices;
                p.selected_indices.clear();
                p.grid_tiles = grid_tiles;
                p.error = Some("Wrong tile — a new verification grid was generated.".to_string());
            }
            return self.unlock_modal_dto();
        }

        let completed_grid = if let Some(p) = self.pending_unlock.as_mut() {
            p.selected_indices.insert(tile_index);
            p.error = None;
            p.selected_indices.len() == p.target_indices.len()
        } else {
            false
        };

        if completed_grid {
            let code = self.build_typing_code();
            if let Some(p) = self.pending_unlock.as_mut() {
                p.typing_code = code;
                p.typing_mistakes = 0;
                p.stage = UnlockStage::Typing;
                p.error = None;
            }
        }
        self.unlock_modal_dto()
    }

    pub fn submit_typing(&mut self, id: u64, typed: &str) -> Option<UnlockModalDto> {
        let matched_or_regenerate = {
            let p = self.pending_unlock.as_mut()?;
            if p.id != id || p.stage != UnlockStage::Typing {
                return self.unlock_modal_dto();
            }
            if typed == p.typing_code {
                p.stage = UnlockStage::Cooldown;
                p.cooldown_remaining_secs = UNLOCK_WAIT_SECS;
                p.cooldown_paused = false;
                p.error = None;
                false
            } else {
                p.typing_mistakes = p.typing_mistakes.saturating_add(1);
                if p.typing_mistakes >= 3 {
                    true
                } else {
                    p.error = Some(
                        "Code does not match. Type every character exactly (case-sensitive)."
                            .to_string(),
                    );
                    false
                }
            }
        };

        if matched_or_regenerate {
            let fresh = self.build_typing_code();
            if let Some(p) = self.pending_unlock.as_mut() {
                p.typing_code = fresh;
                p.typing_mistakes = 0;
                p.error =
                    Some("Too many mistakes — generated a new verification code.".to_string());
            }
        }
        self.unlock_modal_dto()
    }

    /// Advances the 30-second cooldown ONLY while the browser window is focused and the modal is open.
    /// Returns `true` when the UI modal should be refreshed.
    pub fn tick_unlock_cooldown(&mut self, browser_window_focused: bool) -> bool {
        let Some(p) = self.pending_unlock.as_mut() else {
            return false;
        };
        if p.stage != UnlockStage::Cooldown {
            return false;
        }
        if browser_window_focused {
            let was_paused = p.cooldown_paused;
            p.cooldown_paused = false;
            if p.cooldown_remaining_secs > 0 {
                p.cooldown_remaining_secs -= 1;
                return true;
            }
            was_paused
        } else {
            let was_paused = p.cooldown_paused;
            p.cooldown_paused = true;
            !was_paused
        }
    }

    pub fn cancel_unlock(&mut self) {
        self.pending_unlock = None;
    }

    pub fn confirm_unlock(&mut self, id: u64) -> Result<UnlockAction, String> {
        let Some(pending) = &self.pending_unlock else {
            return Err("No unlock verification is active.".to_string());
        };
        if pending.id != id {
            return Err("Unlock request expired or superseded.".to_string());
        }
        if pending.stage != UnlockStage::Cooldown {
            return Err("Complete the visual and typing verification steps first.".to_string());
        }
        if pending.cooldown_remaining_secs > 0 {
            return Err(format!(
                "Please wait {} more second(s) before unlocking.",
                pending.cooldown_remaining_secs
            ));
        }
        Ok(self.pending_unlock.take().unwrap().action)
    }

    pub fn unlock_modal_dto(&self) -> Option<UnlockModalDto> {
        let p = self.pending_unlock.as_ref()?;
        let grid = p
            .grid_tiles
            .iter()
            .enumerate()
            .map(|(index, &(shape, color))| GridTileDto {
                index,
                shape,
                color,
                selected: p.selected_indices.contains(&index),
            })
            .collect();
        Some(UnlockModalDto {
            id: p.id,
            description: p.description.clone(),
            stage: p.stage,
            error: p.error.clone(),
            target_shape: p.target_shape,
            target_color: p.target_color,
            target_count: p.target_indices.len(),
            selected_count: p.selected_indices.len(),
            grid,
            typing_prompt: if p.stage == UnlockStage::Typing {
                p.typing_code.clone()
            } else {
                String::new()
            },
            remaining_secs: p.cooldown_remaining_secs,
            total_secs: UNLOCK_WAIT_SECS,
            paused: p.cooldown_paused,
            ready: p.stage == UnlockStage::Cooldown && p.cooldown_remaining_secs == 0,
        })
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
        || url.starts_with("https://wallpapers.lightbrowser.local/")
        || url.starts_with("https://theme.lightbrowser.local/")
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
    fn enforces_three_step_hard_unlock_and_reloads_json_rules() {
        let path = temp_rules_path();
        let mut engine = FocusEngine::new(path.clone(), None);
        let dto = engine.start_unlock(
            UnlockAction::DisableMaster,
            "Turn off Focus Mode".into(),
        );
        let id = dto.id;
        assert_eq!(dto.stage, UnlockStage::Grid);
        assert_eq!(dto.grid.len(), 9);
        assert!(dto.target_count == 3 || dto.target_count == 4);

        // Cannot bypass straight to confirm during Grid
        assert!(engine.confirm_unlock(id).is_err());

        // Picking a wrong tile regenerates a fresh grid and keeps stage = Grid
        let wrong_idx = dto
            .grid
            .iter()
            .find(|t| t.shape != dto.target_shape || t.color != dto.target_color)
            .unwrap()
            .index;
        let after_wrong = engine.pick_grid_tile(id, wrong_idx).unwrap();
        assert_eq!(after_wrong.stage, UnlockStage::Grid);
        assert!(after_wrong.error.is_some());
        assert_eq!(after_wrong.selected_count, 0);

        // Pick all matching target tiles to advance to Step 2 (Typing)
        let target_indices: Vec<usize> = after_wrong
            .grid
            .iter()
            .filter(|t| t.shape == after_wrong.target_shape && t.color == after_wrong.target_color)
            .map(|t| t.index)
            .collect();
        let mut cur = after_wrong;
        for idx in target_indices {
            cur = engine.pick_grid_tile(id, idx).unwrap();
        }
        assert_eq!(cur.stage, UnlockStage::Typing);
        assert_eq!(cur.typing_prompt.len(), TYPING_CODE_LEN);
        assert!(engine.confirm_unlock(id).is_err());

        // Wrong typing does not advance
        let bad_type = engine.submit_typing(id, "wrong-code").unwrap();
        assert_eq!(bad_type.stage, UnlockStage::Typing);
        assert!(bad_type.error.is_some());

        // Exact typing advances to Step 3 (30s Cooldown)
        let code = bad_type.typing_prompt.clone();
        let cooldown = engine.submit_typing(id, &code).unwrap();
        assert_eq!(cooldown.stage, UnlockStage::Cooldown);
        assert_eq!(cooldown.remaining_secs, UNLOCK_WAIT_SECS);
        assert!(!cooldown.ready);
        assert!(engine.confirm_unlock(id).is_err());

        // Unfocused ticks pause and do NOT decrement
        assert!(engine.tick_unlock_cooldown(false));
        assert!(!engine.tick_unlock_cooldown(false));
        let paused_dto = engine.unlock_modal_dto().unwrap();
        assert!(paused_dto.paused);
        assert_eq!(paused_dto.remaining_secs, UNLOCK_WAIT_SECS);

        // 29 focused ticks are still not ready
        for _ in 0..29 {
            assert!(engine.tick_unlock_cooldown(true));
        }
        assert!(engine.confirm_unlock(id).is_err());

        // 30th focused tick reaches 0 and enables confirmation
        assert!(engine.tick_unlock_cooldown(true));
        assert!(engine.unlock_modal_dto().unwrap().ready);
        assert_eq!(
            engine.confirm_unlock(id).unwrap(),
            UnlockAction::DisableMaster
        );

        // Verify external JSON rules file was seeded and reloads cleanly
        assert!(path.is_file());
        let count = engine.reload_rules_from_disk().unwrap();
        assert_eq!(count, 14);

        let _ = fs::remove_file(&path);
    }
}
