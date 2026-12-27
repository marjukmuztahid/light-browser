use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tao::dpi::LogicalSize;
use tao::event_loop::{EventLoopProxy, EventLoopWindowTarget};
use tao::platform::windows::WindowExtWindows;
use tao::window::{Fullscreen, Window, WindowBuilder, WindowId};
use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2Deferral, ICoreWebView2DownloadOperation, ICoreWebView2Environment,
    ICoreWebView2NewWindowRequestedEventArgs, ICoreWebView2PermissionRequestedEventArgs,
    COREWEBVIEW2_PERMISSION_STATE_ALLOW, COREWEBVIEW2_PERMISSION_STATE_DENY,
};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::WindowsAndMessaging::{GetClientRect, GetForegroundWindow};

use crate::adblock::{build_document_start_script, extract_host, AdBlocker, FilterStatus};
use crate::db::{
    unix_now, AppSettings, BookmarkRow, Db, DownloadRow, HistoryRow, PermissionRow, ProfileRow,
    SpeedDialRow, SuggestionRow, WorkspaceRow, DEFAULT_PROFILE_ID, DEFAULT_WORKSPACE_ID,
};
use crate::focus::{
    build_blocked_page_url, current_local_time, normalize_host_input, FocusConfig, FocusEngine,
    FocusSchedule, PlatformRule, SiteTimeLimit, UnlockAction, UnlockModalDto,
};
use crate::tabs::{
    classify_url_security, evaluate_sleep_action, resolve_omnibox_input, SecurityState,
    SleepAction, TabId, TabLifecycle, TabManager, NEWTAB_URL,
};
use crate::webview::{
    apply_embedded_window_icon, attach_download_listeners, clear_browsing_data,
    clear_saved_passwords, create_controller, create_shared_environment,
    is_registered_with_windows, open_downloaded_file, open_windows_default_apps_settings,
    pick_wallpaper_image, register_default_browser_hkcu, show_file_in_folder,
    show_missing_webview2_dialog, Shortcut, UiEvent, WebViewHandle, WebViewRole,
    FOCUS_ONLY_TOKEN, WALLPAPERS_VIRTUAL_HOST,
};

const TOOLBAR_HEIGHT_DIP: f64 = 48.0;
const BOOKMARKS_BAR_HEIGHT_DIP: f64 = 32.0;
const SIDEBAR_WIDTH_DIP: f64 = 228.0;
const OVERLAY_MENU_WIDTH_DIP: f64 = 216.0;
const OVERLAY_BOOKMARK_WIDTH_DIP: f64 = 300.0;
const OVERLAY_BOOKMARK_HEIGHT_DIP: f64 = 212.0;
const OVERLAY_BM_RENAME_WIDTH_DIP: f64 = 300.0;
const OVERLAY_BM_RENAME_HEIGHT_DIP: f64 = 148.0;
const OVERLAY_OVERFLOW_WIDTH_DIP: f64 = 260.0;
const OVERLAY_PERMISSION_WIDTH_DIP: f64 = 340.0;
const OVERLAY_PERMISSION_HEIGHT_DIP: f64 = 136.0;
const OVERLAY_ADBLOCK_WIDTH_DIP: f64 = 290.0;
const OVERLAY_ADBLOCK_HEIGHT_DIP: f64 = 200.0;
const OVERLAY_FOCUS_GRACE_MS: u64 = 220;
const ZOOM_STEPS: &[f64] = &[
    0.25, 0.33, 0.50, 0.67, 0.75, 0.80, 0.90, 1.00, 1.10, 1.25, 1.50, 1.75, 2.00, 2.50, 3.00,
];
const MAX_WALLPAPER_BYTES: u64 = 30 * 1024 * 1024;
const CHROME_PROFILE_NAME: &str = "__chrome_ui";

struct CreateRequest {
    profile_name: String,
    in_private: bool,
    role: WebViewRole,
}

struct PendingPermission {
    tab_id: TabId,
    origin: String,
    kind: String,
    args: ICoreWebView2PermissionRequestedEventArgs,
    deferral: ICoreWebView2Deferral,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum BuiltInPanel {
    Bookmarks,
    History,
    Downloads,
    Focus,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OverlayMode {
    None,
    TabMenu,
    AppMenu,
    ProfileMenu,
    BookmarkPopover,
    BookmarkBarMenu,
    BookmarkBarRename,
    BookmarksOverflow,
    AdblockPopover,
    PermissionPrompt,
    AddressSuggestions,
    FocusUnlock,
}

pub enum HubAction {
    OpenPrivateWindow { source_profile_id: i64 },
    OpenProfileWindow { profile_id: i64 },
    SyncAllWindows,
    SyncNewTabs,
    EnforceFocusEverywhere,
    SetFocusUnlockWindow(Option<WindowId>),
    ExitApp,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ChromeCommand {
    Ready,
    Navigate { input: String },
    Back,
    Forward,
    Refresh,
    Stop,
    Home,
    NewTab,
    ActivateTab { tab_id: TabId },
    CloseTab { tab_id: TabId },
    ToggleSidebar,
    ToggleMute { tab_id: TabId },
    TogglePin { tab_id: TabId },
    ReorderTab { dragged_id: TabId, target_id: TabId },
    OpenTabMenu { tab_id: TabId, x: f64, y: f64 },
    OpenAppMenu { x: f64, y: f64 },
    OpenProfileMenu { x: f64, y: f64 },
    OpenBookmarkPopover { x: f64, y: f64 },
    OpenBookmarkBarItem { url: String, background: bool },
    OpenBookmarkBarMenu { bookmark_id: i64, x: f64, y: f64 },
    OpenBookmarksOverflow { start_index: usize, x: f64, y: f64 },
    OpenAdblockPopover { x: f64, y: f64 },
    OpenFocusPanel,
    OpenPermissionsSettings,
    DismissOverlay,
    ClosePanel,
    OpenUrlFromPanel { url: String, new_tab: bool },
    OmniboxQuery {
        text: String,
        left: f64,
        top: f64,
        width: f64,
    },
    OmniboxHighlight { delta: i32 },
    // Bookmarks panel
    QueryBookmarks { query: String },
    CreateBookmarkFolder {
        parent_id: Option<i64>,
        title: String,
    },
    RenameBookmark { id: i64, title: String },
    DeleteBookmark { id: i64 },
    ImportBookmarksHtml { html: String },
    // History panel
    QueryHistory { query: String },
    DeleteHistoryEntry { id: i64 },
    ClearHistory {
        start_ts: Option<i64>,
        end_ts: Option<i64>,
        clear_cookies_cache: bool,
    },
    // Downloads panel
    QueryDownloads,
    CancelDownload { id: i64 },
    OpenDownload { path: String },
    ShowDownloadInFolder { path: String },
    // Settings / Profiles / Permissions / Passwords
    UpdateSetting { key: String, value: String },
    CreateProfile { name: String },
    RenameProfile { id: i64, name: String },
    DeleteProfile { id: i64 },
    SwitchProfile { profile_id: i64 },
    OpenProfileWindow { profile_id: i64 },
    OpenPrivateWindow,
    SetSitePermission {
        origin: String,
        kind: String,
        decision: String,
    },
    DeleteSitePermission { origin: String, kind: String },
    ClearSavedPasswords,
    // Focus Mode panel
    FocusSetMaster { enabled: bool },
    FocusSetRule { rule_id: String, enabled: bool },
    FocusReloadRules,
    FocusAddCustom { pattern: String },
    FocusRemoveCustom { pattern: String },
    FocusAddSchedule {
        name: String,
        start_minute: u16,
        end_minute: u16,
        days: [bool; 7],
        rule_ids: Vec<String>,
        include_custom_blocklist: bool,
    },
    FocusToggleSchedule { schedule_id: u64, enabled: bool },
    FocusDeleteSchedule { schedule_id: u64 },
    FocusSetTimeLimit { host: String, minutes: u32 },
    FocusRemoveTimeLimit { host: String },
    // Smart Workspaces & Default Browser
    SwitchWorkspace { workspace_id: i64 },
    CreateWorkspace { name: String, profile_id: i64 },
    RenameWorkspace { id: i64, name: String },
    SetWorkspaceProfile { id: i64, profile_id: i64 },
    DeleteWorkspace { id: i64 },
    RegisterDefaultBrowser,
    OpenDefaultAppsSettings,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum OverlayCommand {
    Ready,
    Close,
    MenuAction {
        action: String,
        tab_id: Option<TabId>,
    },
    AppMenuAction {
        action: String,
    },
    AppMenuZoom {
        action: String,
    },
    ProfileMenuAction {
        action: String,
        profile_id: Option<i64>,
    },
    ProfileCreateAndSwitch {
        name: String,
    },
    BookmarkSave {
        bookmark_id: Option<i64>,
        title: String,
        parent_id: Option<i64>,
    },
    BookmarkRemove {
        bookmark_id: i64,
    },
    BookmarkBarMenuAction {
        action: String,
        bookmark_id: i64,
    },
    BookmarkBarRenameSave {
        bookmark_id: i64,
        title: String,
    },
    OpenOverflowBookmark {
        url: String,
        background: bool,
    },
    PermissionDecision {
        allow: bool,
    },
    ToggleAdblockSite {
        host: String,
    },
    RefreshAdblockLists,
    SelectSuggestion {
        url: String,
    },
    FocusUnlockPickTile {
        id: u64,
        index: usize,
    },
    FocusUnlockSubmitTyping {
        id: u64,
        typed: String,
    },
    FocusUnlockConfirm {
        id: u64,
    },
    FocusUnlockCancel,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum NewTabCommand {
    Ready,
    AddShortcut { title: String, url: String },
    EditShortcut { id: i64, title: String, url: String },
    DeleteShortcut { id: i64 },
    PickWallpaper { apply_all: bool },
    ResetWallpaper { apply_all: bool },
    SetWallpaperDim { dim: u8, apply_all: bool },
}

#[derive(Debug, Serialize)]
struct NewTabStateOut {
    #[serde(rename = "type")]
    msg_type: &'static str,
    workspace_name: String,
    shortcuts: Vec<SpeedDialRow>,
    wallpaper_url: String,
    wallpaper_dim: u8,
}

#[derive(Debug, Serialize)]
struct BookmarkBarItemDto {
    id: i64,
    title: String,
    url: String,
    favicon_url: String,
}

#[derive(Debug, Serialize)]
struct TabDto<'a> {
    id: TabId,
    title: &'a str,
    url: &'a str,
    favicon_url: &'a str,
    pinned: bool,
    is_playing_audio: bool,
    is_muted: bool,
    is_loading: bool,
    is_sleeping: bool,
}

#[derive(Debug, Serialize)]
struct WorkspaceDto {
    id: i64,
    name: String,
    profile_id: i64,
    profile_name: String,
}

#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ChromeMessageOut<'a> {
    State {
        url: &'a str,
        title: &'a str,
        can_go_back: bool,
        can_go_forward: bool,
        is_loading: bool,
        is_newtab: bool,
        is_bookmarked: bool,
        adblock_enabled: bool,
        adblock_site_disabled: bool,
        blocked_count: u32,
        focus_master_enabled: bool,
        focus_active: bool,
        security_state: SecurityState,
        is_private: bool,
        profile_name: &'a str,
        active_workspace_id: i64,
        workspaces: Vec<WorkspaceDto>,
        show_bookmarks_bar: bool,
        bookmarks_bar: Vec<BookmarkBarItemDto>,
        active_downloads_count: usize,
        sidebar_collapsed: bool,
        active_tab_id: Option<TabId>,
        has_closed_tabs: bool,
        active_panel: Option<BuiltInPanel>,
        theme: &'a str,
        tabs: Vec<TabDto<'a>>,
    },
    FocusAddressBar,
    BookmarksData {
        items: Vec<BookmarkRow>,
        status: Option<String>,
    },
    HistoryData {
        items: Vec<HistoryRow>,
        status: Option<String>,
        is_private: bool,
    },
    DownloadsData {
        items: Vec<DownloadRow>,
    },
    SettingsData {
        settings: AppSettings,
        profiles: Vec<ProfileRow>,
        workspaces: Vec<WorkspaceRow>,
        active_profile_id: i64,
        is_private: bool,
        permissions: Vec<PermissionRow>,
        default_browser_registered: bool,
        status: Option<String>,
    },
    FocusData {
        rules_path: String,
        rules: Vec<PlatformRule>,
        config: FocusConfig,
        status: Option<String>,
    },
}

#[derive(Debug, Serialize)]
struct MenuItemDto {
    action: &'static str,
    label: &'static str,
    disabled: bool,
}

#[derive(Debug, Serialize)]
struct FolderOptionDto {
    id: i64,
    title: String,
}

#[derive(Debug, Serialize)]
struct ProfileMenuItemDto {
    id: i64,
    name: String,
    active: bool,
}

#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum OverlayMessageOut {
    TabMenu {
        tab_id: TabId,
        items: Vec<MenuItemDto>,
    },
    AppMenu {
        zoom_percent: u32,
        is_private: bool,
    },
    ProfileMenu {
        is_private: bool,
        profiles: Vec<ProfileMenuItemDto>,
    },
    BookmarkPopover {
        bookmark_id: Option<i64>,
        title: String,
        url: String,
        parent_id: Option<i64>,
        folders: Vec<FolderOptionDto>,
    },
    BookmarkBarMenu {
        bookmark_id: i64,
        items: Vec<MenuItemDto>,
    },
    BookmarkBarRename {
        bookmark_id: i64,
        title: String,
    },
    BookmarksOverflow {
        items: Vec<BookmarkBarItemDto>,
    },
    PermissionPrompt {
        origin: String,
        kind: String,
    },
    AdblockPopover {
        host: String,
        global_enabled: bool,
        site_disabled: bool,
        blocked_count: u32,
        status: FilterStatus,
    },
    Suggestions {
        items: Vec<SuggestionRow>,
        highlighted: i32,
    },
    FocusUnlockModal {
        modal: UnlockModalDto,
    },
    Theme {
        theme: String,
    },
}

/// Manages the single shared `CoreWebView2Environment`, single SQLite `Db`, and all open windows.
pub struct BrowserHub {
    env: Option<ICoreWebView2Environment>,
    db: Db,
    adblocker: Arc<AdBlocker>,
    focus: FocusEngine,
    settings: AppSettings,
    ui_dir: PathBuf,
    wallpapers_dir: PathBuf,
    proxy: EventLoopProxy<()>,
    windows: HashMap<WindowId, BrowserWindow>,
    focus_unlock_window: Option<WindowId>,
    pending_actions: VecDeque<HubAction>,
    should_exit: bool,
}

impl BrowserHub {
    pub fn new(
        initial_window: Window,
        proxy: EventLoopProxy<()>,
        initial_url: Option<String>,
    ) -> Self {
        let data_root = resolve_data_root();
        let ui_dir = resolve_ui_dir(&data_root);
        let wallpapers_dir = data_root.join("wallpapers");
        let _ = std::fs::create_dir_all(&wallpapers_dir);

        let db = Db::open(&data_root.join("browser.db")).expect("Failed to open SQLite database");
        let mut settings = db.load_settings();
        let whitelist = db.list_adblock_whitelist();
        let adblocker = AdBlocker::new(
            data_root.join("adblock"),
            settings.adblock_enabled,
            whitelist,
        );
        let focus_json = db.get_setting(0, "focus_config");
        let focus = FocusEngine::new(data_root.join("focus_rules.json"), focus_json.as_deref());
        settings.focus_mode_enabled = focus.config.master_enabled;

        let saved_ws_id = db
            .get_setting(0, "active_workspace_id")
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(DEFAULT_WORKSPACE_ID);
        let workspace = db
            .get_workspace(saved_ws_id)
            .or_else(|| db.list_workspaces().into_iter().next())
            .unwrap_or(WorkspaceRow {
                id: DEFAULT_WORKSPACE_ID,
                name: "Study".to_string(),
                profile_id: DEFAULT_PROFILE_ID,
                position: 0,
            });
        let profile = db
            .get_profile(workspace.profile_id)
            .or_else(|| db.get_profile(DEFAULT_PROFILE_ID))
            .unwrap_or(ProfileRow {
                id: DEFAULT_PROFILE_ID,
                name: "Default".to_string(),
                webview_profile: "default".to_string(),
            });

        let mut windows = HashMap::new();
        let wid = initial_window.id();
        let mut bw = BrowserWindow::new(
            initial_window,
            profile,
            workspace.id,
            false,
            settings.show_bookmarks_bar,
            &db,
            Arc::clone(&adblocker),
            ui_dir.clone(),
            wallpapers_dir.clone(),
            proxy.clone(),
        );
        if let Some(url) = initial_url {
            bw.tabs.create_tab(&url, false, None, true);
        }
        windows.insert(wid, bw);

        let webview_dir = data_root.join("WebView2");
        let _ = std::fs::create_dir_all(&webview_dir);
        create_shared_environment(&webview_dir, proxy.clone());

        Self {
            env: None,
            db,
            adblocker,
            focus,
            settings,
            ui_dir,
            wallpapers_dir,
            proxy,
            windows,
            focus_unlock_window: None,
            pending_actions: VecDeque::new(),
            should_exit: false,
        }
    }

    pub fn should_exit(&self) -> bool {
        self.should_exit
    }

    pub fn open_external_url(&mut self, raw: String) {
        let target_wid = self
            .windows
            .iter()
            .find(|(_, w)| !w.is_private)
            .or_else(|| self.windows.iter().next())
            .map(|(&id, _)| id);
        let Some(wid) = target_wid else {
            return;
        };
        if let Some(win) = self.windows.get_mut(&wid) {
            win.window.set_minimized(false);
            win.window.set_focus();
            if raw != FOCUS_ONLY_TOKEN {
                win.new_tab_with_url(
                    &raw,
                    false,
                    &self.db,
                    &self.focus,
                    &self.settings,
                    self.env.as_ref(),
                );
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.windows.is_empty()
    }

    pub fn shutdown(&mut self) {
        let _ = self
            .db
            .save_setting_sync(0, "focus_config", &self.focus.serialize_config());
        let ids: Vec<WindowId> = self.windows.keys().copied().collect();
        for id in ids {
            self.close_window(id);
        }
        self.db.shutdown();
    }

    /// Runs once per second: updates foreground-window daily Focus timers, checks midnight reset,
    /// enforces newly active schedules/exhausted limits across all profiles & private windows,
    /// and updates Focus UI countdowns.
    pub fn on_second_tick(&mut self) {
        let now_clock = current_local_time();
        let fg_hwnd = unsafe { GetForegroundWindow() };

        let fg_url = self.windows.values().find_map(|w| {
            if w.hwnd == fg_hwnd && !w.window.is_minimized() && w.active_panel.is_none() {
                w.tabs
                    .active_tab()
                    .filter(|t| !t.is_internal_newtab && is_http_url(&t.url))
                    .map(|t| t.url.clone())
            } else {
                None
            }
        });

        let tick = self.focus.tick_second(fg_url.as_deref(), &now_clock);
        if tick.dirty_persist {
            let _ = self
                .db
                .save_setting_sync(0, "focus_config", &self.focus.serialize_config());
        }

        // Enforce active schedules & exhausted daily limits across EVERY window (normal + private).
        for win in self.windows.values() {
            win.enforce_focus_on_active_tab(&self.focus, &now_clock);
        }

        // Refresh Focus panel live daily timers if visible.
        for win in self.windows.values() {
            if win.active_panel == Some(BuiltInPanel::Focus) {
                win.push_focus_data(&self.focus, None);
            }
        }

        // Advance Step-3 Focus unlock 30s cooldown ONLY while the hosting window is foreground.
        if self.focus.has_pending_unlock() {
            if let Some(wid) = self.focus_unlock_window {
                let is_focused = self.windows.get(&wid).is_some_and(|w| {
                    w.overlay_mode == OverlayMode::FocusUnlock
                        && w.hwnd == fg_hwnd
                        && !w.window.is_minimized()
                });
                if self.focus.tick_unlock_cooldown(is_focused) {
                    if let (Some(win), Some(modal)) =
                        (self.windows.get(&wid), self.focus.unlock_modal_dto())
                    {
                        if let Some(overlay) = &win.overlay {
                            overlay.post_json(&OverlayMessageOut::FocusUnlockModal { modal });
                        }
                    }
                }
            }
        }

        // Native sleeping tabs: suspend hidden tabs after 10m, unload after 1h.
        let now = Instant::now();
        let sleeping_enabled = self.settings.sleeping_tabs_enabled;
        for win in self.windows.values_mut() {
            win.sweep_sleeping_tabs(sleeping_enabled, now, &self.db, &self.focus, &self.settings);
        }
    }

    pub fn close_window(&mut self, window_id: WindowId) {
        if self.focus_unlock_window == Some(window_id) {
            self.focus.cancel_unlock();
            self.focus_unlock_window = None;
        }
        if let Some(mut win) = self.windows.remove(&window_id) {
            win.cleanup_and_close(&self.db);
        }
    }

    pub fn on_resize(&mut self, window_id: WindowId) {
        if let Some(win) = self.windows.get_mut(&window_id) {
            win.on_resize();
        }
    }

    pub fn on_scale_factor_changed(&mut self, window_id: WindowId, scale_factor: f64) {
        if let Some(win) = self.windows.get_mut(&window_id) {
            win.on_scale_factor_changed(scale_factor);
        }
    }

    pub fn handle_event(&mut self, event: UiEvent) {
        if let UiEvent::EnvironmentReady(res) = event {
            match res {
                Ok(env) => {
                    self.env = Some(env.clone());
                    for win in self.windows.values_mut() {
                        win.start_with_environment(&env);
                    }
                }
                Err(err) => {
                    eprintln!("Fatal WebView2 environment error: {err}");
                    show_missing_webview2_dialog();
                    self.should_exit = true;
                }
            }
            return;
        }

        let target_wid = event_window_id(&event);
        let mut actions = Vec::new();
        if let Some(win) = self.windows.get_mut(&target_wid) {
            win.handle_event(
                event,
                &self.db,
                &mut self.focus,
                &mut self.settings,
                self.env.as_ref(),
                &mut actions,
            );
        }

        for act in actions {
            match act {
                HubAction::SyncAllWindows => {
                    self.adblocker.set_enabled(self.settings.adblock_enabled);
                    for win in self.windows.values_mut() {
                        win.refresh_profile_label(&self.db);
                        win.show_bookmarks_bar = self.settings.show_bookmarks_bar;
                        win.update_layout();
                        win.apply_theme(&self.settings.theme);
                        win.sync_chrome_ui(&self.db, &self.focus, &self.settings);
                        if win.active_panel == Some(BuiltInPanel::Settings) {
                            win.push_settings_data(&self.db, &self.settings, None);
                        } else if win.active_panel == Some(BuiltInPanel::Focus) {
                            win.push_focus_data(&self.focus, None);
                        }
                    }
                }
                HubAction::SyncNewTabs => {
                    for win in self.windows.values() {
                        win.push_all_newtabs_state(&self.db);
                    }
                }
                HubAction::SetFocusUnlockWindow(wid) => {
                    self.focus_unlock_window = wid;
                }
                HubAction::EnforceFocusEverywhere => {
                    let now_clock = current_local_time();
                    self.settings.focus_mode_enabled = self.focus.config.master_enabled;
                    let _ = self.db.save_setting_sync(
                        0,
                        "focus_mode_enabled",
                        if self.focus.config.master_enabled {
                            "true"
                        } else {
                            "false"
                        },
                    );
                    let _ = self.db.save_setting_sync(
                        0,
                        "focus_config",
                        &self.focus.serialize_config(),
                    );
                    for win in self.windows.values_mut() {
                        win.enforce_focus_on_all_loaded_tabs(&self.focus, &now_clock);
                        win.sync_chrome_ui(&self.db, &self.focus, &self.settings);
                        if win.active_panel == Some(BuiltInPanel::Focus) {
                            win.push_focus_data(&self.focus, None);
                        } else if win.active_panel == Some(BuiltInPanel::Settings) {
                            win.push_settings_data(&self.db, &self.settings, None);
                        }
                    }
                }
                other => self.pending_actions.push_back(other),
            }
        }
    }

    pub fn process_pending_actions(&mut self, target: &EventLoopWindowTarget<()>) {
        while let Some(action) = self.pending_actions.pop_front() {
            match action {
                HubAction::OpenPrivateWindow { source_profile_id } => {
                    let profile = self
                        .db
                        .get_profile(source_profile_id)
                        .or_else(|| self.db.get_profile(DEFAULT_PROFILE_ID))
                        .unwrap_or(ProfileRow {
                            id: DEFAULT_PROFILE_ID,
                            name: "Default".to_string(),
                            webview_profile: "default".to_string(),
                        });
                    self.spawn_window(target, profile, true);
                }
                HubAction::OpenProfileWindow { profile_id } => {
                    // Focus existing normal window for this profile if already open.
                    if let Some(existing) = self
                        .windows
                        .values()
                        .find(|w| !w.is_private && w.profile_id == profile_id)
                    {
                        existing.window.set_focus();
                        continue;
                    }
                    if let Some(profile) = self.db.get_profile(profile_id) {
                        self.spawn_window(target, profile, false);
                    }
                }
                HubAction::ExitApp => {
                    self.shutdown();
                    self.should_exit = true;
                }
                HubAction::SyncAllWindows
                | HubAction::SyncNewTabs
                | HubAction::EnforceFocusEverywhere
                | HubAction::SetFocusUnlockWindow(_) => {}
            }
        }
    }

    fn spawn_window(
        &mut self,
        target: &EventLoopWindowTarget<()>,
        profile: ProfileRow,
        is_private: bool,
    ) {
        let title = if is_private {
            "Private - Light Browser".to_string()
        } else {
            format!("{} - Light Browser", profile.name)
        };
        let Ok(window) = WindowBuilder::new()
            .with_title(title)
            .with_inner_size(LogicalSize::new(1280.0, 800.0))
            .with_min_inner_size(LogicalSize::new(480.0, 360.0))
            .build(target)
        else {
            return;
        };

        let ws_id = self
            .db
            .list_workspaces()
            .into_iter()
            .find(|w| w.profile_id == profile.id)
            .map(|w| w.id)
            .unwrap_or(DEFAULT_WORKSPACE_ID);

        let wid = window.id();
        let mut bw = BrowserWindow::new(
            window,
            profile,
            ws_id,
            is_private,
            self.settings.show_bookmarks_bar,
            &self.db,
            Arc::clone(&self.adblocker),
            self.ui_dir.clone(),
            self.wallpapers_dir.clone(),
            self.proxy.clone(),
        );
        if let Some(env) = &self.env {
            bw.start_with_environment(env);
        }
        self.windows.insert(wid, bw);
    }
}

fn event_window_id(event: &UiEvent) -> WindowId {
    match event {
        UiEvent::EnvironmentReady(_) => unreachable!("handled before routing"),
        UiEvent::ChromeReady { window_id, .. }
        | UiEvent::OverlayReady { window_id, .. }
        | UiEvent::TabReady { window_id, .. }
        | UiEvent::WebViewError { window_id, .. }
        | UiEvent::Shortcut { window_id, .. }
        | UiEvent::OverlayLostFocus { window_id }
        | UiEvent::ChromeMessage { window_id, .. }
        | UiEvent::OverlayMessage { window_id, .. }
        | UiEvent::TabSourceChanged { window_id, .. }
        | UiEvent::TabHistoryChanged { window_id, .. }
        | UiEvent::TabTitleChanged { window_id, .. }
        | UiEvent::TabFaviconChanged { window_id, .. }
        | UiEvent::TabAudioPlayingChanged { window_id, .. }
        | UiEvent::TabMutedChanged { window_id, .. }
        | UiEvent::TabFullScreenChanged { window_id, .. }
        | UiEvent::TabCertError { window_id, .. }
        | UiEvent::TabPermissionRequested { window_id, .. }
        | UiEvent::TabNewWindowRequested { window_id, .. }
        | UiEvent::TabWindowCloseRequested { window_id, .. }
        | UiEvent::TabDownloadStarting { window_id, .. }
        | UiEvent::DownloadProgress { window_id, .. }
        | UiEvent::DownloadStateChanged { window_id, .. }
        | UiEvent::BrowsingDataCleared { window_id, .. }
        | UiEvent::PasswordsCleared { window_id, .. }
        | UiEvent::TabNavigationStarting { window_id, .. }
        | UiEvent::TabNavigationCompleted { window_id, .. }
        | UiEvent::TabBlockedRequest { window_id, .. }
        | UiEvent::TabCosmeticProbe { window_id, .. }
        | UiEvent::TabDocScriptRegistered { window_id, .. }
        | UiEvent::TabSuspended { window_id, .. }
        | UiEvent::NewTabMessage { window_id, .. } => *window_id,
    }
}

struct BrowserWindow {
    window: Window,
    window_id: WindowId,
    hwnd: HWND,
    scale_factor: f64,
    proxy: EventLoopProxy<()>,
    ui_dir: PathBuf,
    wallpapers_dir: PathBuf,
    adblocker: Arc<AdBlocker>,
    profile_id: i64,
    profile_name: String,
    webview_profile: String,
    is_private: bool,
    workspace_id: i64,
    show_bookmarks_bar: bool,
    chrome: Option<WebViewHandle>,
    overlay: Option<WebViewHandle>,
    overlay_mode: OverlayMode,
    overlay_rect: Option<RECT>,
    overlay_opened_at: Option<Instant>,
    pending_overlay_json: Option<String>,
    overlay_ui_ready: bool,
    current_suggestions: Vec<SuggestionRow>,
    highlighted_suggestion: i32,
    active_panel: Option<BuiltInPanel>,
    history_search_query: String,
    bookmarks_search_query: String,
    sidebar_collapsed: bool,
    is_fullscreen: bool,
    tab_handles: HashMap<TabId, WebViewHandle>,
    pending_creations: VecDeque<CreateRequest>,
    creating_controller: bool,
    pending_popups: HashMap<TabId, (ICoreWebView2NewWindowRequestedEventArgs, ICoreWebView2Deferral)>,
    pending_permissions: VecDeque<PendingPermission>,
    active_permission: Option<PendingPermission>,
    private_permissions: HashMap<(String, String), String>,
    private_downloads: Vec<DownloadRow>,
    next_private_download_id: i64,
    active_downloads: HashMap<i64, (TabId, ICoreWebView2DownloadOperation)>,
    tabs: TabManager,
    chrome_ui_ready: bool,
}

impl BrowserWindow {
    #[allow(clippy::too_many_arguments)]
    fn new(
        window: Window,
        profile: ProfileRow,
        workspace_id: i64,
        is_private: bool,
        show_bookmarks_bar: bool,
        db: &Db,
        adblocker: Arc<AdBlocker>,
        ui_dir: PathBuf,
        wallpapers_dir: PathBuf,
        proxy: EventLoopProxy<()>,
    ) -> Self {
        let window_id = window.id();
        let hwnd = HWND(window.hwnd() as *mut std::ffi::c_void);
        apply_embedded_window_icon(hwnd);
        let scale_factor = window.scale_factor();

        let mut tabs = TabManager::new();
        if is_private {
            tabs.create_tab(NEWTAB_URL, true, None, true);
        } else {
            let saved = db.load_session_tabs(workspace_id);
            tabs.restore_tabs(saved);
        }

        Self {
            window,
            window_id,
            hwnd,
            scale_factor,
            proxy,
            ui_dir,
            wallpapers_dir,
            adblocker,
            profile_id: profile.id,
            profile_name: profile.name,
            webview_profile: profile.webview_profile,
            is_private,
            workspace_id,
            show_bookmarks_bar,
            chrome: None,
            overlay: None,
            overlay_mode: OverlayMode::None,
            overlay_rect: None,
            overlay_opened_at: None,
            pending_overlay_json: None,
            overlay_ui_ready: false,
            current_suggestions: Vec::new(),
            highlighted_suggestion: -1,
            active_panel: None,
            history_search_query: String::new(),
            bookmarks_search_query: String::new(),
            sidebar_collapsed: false,
            is_fullscreen: false,
            tab_handles: HashMap::new(),
            pending_creations: VecDeque::new(),
            creating_controller: false,
            pending_popups: HashMap::new(),
            pending_permissions: VecDeque::new(),
            active_permission: None,
            private_permissions: HashMap::new(),
            private_downloads: Vec::new(),
            next_private_download_id: -1,
            active_downloads: HashMap::new(),
            tabs,
            chrome_ui_ready: false,
        }
    }

    fn start_with_environment(&mut self, env: &ICoreWebView2Environment) {
        self.enqueue_controller(CHROME_PROFILE_NAME, false, WebViewRole::Chrome, Some(env));
        self.enqueue_controller(CHROME_PROFILE_NAME, false, WebViewRole::Overlay, Some(env));
        if let Some(tab_id) = self.tabs.active_id() {
            let wv_profile = self.webview_profile.clone();
            let in_private = self.is_private;
            self.enqueue_controller(&wv_profile, in_private, WebViewRole::Tab(tab_id), Some(env));
        }
    }

    fn cleanup_and_close(&mut self, db: &Db) {
        if !self.is_private {
            self.persist_session(db);
        }
        for (_, (_args, deferral)) in self.pending_popups.drain() {
            unsafe {
                let _ = deferral.Complete();
            }
        }
        if let Some(p) = self.active_permission.take() {
            deny_and_complete(p);
        }
        for p in self.pending_permissions.drain(..) {
            deny_and_complete(p);
        }
        for (_, handle) in self.tab_handles.drain() {
            handle.close();
        }
        if let Some(overlay) = self.overlay.take() {
            overlay.close();
        }
        if let Some(chrome) = self.chrome.take() {
            chrome.close();
        }
    }

    fn refresh_profile_label(&mut self, db: &Db) {
        if let Some(p) = db.get_profile(self.profile_id) {
            self.profile_name = p.name;
            self.webview_profile = p.webview_profile;
        }
    }

    fn apply_theme(&self, theme: &str) {
        for handle in self.tab_handles.values() {
            handle.set_preferred_color_scheme(theme);
        }
        if let Some(overlay) = &self.overlay {
            overlay.post_json(&OverlayMessageOut::Theme {
                theme: theme.to_string(),
            });
        }
    }

    fn sweep_sleeping_tabs(
        &mut self,
        sleeping_enabled: bool,
        now: Instant,
        db: &Db,
        focus: &FocusEngine,
        settings: &AppSettings,
    ) {
        if !sleeping_enabled {
            return;
        }
        let active_id = self.tabs.active_id();
        let mut to_suspend = Vec::new();
        let mut to_unload = Vec::new();

        for tab in self.tabs.tabs() {
            if !self.tab_handles.contains_key(&tab.id) {
                continue;
            }
            let is_active = Some(tab.id) == active_id;
            let is_downloading = self.active_downloads.values().any(|(tid, _)| *tid == tab.id);
            let hidden_for = tab.hidden_since.map(|t| now.saturating_duration_since(t));
            match evaluate_sleep_action(
                is_active,
                tab.lifecycle,
                tab.suspend_in_flight,
                hidden_for,
                tab.is_playing_audio,
                is_downloading,
                sleeping_enabled,
            ) {
                SleepAction::Suspend => to_suspend.push(tab.id),
                SleepAction::Unload => to_unload.push(tab.id),
                SleepAction::None => {}
            }
        }

        for tab_id in to_suspend {
            if let Some(tab) = self.tabs.get_mut(tab_id) {
                tab.suspend_in_flight = true;
            }
            if let Some(handle) = self.tab_handles.get(&tab_id) {
                handle.try_suspend(self.window_id, tab_id, self.proxy.clone());
            }
        }

        let mut unloaded_any = false;
        for tab_id in to_unload {
            if let Some(handle) = self.tab_handles.remove(&tab_id) {
                handle.close();
            }
            if let Some(tab) = self.tabs.get_mut(tab_id) {
                tab.lifecycle = TabLifecycle::Lazy;
                tab.doc_script_id = None;
                tab.suspend_in_flight = false;
                tab.is_loading = false;
                unloaded_any = true;
            }
        }
        if unloaded_any {
            self.sync_chrome_ui(db, focus, settings);
        }
    }

    fn on_resize(&mut self) {
        if self.overlay_mode != OverlayMode::PermissionPrompt
            && self.overlay_mode != OverlayMode::FocusUnlock
        {
            self.close_overlay();
        }
        self.update_layout();
    }

    fn on_scale_factor_changed(&mut self, scale_factor: f64) {
        self.scale_factor = scale_factor;
        if self.overlay_mode != OverlayMode::PermissionPrompt
            && self.overlay_mode != OverlayMode::FocusUnlock
        {
            self.close_overlay();
        }
        self.update_layout();
    }

    fn persist_session(&self, db: &Db) {
        if self.is_private {
            return;
        }
        db.replace_session_tabs(
            self.profile_id,
            self.workspace_id,
            self.tabs.to_saved_rows(),
        );
    }

    fn enforce_focus_on_active_tab(&self, focus: &FocusEngine, now: &crate::focus::LocalClockTime) {
        let Some(active_id) = self.tabs.active_id() else {
            return;
        };
        let (Some(tab), Some(handle)) = (self.tabs.get(active_id), self.tab_handles.get(&active_id))
        else {
            return;
        };
        if let Some(decision) = focus.check_url_blocked(&tab.url, now) {
            handle.navigate(&build_blocked_page_url(
                &tab.url,
                &decision.reason,
                &decision.rule_label,
            ));
        }
    }

    fn enforce_focus_on_all_loaded_tabs(
        &self,
        focus: &FocusEngine,
        now: &crate::focus::LocalClockTime,
    ) {
        for (&tab_id, handle) in &self.tab_handles {
            let Some(tab) = self.tabs.get(tab_id) else {
                continue;
            };
            if let Some(decision) = focus.check_url_blocked(&tab.url, now) {
                handle.navigate(&build_blocked_page_url(
                    &tab.url,
                    &decision.reason,
                    &decision.rule_label,
                ));
            } else if let Some(js) = focus.page_script_for_url(&tab.url, now) {
                handle.execute_script(&js);
            }
        }
    }

    fn handle_event(
        &mut self,
        event: UiEvent,
        db: &Db,
        focus: &mut FocusEngine,
        settings: &mut AppSettings,
        env: Option<&ICoreWebView2Environment>,
        actions: &mut Vec<HubAction>,
    ) {
        match event {
            UiEvent::EnvironmentReady(_) => {}
            UiEvent::ChromeReady { handle, .. } => {
                self.creating_controller = false;
                self.chrome = Some(handle);
                self.update_layout();
                self.pump_controller_queue(env);
            }
            UiEvent::OverlayReady { handle, .. } => {
                self.creating_controller = false;
                self.overlay = Some(handle);
                self.update_layout();
                self.pump_controller_queue(env);
            }
            UiEvent::TabReady { tab_id, handle, .. } => {
                self.creating_controller = false;
                let pending_popup = self.pending_popups.remove(&tab_id);

                if self.tabs.get(tab_id).is_none() {
                    if let Some((_args, deferral)) = pending_popup {
                        unsafe {
                            let _ = deferral.Complete();
                        }
                    }
                    handle.close();
                    self.pump_controller_queue(env);
                    return;
                }

                let target_url = self.tabs.get_mut(tab_id).map(|t| {
                    t.lifecycle = TabLifecycle::Ready;
                    t.suspend_in_flight = false;
                    t.url.clone()
                });

                handle.set_preferred_color_scheme(&settings.theme);

                if let Some((args, deferral)) = pending_popup {
                    unsafe {
                        let _ = args.SetNewWindow(&handle.webview);
                        let _ = deferral.Complete();
                    }
                } else {
                    handle.navigate(target_url.as_deref().unwrap_or(NEWTAB_URL));
                }

                self.tab_handles.insert(tab_id, handle);
                self.update_layout();
                self.sync_chrome_ui(db, focus, settings);
                self.pump_controller_queue(env);
            }
            UiEvent::WebViewError { role, message, .. } => {
                self.creating_controller = false;
                eprintln!("WebView2 error ({role:?}): {message}");
                if let WebViewRole::Tab(tab_id) = role {
                    if let Some((_args, deferral)) = self.pending_popups.remove(&tab_id) {
                        unsafe {
                            let _ = deferral.Complete();
                        }
                    }
                }
                self.pump_controller_queue(env);
            }
            UiEvent::Shortcut { shortcut, .. } => {
                self.handle_shortcut(shortcut, db, focus, settings, env, actions);
            }
            UiEvent::OverlayLostFocus { .. } => {
                if self.overlay_mode != OverlayMode::AddressSuggestions
                    && self.overlay_mode != OverlayMode::PermissionPrompt
                    && self.overlay_mode != OverlayMode::FocusUnlock
                {
                    let in_grace = self
                        .overlay_opened_at
                        .is_some_and(|t| t.elapsed() < Duration::from_millis(OVERLAY_FOCUS_GRACE_MS));
                    if !in_grace {
                        self.close_overlay();
                    }
                }
            }
            UiEvent::ChromeMessage { raw, .. } => {
                self.handle_chrome_message(&raw, db, focus, settings, env, actions);
            }
            UiEvent::OverlayMessage { raw, .. } => {
                self.handle_overlay_message(&raw, db, focus, settings, env, actions);
            }
            UiEvent::TabSourceChanged { tab_id, url, .. } => {
                if let Some(tab) = self.tabs.get_mut(tab_id) {
                    tab.is_internal_newtab = url.starts_with(NEWTAB_URL);
                    let same_url = tab.url == url;
                    if !same_url || tab.security_state != SecurityState::CertWarning {
                        tab.security_state = classify_url_security(&url);
                    }
                    tab.url = url.clone();
                }
                // Monitor SPA transitions (e.g., clicking YouTube Shorts / Instagram Reels inside app)
                let now_clock = current_local_time();
                if let Some(handle) = self.tab_handles.get(&tab_id) {
                    if let Some(decision) = focus.check_url_blocked(&url, &now_clock) {
                        handle.navigate(&build_blocked_page_url(
                            &url,
                            &decision.reason,
                            &decision.rule_label,
                        ));
                    } else if let Some(js) = focus.page_script_for_url(&url, &now_clock) {
                        handle.execute_script(&js);
                    }
                }
                self.persist_session(db);
                self.sync_chrome_ui(db, focus, settings);
            }
            UiEvent::TabHistoryChanged {
                tab_id,
                can_go_back,
                can_go_forward,
                ..
            } => {
                if let Some(tab) = self.tabs.get_mut(tab_id) {
                    tab.can_go_back = can_go_back;
                    tab.can_go_forward = can_go_forward;
                }
                if self.tabs.active_id() == Some(tab_id) {
                    self.sync_chrome_ui(db, focus, settings);
                }
            }
            UiEvent::TabTitleChanged { tab_id, title, .. } => {
                let mut history_update = None;
                if let Some(tab) = self.tabs.get_mut(tab_id) {
                    tab.title = if title.is_empty() && tab.is_internal_newtab {
                        "New Tab".to_string()
                    } else if title.is_empty() {
                        tab.url.clone()
                    } else {
                        title.clone()
                    };
                    if !self.is_private
                        && !tab.is_internal_newtab
                        && !title.is_empty()
                        && is_http_url(&tab.url)
                        && !tab.url.starts_with("https://newtab.lightbrowser/")
                    {
                        history_update = Some((tab.url.clone(), title));
                    }
                }
                if let Some((url, t)) = history_update {
                    db.update_latest_history_title(self.profile_id, url, t);
                }
                self.persist_session(db);
                self.sync_chrome_ui(db, focus, settings);
            }
            UiEvent::TabFaviconChanged {
                tab_id,
                favicon_url,
                ..
            } => {
                if let Some(tab) = self.tabs.get_mut(tab_id) {
                    tab.favicon_url = favicon_url;
                }
                self.persist_session(db);
                self.sync_chrome_ui(db, focus, settings);
            }
            UiEvent::TabAudioPlayingChanged {
                tab_id, is_playing, ..
            } => {
                if let Some(tab) = self.tabs.get_mut(tab_id) {
                    tab.is_playing_audio = is_playing;
                }
                self.sync_chrome_ui(db, focus, settings);
            }
            UiEvent::TabMutedChanged {
                tab_id, is_muted, ..
            } => {
                if let Some(tab) = self.tabs.get_mut(tab_id) {
                    tab.is_muted = is_muted;
                }
                self.sync_chrome_ui(db, focus, settings);
            }
            UiEvent::TabFullScreenChanged {
                tab_id,
                is_fullscreen,
                ..
            } => {
                if let Some(tab) = self.tabs.get_mut(tab_id) {
                    tab.is_fullscreen = is_fullscreen;
                }
                if self.tabs.active_id() == Some(tab_id) {
                    if is_fullscreen {
                        self.enter_fullscreen();
                    } else {
                        self.exit_fullscreen();
                    }
                }
            }
            UiEvent::TabCertError { tab_id, .. } => {
                if let Some(tab) = self.tabs.get_mut(tab_id) {
                    tab.security_state = SecurityState::CertWarning;
                }
                self.sync_chrome_ui(db, focus, settings);
            }
            UiEvent::TabPermissionRequested {
                tab_id,
                origin,
                kind,
                args,
                deferral,
                ..
            } => {
                let saved = if self.is_private {
                    self.private_permissions
                        .get(&(origin.clone(), kind.clone()))
                        .cloned()
                } else {
                    db.get_permission(self.profile_id, &origin, &kind)
                };

                if let Some(decision) = saved {
                    let state = if decision == "allow" {
                        COREWEBVIEW2_PERMISSION_STATE_ALLOW
                    } else {
                        COREWEBVIEW2_PERMISSION_STATE_DENY
                    };
                    unsafe {
                        let _ = args.SetState(state);
                        let _ = deferral.Complete();
                    }
                } else {
                    self.pending_permissions.push_back(PendingPermission {
                        tab_id,
                        origin,
                        kind,
                        args,
                        deferral,
                    });
                    self.show_next_permission_prompt();
                }
            }
            UiEvent::TabNewWindowRequested {
                opener_tab_id,
                uri,
                args,
                deferral,
                ..
            } => {
                self.close_overlay();
                self.close_panel(db, focus, settings);
                self.exit_fullscreen();
                let new_tab_id = self.tabs.create_tab(uri, false, Some(opener_tab_id), true);
                self.pending_popups.insert(new_tab_id, (args, deferral));
                let wv_profile = self.webview_profile.clone();
                let in_private = self.is_private;
                self.enqueue_controller(&wv_profile, in_private, WebViewRole::Tab(new_tab_id), env);
                self.persist_session(db);
                self.update_layout();
                self.sync_chrome_ui(db, focus, settings);
            }
            UiEvent::TabWindowCloseRequested { tab_id, .. } => {
                self.close_tab(tab_id, db, focus, settings, env);
            }
            UiEvent::TabDownloadStarting {
                tab_id,
                url,
                file_path,
                total_bytes,
                operation,
                ..
            } => {
                let file_name = Path::new(&file_path)
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "download".to_string());

                let download_id = if self.is_private {
                    let id = self.next_private_download_id;
                    self.next_private_download_id -= 1;
                    self.private_downloads.insert(
                        0,
                        DownloadRow {
                            id,
                            profile_id: self.profile_id,
                            url,
                            file_name,
                            file_path,
                            received_bytes: 0,
                            total_bytes,
                            state: "in_progress".to_string(),
                            created_at: unix_now(),
                        },
                    );
                    Ok(id)
                } else {
                    db.insert_download(self.profile_id, url, file_name, file_path, total_bytes)
                };

                if let Ok(download_id) = download_id {
                    attach_download_listeners(
                        self.window_id,
                        download_id,
                        &operation,
                        self.proxy.clone(),
                    );
                    self.active_downloads
                        .insert(download_id, (tab_id, operation));
                    self.sync_chrome_ui(db, focus, settings);
                    if self.active_panel == Some(BuiltInPanel::Downloads) {
                        self.push_downloads_data(db);
                    }
                }
            }
            UiEvent::DownloadProgress {
                download_id,
                received_bytes,
                total_bytes,
                ..
            } => {
                if self.is_private {
                    if let Some(row) = self
                        .private_downloads
                        .iter_mut()
                        .find(|d| d.id == download_id)
                    {
                        row.received_bytes = received_bytes;
                        row.total_bytes = total_bytes;
                    }
                } else {
                    db.update_download_progress(download_id, received_bytes, total_bytes, None);
                }
                if self.active_panel == Some(BuiltInPanel::Downloads) {
                    if !self.is_private {
                        db.flush();
                    }
                    self.push_downloads_data(db);
                }
            }
            UiEvent::DownloadStateChanged {
                download_id, state, ..
            } => {
                let (received, total) = self
                    .active_downloads
                    .get(&download_id)
                    .map(|(_, op)| {
                        let mut r = 0i64;
                        let mut t = -1i64;
                        let _ = unsafe { op.BytesReceived(&mut r) };
                        let _ = unsafe { op.TotalBytesToReceive(&mut t) };
                        (r, t)
                    })
                    .unwrap_or((0, -1));

                if state != "in_progress" {
                    self.active_downloads.remove(&download_id);
                }
                if self.is_private {
                    if let Some(row) = self
                        .private_downloads
                        .iter_mut()
                        .find(|d| d.id == download_id)
                    {
                        row.received_bytes = received;
                        row.total_bytes = total;
                        row.state = state;
                    }
                } else {
                    db.update_download_progress(download_id, received, total, Some(state));
                }
                self.sync_chrome_ui(db, focus, settings);
                if self.active_panel == Some(BuiltInPanel::Downloads) {
                    if !self.is_private {
                        db.flush();
                    }
                    self.push_downloads_data(db);
                }
            }
            UiEvent::BrowsingDataCleared { success, .. } => {
                if self.active_panel == Some(BuiltInPanel::History) {
                    let msg = if success {
                        "Cleared history, cookies, and cache."
                    } else {
                        "History cleared (cookies/cache could not be cleared)."
                    };
                    self.push_history_data(db, Some(msg.to_string()));
                }
            }
            UiEvent::PasswordsCleared { success, .. } => {
                if self.active_panel == Some(BuiltInPanel::Settings) {
                    let msg = if success {
                        "Saved passwords cleared for this profile."
                    } else {
                        "Could not clear saved passwords."
                    };
                    self.push_settings_data(db, settings, Some(msg.to_string()));
                }
            }
            UiEvent::TabNavigationStarting { tab_id, url, .. } => {
                let old_script_id = if let Some(tab) = self.tabs.get_mut(tab_id) {
                    tab.is_loading = true;
                    tab.lifecycle = TabLifecycle::Loading;
                    tab.blocked_count = 0;
                    tab.cosmetic_exceptions.clear();
                    tab.cosmetic_generichide = false;
                    if !url.is_empty() {
                        tab.is_internal_newtab = url.starts_with(NEWTAB_URL);
                        tab.security_state = classify_url_security(&url);
                        tab.url = url.clone();
                    }
                    tab.doc_script_id.take()
                } else {
                    None
                };

                let now_clock = current_local_time();
                if let Some(handle) = self.tab_handles.get(&tab_id) {
                    if let Some(decision) = focus.check_url_blocked(&url, &now_clock) {
                        if let Some(old_id) = old_script_id {
                            handle.remove_document_script(&old_id);
                        }
                        handle.navigate(&build_blocked_page_url(
                            &url,
                            &decision.reason,
                            &decision.rule_label,
                        ));
                    } else {
                        let mut combined_js = String::new();
                        if let Some(plan) = self.adblocker.cosmetic_plan_for_url(&url) {
                            if let Some(tab) = self.tabs.get_mut(tab_id) {
                                tab.cosmetic_exceptions = plan.exceptions.clone();
                                tab.cosmetic_generichide = plan.generichide;
                            }
                            combined_js.push_str(&build_document_start_script(&plan));
                            combined_js.push('\n');
                        }
                        if let Some(focus_js) = focus.page_script_for_url(&url, &now_clock) {
                            combined_js.push_str(&focus_js);
                        }

                        if !combined_js.is_empty() {
                            handle.replace_document_script(
                                self.window_id,
                                tab_id,
                                old_script_id.as_deref(),
                                &combined_js,
                                self.proxy.clone(),
                            );
                        } else if let Some(old_id) = old_script_id {
                            handle.remove_document_script(&old_id);
                        }
                    }
                }
                self.persist_session(db);
                self.sync_chrome_ui(db, focus, settings);
            }
            UiEvent::TabNavigationCompleted {
                tab_id, cert_error, ..
            } => {
                let mut visit = None;
                let mut completed_url = None;
                if let Some(tab) = self.tabs.get_mut(tab_id) {
                    tab.is_loading = false;
                    tab.lifecycle = TabLifecycle::Ready;
                    if cert_error {
                        tab.security_state = SecurityState::CertWarning;
                    }
                    completed_url = Some(tab.url.clone());
                    if !self.is_private
                        && !tab.is_internal_newtab
                        && is_http_url(&tab.url)
                        && !tab.url.starts_with("https://newtab.lightbrowser/")
                    {
                        visit = Some((tab.url.clone(), tab.title.clone()));
                    }
                }
                if let (Some(url), Some(handle)) = (completed_url, self.tab_handles.get(&tab_id)) {
                    if url == NEWTAB_URL {
                        self.push_newtab_state(tab_id, db);
                    } else {
                        let now_clock = current_local_time();
                        if let Some(js) = focus.page_script_for_url(&url, &now_clock) {
                            handle.execute_script(&js);
                        }
                    }
                }
                if let Some((url, title)) = visit {
                    db.record_history_visit(self.profile_id, url, title);
                }
                self.persist_session(db);
                self.sync_chrome_ui(db, focus, settings);
            }
            UiEvent::TabBlockedRequest { tab_id, .. } => {
                if let Some(tab) = self.tabs.get_mut(tab_id) {
                    tab.blocked_count = tab.blocked_count.saturating_add(1);
                }
                if self.tabs.active_id() == Some(tab_id) {
                    self.sync_chrome_ui(db, focus, settings);
                }
            }
            UiEvent::TabDocScriptRegistered {
                tab_id, script_id, ..
            } => {
                if let Some(tab) = self.tabs.get_mut(tab_id) {
                    tab.doc_script_id = Some(script_id);
                }
            }
            UiEvent::TabCosmeticProbe {
                tab_id, raw_json, ..
            } => {
                let css = self.tabs.get(tab_id).and_then(|tab| {
                    self.adblocker.parse_and_match_cosmetic_message(
                        &tab.url,
                        &raw_json,
                        &tab.cosmetic_exceptions,
                        tab.cosmetic_generichide,
                    )
                });
                if let (Some(css), Some(handle)) = (css, self.tab_handles.get(&tab_id)) {
                    handle.inject_cosmetic_css(&css);
                }
            }
            UiEvent::TabSuspended {
                tab_id, succeeded, ..
            } => {
                let is_active = self.tabs.active_id() == Some(tab_id);
                if let Some(tab) = self.tabs.get_mut(tab_id) {
                    tab.suspend_in_flight = false;
                    if succeeded {
                        if is_active {
                            if let Some(handle) = self.tab_handles.get(&tab_id) {
                                handle.resume();
                            }
                            tab.lifecycle = TabLifecycle::Ready;
                        } else {
                            tab.lifecycle = TabLifecycle::Suspended;
                        }
                    }
                }
                self.sync_chrome_ui(db, focus, settings);
            }
            UiEvent::NewTabMessage {
                tab_id, raw_json, ..
            } => {
                self.handle_newtab_message(tab_id, &raw_json, db, actions);
            }
        }
    }

    fn enqueue_controller(
        &mut self,
        profile_name: &str,
        in_private: bool,
        role: WebViewRole,
        env: Option<&ICoreWebView2Environment>,
    ) {
        if let WebViewRole::Tab(tab_id) = role {
            if self.tab_handles.contains_key(&tab_id)
                || self
                    .pending_creations
                    .iter()
                    .any(|r| matches!(r.role, WebViewRole::Tab(id) if id == tab_id))
            {
                return;
            }
        }
        self.pending_creations.push_back(CreateRequest {
            profile_name: profile_name.to_string(),
            in_private,
            role,
        });
        self.pump_controller_queue(env);
    }

    fn pump_controller_queue(&mut self, env: Option<&ICoreWebView2Environment>) {
        if self.creating_controller {
            return;
        }
        let Some(env) = env else {
            return;
        };
        while let Some(req) = self.pending_creations.pop_front() {
            if let WebViewRole::Tab(tab_id) = req.role {
                if self.tabs.get(tab_id).is_none() || self.tab_handles.contains_key(&tab_id) {
                    if let Some((_args, deferral)) = self.pending_popups.remove(&tab_id) {
                        unsafe {
                            let _ = deferral.Complete();
                        }
                    }
                    continue;
                }
            }
            self.creating_controller = true;
            create_controller(
                env,
                self.window_id,
                self.hwnd,
                &req.profile_name,
                req.in_private,
                req.role,
                self.ui_dir.clone(),
                self.wallpapers_dir.clone(),
                Arc::clone(&self.adblocker),
                self.proxy.clone(),
            );
            break;
        }
    }

    fn ensure_tab_instantiated(
        &mut self,
        tab_id: TabId,
        env: Option<&ICoreWebView2Environment>,
    ) {
        if let Some(handle) = self.tab_handles.get(&tab_id) {
            if let Some(tab) = self.tabs.get_mut(tab_id) {
                if tab.lifecycle == TabLifecycle::Suspended {
                    handle.resume();
                    tab.lifecycle = TabLifecycle::Ready;
                }
                tab.suspend_in_flight = false;
            }
        } else {
            let wv_profile = self.webview_profile.clone();
            let in_private = self.is_private;
            self.enqueue_controller(&wv_profile, in_private, WebViewRole::Tab(tab_id), env);
        }
    }

    fn new_tab_with_url(
        &mut self,
        url: &str,
        is_newtab: bool,
        db: &Db,
        focus: &FocusEngine,
        settings: &AppSettings,
        env: Option<&ICoreWebView2Environment>,
    ) {
        self.close_overlay();
        self.close_panel(db, focus, settings);
        self.exit_fullscreen();
        let tab_id = self.tabs.create_tab(url, is_newtab, None, true);
        self.ensure_tab_instantiated(tab_id, env);
        self.persist_session(db);
        self.update_layout();
        self.sync_chrome_ui(db, focus, settings);
    }

    fn activate_tab(
        &mut self,
        tab_id: TabId,
        db: &Db,
        focus: &FocusEngine,
        settings: &AppSettings,
        env: Option<&ICoreWebView2Environment>,
    ) {
        self.close_overlay();
        let had_panel = self.active_panel.take().is_some();
        if self.tabs.active_id() == Some(tab_id) {
            if had_panel {
                self.update_layout();
                self.sync_chrome_ui(db, focus, settings);
            }
            return;
        }
        self.exit_fullscreen();
        if self.tabs.activate_tab(tab_id) {
            self.ensure_tab_instantiated(tab_id, env);
            self.persist_session(db);
            self.update_layout();
            self.sync_chrome_ui(db, focus, settings);
        }
    }

    fn close_tab(
        &mut self,
        tab_id: TabId,
        db: &Db,
        focus: &FocusEngine,
        settings: &AppSettings,
        env: Option<&ICoreWebView2Environment>,
    ) {
        self.close_overlay();
        let was_fullscreen = self
            .tabs
            .get(tab_id)
            .is_some_and(|t| t.is_fullscreen && self.tabs.active_id() == Some(tab_id));

        let Some(outcome) = self.tabs.close_tab(tab_id) else {
            return;
        };

        if was_fullscreen {
            self.exit_fullscreen();
        }

        if let Some((_args, deferral)) = self.pending_popups.remove(&outcome.closed_id) {
            unsafe {
                let _ = deferral.Complete();
            }
        }
        if let Some(p) = self.active_permission.take() {
            if p.tab_id == outcome.closed_id {
                deny_and_complete(p);
                self.show_next_permission_prompt();
            } else {
                self.active_permission = Some(p);
            }
        }
        if let Some(handle) = self.tab_handles.remove(&outcome.closed_id) {
            handle.close();
        }

        self.ensure_tab_instantiated(outcome.new_active_id, env);
        self.persist_session(db);
        self.update_layout();
        self.sync_chrome_ui(db, focus, settings);
    }

    fn teardown_all_tabs(&mut self) {
        for (_, (_args, deferral)) in self.pending_popups.drain() {
            unsafe {
                let _ = deferral.Complete();
            }
        }
        if let Some(p) = self.active_permission.take() {
            deny_and_complete(p);
        }
        for p in self.pending_permissions.drain(..) {
            deny_and_complete(p);
        }
        for (_, handle) in self.tab_handles.drain() {
            handle.close();
        }
        self.pending_creations.clear();
    }

    fn refresh_open_panel(&self, db: &Db, focus: &FocusEngine, settings: &AppSettings) {
        match self.active_panel {
            Some(BuiltInPanel::Bookmarks) => self.push_bookmarks_data(db, None),
            Some(BuiltInPanel::History) => self.push_history_data(db, None),
            Some(BuiltInPanel::Downloads) => self.push_downloads_data(db),
            Some(BuiltInPanel::Focus) => self.push_focus_data(focus, None),
            Some(BuiltInPanel::Settings) => self.push_settings_data(db, settings, None),
            None => {}
        }
    }

    fn push_newtab_state(&self, tab_id: TabId, db: &Db) {
        let Some(tab) = self.tabs.get(tab_id) else {
            return;
        };
        if !tab.is_internal_newtab || !tab.url.starts_with(NEWTAB_URL) {
            return;
        }
        let Some(handle) = self.tab_handles.get(&tab_id) else {
            return;
        };

        let workspace_name = if self.is_private {
            "Private".to_string()
        } else {
            db.get_workspace(self.workspace_id)
                .map(|w| w.name)
                .unwrap_or_else(|| "Study".to_string())
        };
        let shortcuts = db.list_speed_dials(self.workspace_id);
        let appearance = db.get_workspace_appearance(self.workspace_id);
        let wallpaper_url = if is_safe_wallpaper_filename(&appearance.wallpaper_file)
            && self.wallpapers_dir.join(&appearance.wallpaper_file).is_file()
        {
            format!(
                "https://{WALLPAPERS_VIRTUAL_HOST}/{}",
                appearance.wallpaper_file
            )
        } else {
            String::new()
        };

        handle.post_json(&NewTabStateOut {
            msg_type: "newtab_state",
            workspace_name,
            shortcuts,
            wallpaper_url,
            wallpaper_dim: appearance.wallpaper_dim,
        });
    }

    fn push_all_newtabs_state(&self, db: &Db) {
        let tab_ids: Vec<TabId> = self.tab_handles.keys().copied().collect();
        for tid in tab_ids {
            self.push_newtab_state(tid, db);
        }
    }

    fn handle_newtab_message(
        &mut self,
        tab_id: TabId,
        raw_json: &str,
        db: &Db,
        actions: &mut Vec<HubAction>,
    ) {
        let Ok(cmd) = serde_json::from_str::<NewTabCommand>(raw_json) else {
            return;
        };
        match cmd {
            NewTabCommand::Ready => self.push_newtab_state(tab_id, db),
            NewTabCommand::AddShortcut { title, url } => {
                if let Some(valid_url) = sanitize_shortcut_url(&url) {
                    let clean_title = title.trim();
                    let label = if clean_title.is_empty() {
                        extract_host(&valid_url).unwrap_or_else(|| valid_url.clone())
                    } else {
                        clean_title.to_string()
                    };
                    if db.add_speed_dial(self.workspace_id, label, valid_url).is_ok() {
                        actions.push(HubAction::SyncNewTabs);
                    }
                }
            }
            NewTabCommand::EditShortcut { id, title, url } => {
                if let Some(valid_url) = sanitize_shortcut_url(&url) {
                    let clean_title = title.trim();
                    let label = if clean_title.is_empty() {
                        extract_host(&valid_url).unwrap_or_else(|| valid_url.clone())
                    } else {
                        clean_title.to_string()
                    };
                    if db.update_speed_dial(id, label, valid_url).is_ok() {
                        actions.push(HubAction::SyncNewTabs);
                    }
                }
            }
            NewTabCommand::DeleteShortcut { id } => {
                if db.delete_speed_dial(id).is_ok() {
                    actions.push(HubAction::SyncNewTabs);
                }
            }
            NewTabCommand::PickWallpaper { apply_all } => {
                let Some(src_path) = pick_wallpaper_image(self.hwnd) else {
                    return;
                };
                let Ok(meta) = std::fs::metadata(&src_path) else {
                    return;
                };
                if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_WALLPAPER_BYTES {
                    return;
                }
                let ext = src_path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.to_ascii_lowercase())
                    .unwrap_or_default();
                if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp") {
                    return;
                }
                let _ = std::fs::create_dir_all(&self.wallpapers_dir);
                let filename = format!("ws_{}_{}.{ext}", self.workspace_id, unix_now_millis());
                let dest = self.wallpapers_dir.join(&filename);
                if std::fs::copy(&src_path, &dest).is_ok() {
                    let target = if apply_all {
                        None
                    } else {
                        Some(self.workspace_id)
                    };
                    if db.set_workspace_wallpaper(target, filename).is_ok() {
                        cleanup_unused_wallpapers(&self.wallpapers_dir, db);
                        self.push_newtab_state(tab_id, db);
                        actions.push(HubAction::SyncNewTabs);
                    }
                }
            }
            NewTabCommand::ResetWallpaper { apply_all } => {
                let target = if apply_all {
                    None
                } else {
                    Some(self.workspace_id)
                };
                if db.set_workspace_wallpaper(target, String::new()).is_ok() {
                    cleanup_unused_wallpapers(&self.wallpapers_dir, db);
                    self.push_newtab_state(tab_id, db);
                    actions.push(HubAction::SyncNewTabs);
                }
            }
            NewTabCommand::SetWallpaperDim { dim, apply_all } => {
                let target = if apply_all {
                    None
                } else {
                    Some(self.workspace_id)
                };
                if db.set_workspace_wallpaper_dim(target, dim.min(70)).is_ok() {
                    self.push_newtab_state(tab_id, db);
                    actions.push(HubAction::SyncNewTabs);
                }
            }
        }
    }

    fn switch_profile_in_place(
        &mut self,
        profile_id: i64,
        db: &Db,
        focus: &mut FocusEngine,
        settings: &AppSettings,
        env: Option<&ICoreWebView2Environment>,
    ) {
        if self.is_private || self.profile_id == profile_id {
            return;
        }
        let Some(profile) = db.get_profile(profile_id) else {
            return;
        };

        self.close_overlay();
        self.exit_fullscreen();
        self.persist_session(db);
        self.teardown_all_tabs();

        self.profile_id = profile.id;
        self.profile_name = profile.name;
        self.webview_profile = profile.webview_profile;

        let saved = db.load_session_tabs(self.workspace_id);
        let active_id = self.tabs.restore_tabs(saved);
        self.ensure_tab_instantiated(active_id, env);
        self.update_layout();
        self.sync_chrome_ui(db, focus, settings);
        self.refresh_open_panel(db, focus, settings);
        self.push_all_newtabs_state(db);
    }

    fn switch_workspace(
        &mut self,
        workspace_id: i64,
        db: &Db,
        focus: &mut FocusEngine,
        settings: &AppSettings,
        env: Option<&ICoreWebView2Environment>,
    ) {
        if self.is_private || self.workspace_id == workspace_id {
            return;
        }
        let Some(ws) = db.get_workspace(workspace_id) else {
            return;
        };
        let profile = db
            .get_profile(ws.profile_id)
            .or_else(|| db.get_profile(DEFAULT_PROFILE_ID))
            .unwrap_or(ProfileRow {
                id: DEFAULT_PROFILE_ID,
                name: "Default".to_string(),
                webview_profile: "default".to_string(),
            });

        self.close_overlay();
        self.exit_fullscreen();
        self.persist_session(db);
        self.teardown_all_tabs();

        self.workspace_id = ws.id;
        self.profile_id = profile.id;
        self.profile_name = profile.name;
        self.webview_profile = profile.webview_profile;

        let _ = db.save_setting_sync(0, "active_workspace_id", &ws.id.to_string());

        let saved = db.load_session_tabs(self.workspace_id);
        let active_id = self.tabs.restore_tabs(saved);
        self.ensure_tab_instantiated(active_id, env);
        self.update_layout();
        self.sync_chrome_ui(db, focus, settings);
        self.refresh_open_panel(db, focus, settings);
        self.push_all_newtabs_state(db);
    }

    fn reopen_closed_tab(
        &mut self,
        db: &Db,
        focus: &FocusEngine,
        settings: &AppSettings,
        env: Option<&ICoreWebView2Environment>,
    ) {
        self.close_overlay();
        self.close_panel(db, focus, settings);
        self.exit_fullscreen();
        if let Some(tab_id) = self.tabs.reopen_closed_tab() {
            self.ensure_tab_instantiated(tab_id, env);
            self.persist_session(db);
            self.update_layout();
            self.sync_chrome_ui(db, focus, settings);
        }
    }

    fn toggle_mute(&mut self, tab_id: TabId) {
        let Some(tab) = self.tabs.get(tab_id) else {
            return;
        };
        let next_muted = !tab.is_muted;
        if let Some(handle) = self.tab_handles.get(&tab_id) {
            handle.set_muted(next_muted);
        }
    }

    fn toggle_pin(&mut self, tab_id: TabId, db: &Db, focus: &FocusEngine, settings: &AppSettings) {
        if self.tabs.toggle_pin(tab_id) {
            self.persist_session(db);
            self.sync_chrome_ui(db, focus, settings);
        }
    }

    fn open_panel(
        &mut self,
        panel: BuiltInPanel,
        db: &Db,
        focus: &FocusEngine,
        settings: &AppSettings,
    ) {
        self.close_overlay();
        self.exit_fullscreen();
        self.active_panel = Some(panel);
        self.update_layout();
        self.sync_chrome_ui(db, focus, settings);
        match panel {
            BuiltInPanel::Bookmarks => self.push_bookmarks_data(db, None),
            BuiltInPanel::History => self.push_history_data(db, None),
            BuiltInPanel::Downloads => self.push_downloads_data(db),
            BuiltInPanel::Focus => self.push_focus_data(focus, None),
            BuiltInPanel::Settings => self.push_settings_data(db, settings, None),
        }
        if let Some(chrome) = &self.chrome {
            chrome.focus();
        }
    }

    fn close_panel(&mut self, db: &Db, focus: &FocusEngine, settings: &AppSettings) {
        if self.active_panel.take().is_some() {
            self.update_layout();
            self.sync_chrome_ui(db, focus, settings);
        }
    }

    fn push_focus_data(&self, focus: &FocusEngine, status: Option<String>) {
        if let Some(chrome) = &self.chrome {
            chrome.post_json(&ChromeMessageOut::FocusData {
                rules_path: focus.rules_path.to_string_lossy().to_string(),
                rules: focus.rules.clone(),
                config: focus.config.clone(),
                status,
            });
        }
    }

    fn push_bookmarks_data(&self, db: &Db, status: Option<String>) {
        if let Some(chrome) = &self.chrome {
            let items = db.list_bookmarks(
                self.profile_id,
                self.workspace_id,
                Some(self.bookmarks_search_query.as_str()),
            );
            chrome.post_json(&ChromeMessageOut::BookmarksData { items, status });
        }
    }

    fn push_history_data(&self, db: &Db, status: Option<String>) {
        if let Some(chrome) = &self.chrome {
            let items = if self.is_private {
                Vec::new()
            } else {
                db.query_history(self.profile_id, &self.history_search_query, 300)
            };
            chrome.post_json(&ChromeMessageOut::HistoryData {
                items,
                status,
                is_private: self.is_private,
            });
        }
    }

    fn push_downloads_data(&self, db: &Db) {
        if let Some(chrome) = &self.chrome {
            let items = if self.is_private {
                self.private_downloads.clone()
            } else {
                db.list_downloads(self.profile_id, 200)
            };
            chrome.post_json(&ChromeMessageOut::DownloadsData { items });
        }
    }

    fn push_settings_data(&self, db: &Db, settings: &AppSettings, status: Option<String>) {
        if let Some(chrome) = &self.chrome {
            let profiles = db.list_profiles();
            let workspaces = db.list_workspaces();
            let permissions = if self.is_private {
                self.private_permissions
                    .iter()
                    .enumerate()
                    .map(|(i, ((origin, kind), decision))| PermissionRow {
                        id: -(i as i64 + 1),
                        profile_id: self.profile_id,
                        origin: origin.clone(),
                        kind: kind.clone(),
                        decision: decision.clone(),
                    })
                    .collect()
            } else {
                db.list_permissions(self.profile_id)
            };
            chrome.post_json(&ChromeMessageOut::SettingsData {
                settings: settings.clone(),
                profiles,
                workspaces,
                active_profile_id: self.profile_id,
                is_private: self.is_private,
                permissions,
                default_browser_registered: is_registered_with_windows(),
                status,
            });
        }
    }

    fn show_next_permission_prompt(&mut self) {
        if self.active_permission.is_some() || !self.overlay_ui_ready {
            return;
        }
        let Some(perm) = self.pending_permissions.pop_front() else {
            return;
        };
        let x_dip = if self.sidebar_collapsed {
            160.0
        } else {
            SIDEBAR_WIDTH_DIP + 20.0
        };
        let Some(rect) = self.clamped_overlay_rect(
            x_dip,
            TOOLBAR_HEIGHT_DIP + 4.0,
            OVERLAY_PERMISSION_WIDTH_DIP,
            OVERLAY_PERMISSION_HEIGHT_DIP,
        ) else {
            deny_and_complete(perm);
            return;
        };

        if let Some(overlay) = &self.overlay {
            overlay.post_json(&OverlayMessageOut::PermissionPrompt {
                origin: perm.origin.clone(),
                kind: perm.kind.clone(),
            });
        }
        self.active_permission = Some(perm);
        self.show_overlay_rect(OverlayMode::PermissionPrompt, rect, true);
    }

    fn enter_fullscreen(&mut self) {
        self.close_overlay();
        if !self.is_fullscreen {
            self.is_fullscreen = true;
            self.window
                .set_fullscreen(Some(Fullscreen::Borderless(None)));
            self.update_layout();
        }
    }

    fn exit_fullscreen(&mut self) {
        if self.is_fullscreen {
            self.is_fullscreen = false;
            self.window.set_fullscreen(None);
            self.update_layout();
        }
    }

    fn post_to_overlay<T: Serialize>(&mut self, msg: &T) {
        let Ok(json) = serde_json::to_string(msg) else {
            return;
        };
        if self.overlay_ui_ready {
            if let Some(overlay) = &self.overlay {
                overlay.post_raw_json(&json);
            }
        } else {
            self.pending_overlay_json = Some(json);
        }
    }

    fn show_overlay_rect(&mut self, mode: OverlayMode, rect: RECT, focus_overlay: bool) {
        let Some(overlay) = &self.overlay else {
            return;
        };
        self.overlay_mode = mode;
        self.overlay_rect = Some(rect);
        self.overlay_opened_at = Some(Instant::now());
        overlay.set_bounds(rect);
        overlay.set_visible(true);
        overlay.bring_to_top();
        if focus_overlay {
            overlay.focus();
        }
    }

    fn clamped_overlay_rect(&self, x_dip: f64, y_dip: f64, w_dip: f64, h_dip: f64) -> Option<RECT> {
        let mut client = RECT::default();
        if unsafe { GetClientRect(self.hwnd, &mut client) }.is_err() {
            return None;
        }
        let client_w = (client.right - client.left).max(0);
        let client_h = (client.bottom - client.top).max(0);
        let w = (w_dip * self.scale_factor).round() as i32;
        let h = (h_dip * self.scale_factor).round() as i32;
        let left = ((x_dip * self.scale_factor).round() as i32).clamp(0, (client_w - w).max(0));
        let top = ((y_dip * self.scale_factor).round() as i32).clamp(0, (client_h - h).max(0));
        Some(RECT {
            left,
            top,
            right: (left + w).min(client_w),
            bottom: (top + h).min(client_h),
        })
    }

    fn open_tab_menu(&mut self, tab_id: TabId, x_dip: f64, y_dip: f64) {
        let Some(tab) = self.tabs.get(tab_id) else {
            return;
        };
        let items = vec![
            MenuItemDto {
                action: "pin",
                label: if tab.pinned { "Unpin tab" } else { "Pin tab" },
                disabled: false,
            },
            MenuItemDto {
                action: "mute",
                label: if tab.is_muted {
                    "Unmute tab"
                } else {
                    "Mute tab"
                },
                disabled: false,
            },
            MenuItemDto {
                action: "close",
                label: "Close tab",
                disabled: false,
            },
            MenuItemDto {
                action: "reopen",
                label: "Reopen closed tab",
                disabled: !self.tabs.has_closed_tabs(),
            },
        ];

        let h_dip = (items.len() as f64) * 32.0 + 18.0;
        let Some(rect) = self.clamped_overlay_rect(x_dip, y_dip, OVERLAY_MENU_WIDTH_DIP, h_dip)
        else {
            return;
        };
        self.post_to_overlay(&OverlayMessageOut::TabMenu { tab_id, items });
        self.show_overlay_rect(OverlayMode::TabMenu, rect, true);
    }

    fn open_app_menu(&mut self, x_dip: f64, y_dip: f64) {
        if self.overlay_mode == OverlayMode::AppMenu {
            self.close_overlay();
            return;
        }
        let zoom_percent = self
            .active_tab_handle()
            .map(|h| (h.zoom_factor() * 100.0).round() as u32)
            .unwrap_or(100);
        let w_dip = 256.0;
        let h_dip = 368.0;
        let Some(rect) = self.clamped_overlay_rect(x_dip - w_dip, y_dip, w_dip, h_dip) else {
            return;
        };
        self.post_to_overlay(&OverlayMessageOut::AppMenu {
            zoom_percent,
            is_private: self.is_private,
        });
        self.show_overlay_rect(OverlayMode::AppMenu, rect, true);
    }

    fn open_profile_menu(&mut self, x_dip: f64, y_dip: f64, db: &Db) {
        if self.overlay_mode == OverlayMode::ProfileMenu {
            self.close_overlay();
            return;
        }
        let profiles: Vec<ProfileMenuItemDto> = db
            .list_profiles()
            .into_iter()
            .map(|p| ProfileMenuItemDto {
                active: !self.is_private && p.id == self.profile_id,
                id: p.id,
                name: p.name,
            })
            .collect();
        let w_dip = 248.0;
        let h_dip = ((profiles.len() as f64) * 32.0 + 154.0).min(420.0);
        let Some(rect) = self.clamped_overlay_rect(x_dip - w_dip, y_dip, w_dip, h_dip) else {
            return;
        };
        self.post_to_overlay(&OverlayMessageOut::ProfileMenu {
            is_private: self.is_private,
            profiles,
        });
        self.show_overlay_rect(OverlayMode::ProfileMenu, rect, true);
    }

    fn open_bookmark_popover(
        &mut self,
        x_dip: f64,
        y_dip: f64,
        db: &Db,
        focus: &FocusEngine,
        settings: &AppSettings,
    ) {
        if self.overlay_mode == OverlayMode::BookmarkPopover {
            self.close_overlay();
            return;
        }
        let Some(tab) = self.tabs.active_tab().cloned() else {
            return;
        };
        if tab.is_internal_newtab || !is_http_url(&tab.url) {
            return;
        }

        let existing = db.find_bookmark_by_url(self.profile_id, self.workspace_id, &tab.url);
        let (bookmark_id, title, parent_id) = match existing {
            Some(bm) => (Some(bm.id), bm.title, bm.parent_id),
            None => {
                let title = if tab.title.is_empty() {
                    tab.url.clone()
                } else {
                    tab.title.clone()
                };
                let added_id = db
                    .add_bookmark(
                        self.profile_id,
                        self.workspace_id,
                        None,
                        false,
                        title.clone(),
                        tab.url.clone(),
                        tab.favicon_url.clone(),
                    )
                    .ok();
                self.sync_chrome_ui(db, focus, settings);
                (added_id, title, None)
            }
        };

        let folders = db
            .list_bookmark_folders(self.profile_id, self.workspace_id)
            .into_iter()
            .map(|f| FolderOptionDto {
                id: f.id,
                title: f.title,
            })
            .collect();

        let Some(rect) = self.clamped_overlay_rect(
            x_dip - OVERLAY_BOOKMARK_WIDTH_DIP,
            y_dip,
            OVERLAY_BOOKMARK_WIDTH_DIP,
            OVERLAY_BOOKMARK_HEIGHT_DIP,
        ) else {
            return;
        };
        self.post_to_overlay(&OverlayMessageOut::BookmarkPopover {
            bookmark_id,
            title,
            url: tab.url,
            parent_id,
            folders,
        });
        self.show_overlay_rect(OverlayMode::BookmarkPopover, rect, true);
    }

    fn open_bookmark_bar_menu(&mut self, bookmark_id: i64, x_dip: f64, y_dip: f64) {
        let items = vec![
            MenuItemDto {
                action: "open_new_tab",
                label: "Open in new tab",
                disabled: false,
            },
            MenuItemDto {
                action: "rename",
                label: "Rename...",
                disabled: false,
            },
            MenuItemDto {
                action: "delete",
                label: "Delete",
                disabled: false,
            },
        ];
        let h_dip = (items.len() as f64) * 32.0 + 18.0;
        let Some(rect) = self.clamped_overlay_rect(x_dip, y_dip, OVERLAY_MENU_WIDTH_DIP, h_dip)
        else {
            return;
        };
        self.post_to_overlay(&OverlayMessageOut::BookmarkBarMenu { bookmark_id, items });
        self.show_overlay_rect(OverlayMode::BookmarkBarMenu, rect, true);
    }

    fn open_bookmark_bar_rename(&mut self, bookmark_id: i64, db: &Db) {
        let Some(bm) = db.get_bookmark(bookmark_id) else {
            return;
        };
        let x_dip = if self.sidebar_collapsed {
            120.0
        } else {
            SIDEBAR_WIDTH_DIP + 24.0
        };
        let y_dip = TOOLBAR_HEIGHT_DIP + BOOKMARKS_BAR_HEIGHT_DIP + 6.0;
        let Some(rect) = self.clamped_overlay_rect(
            x_dip,
            y_dip,
            OVERLAY_BM_RENAME_WIDTH_DIP,
            OVERLAY_BM_RENAME_HEIGHT_DIP,
        ) else {
            return;
        };
        self.post_to_overlay(&OverlayMessageOut::BookmarkBarRename {
            bookmark_id,
            title: bm.title,
        });
        self.show_overlay_rect(OverlayMode::BookmarkBarRename, rect, true);
    }

    fn open_bookmarks_overflow(&mut self, start_index: usize, x_dip: f64, y_dip: f64, db: &Db) {
        if self.overlay_mode == OverlayMode::BookmarksOverflow {
            self.close_overlay();
            return;
        }
        let all = db.list_bookmarks_bar(self.profile_id, self.workspace_id);
        let items: Vec<BookmarkBarItemDto> = all
            .into_iter()
            .skip(start_index)
            .map(|b| BookmarkBarItemDto {
                id: b.id,
                title: b.title,
                url: b.url,
                favicon_url: b.favicon_url,
            })
            .collect();
        if items.is_empty() {
            return;
        }
        let visible_rows = items.len().min(10);
        let h_dip = (visible_rows as f64) * 32.0 + 18.0;
        let Some(rect) = self.clamped_overlay_rect(
            x_dip - OVERLAY_OVERFLOW_WIDTH_DIP,
            y_dip,
            OVERLAY_OVERFLOW_WIDTH_DIP,
            h_dip,
        ) else {
            return;
        };
        self.post_to_overlay(&OverlayMessageOut::BookmarksOverflow { items });
        self.show_overlay_rect(OverlayMode::BookmarksOverflow, rect, true);
    }

    fn open_focus_unlock_modal(
        &mut self,
        focus: &mut FocusEngine,
        action: UnlockAction,
        description: String,
        actions: &mut Vec<HubAction>,
    ) {
        let mut client = RECT::default();
        if unsafe { GetClientRect(self.hwnd, &mut client) }.is_err() {
            return;
        }
        let rect = RECT {
            left: 0,
            top: 0,
            right: (client.right - client.left).max(0),
            bottom: (client.bottom - client.top).max(0),
        };
        let modal = focus.start_unlock(action, description);
        self.post_to_overlay(&OverlayMessageOut::FocusUnlockModal { modal });
        self.show_overlay_rect(OverlayMode::FocusUnlock, rect, true);
        actions.push(HubAction::SetFocusUnlockWindow(Some(self.window_id)));
    }

    fn open_adblock_popover(&mut self, x_dip: f64, y_dip: f64) {
        if self.overlay_mode == OverlayMode::AdblockPopover {
            self.close_overlay();
            return;
        }
        let (host, blocked_count) = self
            .tabs
            .active_tab()
            .map(|t| {
                let host = if t.is_internal_newtab {
                    String::new()
                } else {
                    extract_host(&t.url).unwrap_or_default()
                };
                (host, t.blocked_count)
            })
            .unwrap_or_default();

        let site_disabled = !host.is_empty() && self.adblocker.is_host_whitelisted(&host);
        let status = self.adblocker.status();

        let Some(rect) = self.clamped_overlay_rect(
            x_dip - OVERLAY_ADBLOCK_WIDTH_DIP,
            y_dip,
            OVERLAY_ADBLOCK_WIDTH_DIP,
            OVERLAY_ADBLOCK_HEIGHT_DIP,
        ) else {
            return;
        };
        self.post_to_overlay(&OverlayMessageOut::AdblockPopover {
            host,
            global_enabled: self.adblocker.is_enabled(),
            site_disabled,
            blocked_count,
            status,
        });
        self.show_overlay_rect(OverlayMode::AdblockPopover, rect, true);
    }

    fn show_address_suggestions(
        &mut self,
        text: &str,
        left_dip: f64,
        top_dip: f64,
        width_dip: f64,
        db: &Db,
    ) {
        if !self.overlay_ui_ready || self.overlay_mode == OverlayMode::PermissionPrompt {
            return;
        }
        let items = if self.is_private {
            Vec::new()
        } else {
            db.query_suggestions(self.profile_id, text, 6)
        };
        if items.is_empty() {
            if self.overlay_mode == OverlayMode::AddressSuggestions {
                self.close_overlay();
            }
            return;
        }

        self.current_suggestions = items.clone();
        self.highlighted_suggestion = -1;

        let h_dip = (items.len() as f64) * 44.0 + 16.0;
        let Some(rect) = self.clamped_overlay_rect(left_dip, top_dip, width_dip.max(240.0), h_dip)
        else {
            return;
        };
        if let Some(overlay) = &self.overlay {
            overlay.post_json(&OverlayMessageOut::Suggestions {
                items,
                highlighted: self.highlighted_suggestion,
            });
        }
        self.show_overlay_rect(OverlayMode::AddressSuggestions, rect, false);
    }

    fn close_overlay(&mut self) {
        if self.overlay_mode == OverlayMode::PermissionPrompt {
            if let Some(perm) = self.active_permission.take() {
                deny_and_complete(perm);
            }
        }
        if self.overlay_mode != OverlayMode::None {
            self.overlay_mode = OverlayMode::None;
            self.overlay_rect = None;
            self.overlay_opened_at = None;
            self.pending_overlay_json = None;
            self.current_suggestions.clear();
            self.highlighted_suggestion = -1;
            if let Some(overlay) = &self.overlay {
                overlay.set_visible(false);
            }
        }
    }

    fn handle_shortcut(
        &mut self,
        shortcut: Shortcut,
        db: &Db,
        focus: &mut FocusEngine,
        settings: &AppSettings,
        env: Option<&ICoreWebView2Environment>,
        actions: &mut Vec<HubAction>,
    ) {
        if self.overlay_mode == OverlayMode::FocusUnlock {
            return;
        }
        if self.overlay_mode != OverlayMode::PermissionPrompt {
            self.close_overlay();
        }
        match shortcut {
            Shortcut::NewTab => self.new_tab_with_url(NEWTAB_URL, true, db, focus, settings, env),
            Shortcut::CloseTab => {
                if let Some(active_id) = self.tabs.active_id() {
                    self.close_tab(active_id, db, focus, settings, env);
                }
            }
            Shortcut::ReopenClosedTab => self.reopen_closed_tab(db, focus, settings, env),
            Shortcut::NextTab => {
                self.close_panel(db, focus, settings);
                if let Some(id) = self.tabs.activate_next() {
                    self.exit_fullscreen();
                    self.ensure_tab_instantiated(id, env);
                    self.persist_session(db);
                    self.update_layout();
                    self.sync_chrome_ui(db, focus, settings);
                }
            }
            Shortcut::PrevTab => {
                self.close_panel(db, focus, settings);
                if let Some(id) = self.tabs.activate_prev() {
                    self.exit_fullscreen();
                    self.ensure_tab_instantiated(id, env);
                    self.persist_session(db);
                    self.update_layout();
                    self.sync_chrome_ui(db, focus, settings);
                }
            }
            Shortcut::SelectTabSlot(slot) => {
                self.close_panel(db, focus, settings);
                if let Some(id) = self.tabs.activate_slot(slot) {
                    self.exit_fullscreen();
                    self.ensure_tab_instantiated(id, env);
                    self.persist_session(db);
                    self.update_layout();
                    self.sync_chrome_ui(db, focus, settings);
                }
            }
            Shortcut::SelectLastTab => {
                self.close_panel(db, focus, settings);
                if let Some(id) = self.tabs.activate_slot(9) {
                    self.exit_fullscreen();
                    self.ensure_tab_instantiated(id, env);
                    self.persist_session(db);
                    self.update_layout();
                    self.sync_chrome_ui(db, focus, settings);
                }
            }
            Shortcut::FocusAddressBar => {
                self.exit_fullscreen();
                if let Some(chrome) = &self.chrome {
                    chrome.focus();
                    chrome.post_json(&ChromeMessageOut::FocusAddressBar);
                }
            }
            Shortcut::Back => {
                self.close_panel(db, focus, settings);
                if let Some(h) = self.active_tab_handle() {
                    h.go_back();
                }
            }
            Shortcut::Forward => {
                self.close_panel(db, focus, settings);
                if let Some(h) = self.active_tab_handle() {
                    h.go_forward();
                }
            }
            Shortcut::Refresh => {
                self.close_panel(db, focus, settings);
                if let Some(h) = self.active_tab_handle() {
                    h.reload();
                }
            }
            Shortcut::BookmarkPage => {
                let mut client = RECT::default();
                let right_dip = if unsafe { GetClientRect(self.hwnd, &mut client) }.is_ok() {
                    f64::from((client.right - client.left).max(0)) / self.scale_factor - 90.0
                } else {
                    900.0
                };
                self.open_bookmark_popover(right_dip, TOOLBAR_HEIGHT_DIP + 2.0, db, focus, settings);
            }
            Shortcut::OpenBookmarks => {
                self.open_panel(BuiltInPanel::Bookmarks, db, focus, settings)
            }
            Shortcut::OpenHistory => self.open_panel(BuiltInPanel::History, db, focus, settings),
            Shortcut::OpenDownloads => {
                self.open_panel(BuiltInPanel::Downloads, db, focus, settings)
            }
            Shortcut::NewPrivateWindow => actions.push(HubAction::OpenPrivateWindow {
                source_profile_id: self.profile_id,
            }),
        }
    }

    fn active_tab_handle(&self) -> Option<&WebViewHandle> {
        let id = self.tabs.active_id()?;
        self.tab_handles.get(&id)
    }

    fn handle_chrome_message(
        &mut self,
        raw_json: &str,
        db: &Db,
        focus: &mut FocusEngine,
        settings: &mut AppSettings,
        env: Option<&ICoreWebView2Environment>,
        actions: &mut Vec<HubAction>,
    ) {
        let Ok(cmd) = serde_json::from_str::<ChromeCommand>(raw_json) else {
            return;
        };

        match cmd {
            ChromeCommand::Ready => {
                self.chrome_ui_ready = true;
                self.sync_chrome_ui(db, focus, settings);
            }
            ChromeCommand::DismissOverlay => {
                if self.overlay_mode != OverlayMode::PermissionPrompt
                    && self.overlay_mode != OverlayMode::FocusUnlock
                {
                    self.close_overlay();
                }
            }
            ChromeCommand::ClosePanel => self.close_panel(db, focus, settings),
            ChromeCommand::OpenFocusPanel => {
                self.open_panel(BuiltInPanel::Focus, db, focus, settings);
            }
            ChromeCommand::OpenPermissionsSettings => {
                self.open_panel(BuiltInPanel::Settings, db, focus, settings);
            }
            ChromeCommand::OpenUrlFromPanel { url, new_tab } => {
                if !is_http_url(&url) {
                    return;
                }
                if new_tab {
                    self.new_tab_with_url(&url, false, db, focus, settings, env);
                } else {
                    self.close_panel(db, focus, settings);
                    if let Some(h) = self.active_tab_handle() {
                        h.navigate(&url);
                    }
                }
            }
            ChromeCommand::NewTab => {
                self.new_tab_with_url(NEWTAB_URL, true, db, focus, settings, env)
            }
            ChromeCommand::ActivateTab { tab_id } => {
                self.activate_tab(tab_id, db, focus, settings, env)
            }
            ChromeCommand::CloseTab { tab_id } => {
                self.close_tab(tab_id, db, focus, settings, env)
            }
            ChromeCommand::ToggleSidebar => {
                self.close_overlay();
                self.sidebar_collapsed = !self.sidebar_collapsed;
                self.update_layout();
                self.sync_chrome_ui(db, focus, settings);
            }
            ChromeCommand::ToggleMute { tab_id } => self.toggle_mute(tab_id),
            ChromeCommand::TogglePin { tab_id } => self.toggle_pin(tab_id, db, focus, settings),
            ChromeCommand::ReorderTab {
                dragged_id,
                target_id,
            } => {
                if self.tabs.reorder_tab(dragged_id, target_id) {
                    self.persist_session(db);
                    self.sync_chrome_ui(db, focus, settings);
                }
            }
            ChromeCommand::OpenTabMenu { tab_id, x, y } => self.open_tab_menu(tab_id, x, y),
            ChromeCommand::OpenAppMenu { x, y } => self.open_app_menu(x, y),
            ChromeCommand::OpenProfileMenu { x, y } => self.open_profile_menu(x, y, db),
            ChromeCommand::OpenBookmarkPopover { x, y } => {
                self.open_bookmark_popover(x, y, db, focus, settings);
            }
            ChromeCommand::OpenBookmarkBarItem { url, background } => {
                if !is_http_url(&url) {
                    return;
                }
                self.close_overlay();
                if background {
                    let tab_id = self.tabs.create_tab(&url, false, None, false);
                    self.ensure_tab_instantiated(tab_id, env);
                    self.persist_session(db);
                    self.sync_chrome_ui(db, focus, settings);
                } else {
                    self.close_panel(db, focus, settings);
                    if let Some(h) = self.active_tab_handle() {
                        h.navigate(&url);
                    }
                }
            }
            ChromeCommand::OpenBookmarkBarMenu { bookmark_id, x, y } => {
                self.open_bookmark_bar_menu(bookmark_id, x, y);
            }
            ChromeCommand::OpenBookmarksOverflow { start_index, x, y } => {
                self.open_bookmarks_overflow(start_index, x, y, db);
            }
            ChromeCommand::OpenAdblockPopover { x, y } => {
                self.open_adblock_popover(x, y);
            }
            ChromeCommand::OmniboxQuery {
                text,
                left,
                top,
                width,
            } => {
                self.show_address_suggestions(&text, left, top, width, db);
            }
            ChromeCommand::OmniboxHighlight { delta } => {
                if self.overlay_mode != OverlayMode::AddressSuggestions
                    || self.current_suggestions.is_empty()
                {
                    return;
                }
                let len = self.current_suggestions.len() as i32;
                self.highlighted_suggestion = if self.highlighted_suggestion < 0 {
                    if delta > 0 { 0 } else { len - 1 }
                } else {
                    (self.highlighted_suggestion + delta).rem_euclid(len)
                };
                if let Some(overlay) = &self.overlay {
                    overlay.post_json(&OverlayMessageOut::Suggestions {
                        items: self.current_suggestions.clone(),
                        highlighted: self.highlighted_suggestion,
                    });
                }
            }
            ChromeCommand::Navigate { input } => {
                if self.overlay_mode == OverlayMode::AddressSuggestions
                    && self.highlighted_suggestion >= 0
                {
                    if let Some(item) = self
                        .current_suggestions
                        .get(self.highlighted_suggestion as usize)
                        .cloned()
                    {
                        self.close_overlay();
                        self.close_panel(db, focus, settings);
                        if let Some(handle) = self.active_tab_handle() {
                            handle.navigate(&item.url);
                        }
                        return;
                    }
                }
                self.close_overlay();
                self.close_panel(db, focus, settings);
                let template = settings.search_template();
                if let (Some(url), Some(handle)) = (
                    resolve_omnibox_input(&input, template),
                    self.active_tab_handle(),
                ) {
                    handle.navigate(&url);
                }
            }
            ChromeCommand::Back => {
                self.close_panel(db, focus, settings);
                if let Some(h) = self.active_tab_handle() {
                    h.go_back();
                }
            }
            ChromeCommand::Forward => {
                self.close_panel(db, focus, settings);
                if let Some(h) = self.active_tab_handle() {
                    h.go_forward();
                }
            }
            ChromeCommand::Refresh => {
                self.close_panel(db, focus, settings);
                if let Some(h) = self.active_tab_handle() {
                    h.reload();
                }
            }
            ChromeCommand::Stop => {
                if let Some(h) = self.active_tab_handle() {
                    h.stop();
                }
            }
            ChromeCommand::Home => {
                self.close_panel(db, focus, settings);
                if let Some(h) = self.active_tab_handle() {
                    h.navigate(NEWTAB_URL);
                }
            }
            ChromeCommand::QueryBookmarks { query } => {
                self.bookmarks_search_query = query;
                self.push_bookmarks_data(db, None);
            }
            ChromeCommand::CreateBookmarkFolder { parent_id, title } => {
                let t = title.trim();
                if !t.is_empty() {
                    let _ = db.add_bookmark(
                        self.profile_id,
                        self.workspace_id,
                        parent_id,
                        true,
                        t.to_string(),
                        String::new(),
                        String::new(),
                    );
                    self.push_bookmarks_data(db, Some(format!("Created folder \"{t}\".")));
                }
            }
            ChromeCommand::RenameBookmark { id, title } => {
                let t = title.trim();
                if !t.is_empty() {
                    let _ = db.rename_bookmark(id, t.to_string());
                    self.sync_chrome_ui(db, focus, settings);
                    self.push_bookmarks_data(db, None);
                }
            }
            ChromeCommand::DeleteBookmark { id } => {
                let _ = db.delete_bookmark_recursive(id);
                self.sync_chrome_ui(db, focus, settings);
                self.push_bookmarks_data(db, None);
            }
            ChromeCommand::ImportBookmarksHtml { html } => {
                let status =
                    match db.import_bookmarks_html(self.profile_id, self.workspace_id, &html) {
                        Ok(count) => format!("Imported {count} bookmark(s)."),
                        Err(e) => format!("Import failed: {e}"),
                    };
                self.sync_chrome_ui(db, focus, settings);
                self.push_bookmarks_data(db, Some(status));
            }
            ChromeCommand::QueryHistory { query } => {
                self.history_search_query = query;
                self.push_history_data(db, None);
            }
            ChromeCommand::DeleteHistoryEntry { id } => {
                if !self.is_private {
                    let _ = db.delete_history_entry(id);
                }
                self.push_history_data(db, None);
            }
            ChromeCommand::ClearHistory {
                start_ts,
                end_ts,
                clear_cookies_cache,
            } => {
                if !self.is_private {
                    let _ = db.delete_history_range(self.profile_id, start_ts, end_ts);
                }
                if clear_cookies_cache {
                    if let Some(handle) = self.active_tab_handle() {
                        clear_browsing_data(
                            self.window_id,
                            &handle.webview,
                            start_ts,
                            end_ts,
                            self.proxy.clone(),
                        );
                    }
                    self.push_history_data(db, Some("Clearing cookies and cache...".to_string()));
                } else {
                    self.push_history_data(db, Some("History cleared.".to_string()));
                }
            }
            ChromeCommand::QueryDownloads => self.push_downloads_data(db),
            ChromeCommand::CancelDownload { id } => {
                if let Some((_, op)) = self.active_downloads.get(&id) {
                    unsafe {
                        let _ = op.Cancel();
                    }
                }
            }
            ChromeCommand::OpenDownload { path } => open_downloaded_file(&path),
            ChromeCommand::ShowDownloadInFolder { path } => show_file_in_folder(&path),
            ChromeCommand::UpdateSetting { key, value } => {
                if key == "focus_mode_enabled" {
                    let want = value == "true";
                    if want {
                        focus.config.master_enabled = true;
                        actions.push(HubAction::EnforceFocusEverywhere);
                    } else if focus.config.master_enabled {
                        // Cannot bypass the 3-step Hard Unlock verification through Settings.
                        self.open_focus_unlock_modal(
                            focus,
                            UnlockAction::DisableMaster,
                            "Turn off Focus Mode".to_string(),
                            actions,
                        );
                        self.push_settings_data(db, settings, None);
                    }
                    return;
                }
                let valid = matches!(
                    key.as_str(),
                    "search_engine"
                        | "custom_search_url"
                        | "theme"
                        | "adblock_enabled"
                        | "sleeping_tabs_enabled"
                        | "show_bookmarks_bar"
                );
                if valid {
                    let _ = db.save_setting_sync(0, &key, &value);
                    *settings = db.load_settings();
                    settings.focus_mode_enabled = focus.config.master_enabled;
                    actions.push(HubAction::SyncAllWindows);
                }
            }
            ChromeCommand::CreateProfile { name } => {
                let status = match db.create_profile(name) {
                    Ok(p) => format!("Created profile \"{}\".", p.name),
                    Err(e) => format!("Could not create profile: {e}"),
                };
                self.push_settings_data(db, settings, Some(status));
                actions.push(HubAction::SyncAllWindows);
            }
            ChromeCommand::RenameProfile { id, name } => {
                let status = match db.rename_profile(id, name) {
                    Ok(()) => "Profile renamed.".to_string(),
                    Err(e) => format!("Could not rename profile: {e}"),
                };
                self.refresh_profile_label(db);
                self.push_settings_data(db, settings, Some(status));
                actions.push(HubAction::SyncAllWindows);
            }
            ChromeCommand::DeleteProfile { id } => {
                let status = if id == self.profile_id {
                    "Switch away from this profile before deleting it.".to_string()
                } else {
                    match db.delete_profile(id) {
                        Ok(()) => "Profile deleted.".to_string(),
                        Err(e) => format!("Could not delete profile: {e}"),
                    }
                };
                self.push_settings_data(db, settings, Some(status));
                actions.push(HubAction::SyncAllWindows);
            }
            ChromeCommand::SwitchProfile { profile_id } => {
                self.switch_profile_in_place(profile_id, db, focus, settings, env);
            }
            ChromeCommand::OpenProfileWindow { profile_id } => {
                actions.push(HubAction::OpenProfileWindow { profile_id });
            }
            ChromeCommand::OpenPrivateWindow => {
                actions.push(HubAction::OpenPrivateWindow {
                    source_profile_id: self.profile_id,
                });
            }
            ChromeCommand::SetSitePermission {
                origin,
                kind,
                decision,
            } => {
                if decision == "allow" || decision == "deny" {
                    if self.is_private {
                        self.private_permissions.insert((origin, kind), decision);
                    } else {
                        let _ = db.set_permission(self.profile_id, origin, kind, decision);
                    }
                    self.push_settings_data(db, settings, Some("Permission updated.".to_string()));
                }
            }
            ChromeCommand::DeleteSitePermission { origin, kind } => {
                if self.is_private {
                    self.private_permissions.remove(&(origin, kind));
                } else {
                    let _ = db.delete_permission(self.profile_id, origin, kind);
                }
                self.push_settings_data(db, settings, Some("Permission reset.".to_string()));
            }
            ChromeCommand::ClearSavedPasswords => {
                if let Some(handle) = self.active_tab_handle() {
                    clear_saved_passwords(self.window_id, &handle.webview, self.proxy.clone());
                    self.push_settings_data(
                        db,
                        settings,
                        Some("Clearing saved passwords...".to_string()),
                    );
                }
            }
            ChromeCommand::FocusSetMaster { enabled } => {
                if enabled {
                    focus.config.master_enabled = true;
                    actions.push(HubAction::EnforceFocusEverywhere);
                } else if focus.config.master_enabled {
                    self.open_focus_unlock_modal(
                        focus,
                        UnlockAction::DisableMaster,
                        "Turn off Focus Mode".to_string(),
                        actions,
                    );
                    if self.active_panel == Some(BuiltInPanel::Focus) {
                        self.push_focus_data(focus, None);
                    }
                }
            }
            ChromeCommand::FocusSetRule { rule_id, enabled } => {
                let now_clock = current_local_time();
                if enabled || !focus.is_rule_currently_enforced(&rule_id, &now_clock) {
                    focus.config.toggles.insert(rule_id, enabled);
                    actions.push(HubAction::EnforceFocusEverywhere);
                } else {
                    let label = focus
                        .rules
                        .iter()
                        .find(|r| r.id == rule_id)
                        .map(|r| format!("{} · {}", r.platform, r.label))
                        .unwrap_or_else(|| rule_id.clone());
                    self.open_focus_unlock_modal(
                        focus,
                        UnlockAction::DisableRule { rule_id },
                        format!("Turn off block: {label}"),
                        actions,
                    );
                    self.push_focus_data(focus, None);
                }
            }
            ChromeCommand::FocusReloadRules => {
                let status = match focus.reload_rules_from_disk() {
                    Ok(n) => {
                        actions.push(HubAction::EnforceFocusEverywhere);
                        format!("Reloaded {n} rules from focus_rules.json.")
                    }
                    Err(e) => e,
                };
                self.push_focus_data(focus, Some(status));
            }
            ChromeCommand::FocusAddCustom { pattern } => {
                let trimmed = pattern.trim().to_string();
                if !trimmed.is_empty() && !focus.config.custom_blocklist.contains(&trimmed) {
                    focus.config.custom_blocklist.push(trimmed);
                    actions.push(HubAction::EnforceFocusEverywhere);
                }
            }
            ChromeCommand::FocusRemoveCustom { pattern } => {
                let now_clock = current_local_time();
                if focus.is_custom_blocklist_active(&now_clock) {
                    self.open_focus_unlock_modal(
                        focus,
                        UnlockAction::RemoveCustomPattern {
                            pattern: pattern.clone(),
                        },
                        format!("Remove custom block \"{pattern}\""),
                        actions,
                    );
                    self.push_focus_data(focus, None);
                } else {
                    focus.config.custom_blocklist.retain(|p| p != &pattern);
                    actions.push(HubAction::EnforceFocusEverywhere);
                }
            }
            ChromeCommand::FocusAddSchedule {
                name,
                start_minute,
                end_minute,
                days,
                rule_ids,
                include_custom_blocklist,
            } => {
                let trimmed = name.trim();
                let label = if trimmed.is_empty() {
                    "Study Time".to_string()
                } else {
                    trimmed.to_string()
                };
                let id = focus.config.next_schedule_id;
                focus.config.next_schedule_id += 1;
                focus.config.schedules.push(FocusSchedule {
                    id,
                    name: label,
                    enabled: true,
                    start_minute: start_minute.min(1439),
                    end_minute: end_minute.min(1439),
                    days,
                    rule_ids,
                    include_custom_blocklist,
                });
                actions.push(HubAction::EnforceFocusEverywhere);
            }
            ChromeCommand::FocusToggleSchedule {
                schedule_id,
                enabled,
            } => {
                let now_clock = current_local_time();
                if !enabled && focus.is_schedule_currently_active(schedule_id, &now_clock) {
                    self.open_focus_unlock_modal(
                        focus,
                        UnlockAction::DisableSchedule { schedule_id },
                        "Turn off an active Focus schedule".to_string(),
                        actions,
                    );
                    self.push_focus_data(focus, None);
                } else {
                    if let Some(s) = focus
                        .config
                        .schedules
                        .iter_mut()
                        .find(|s| s.id == schedule_id)
                    {
                        s.enabled = enabled;
                    }
                    actions.push(HubAction::EnforceFocusEverywhere);
                }
            }
            ChromeCommand::FocusDeleteSchedule { schedule_id } => {
                let now_clock = current_local_time();
                if focus.is_schedule_currently_active(schedule_id, &now_clock) {
                    self.open_focus_unlock_modal(
                        focus,
                        UnlockAction::DeleteSchedule { schedule_id },
                        "Delete an active Focus schedule".to_string(),
                        actions,
                    );
                    self.push_focus_data(focus, None);
                } else {
                    focus.config.schedules.retain(|s| s.id != schedule_id);
                    actions.push(HubAction::EnforceFocusEverywhere);
                }
            }
            ChromeCommand::FocusSetTimeLimit { host, minutes } => {
                let Some(norm_host) = normalize_host_input(&host) else {
                    self.push_focus_data(
                        focus,
                        Some("Enter a valid domain such as youtube.com".to_string()),
                    );
                    return;
                };
                let clamped = minutes.max(1);
                let existing = focus
                    .config
                    .time_limits
                    .iter()
                    .find(|l| l.host == norm_host)
                    .map(|l| l.daily_limit_minutes);

                if let Some(prev) = existing {
                    if clamped > prev {
                        // Raising a daily limit requires the 3-step Hard Unlock verification.
                        self.open_focus_unlock_modal(
                            focus,
                            UnlockAction::RaiseOrRemoveLimit {
                                host: norm_host.clone(),
                                new_minutes: Some(clamped),
                            },
                            format!("Raise {norm_host} limit from {prev}m to {clamped}m"),
                            actions,
                        );
                        self.push_focus_data(focus, None);
                        return;
                    }
                }

                let today = current_local_time().date_key;
                if let Some(lim) = focus
                    .config
                    .time_limits
                    .iter_mut()
                    .find(|l| l.host == norm_host)
                {
                    lim.daily_limit_minutes = clamped;
                } else {
                    focus.config.time_limits.push(SiteTimeLimit {
                        host: norm_host,
                        daily_limit_minutes: clamped,
                        used_seconds: 0,
                        last_reset_date: today,
                    });
                }
                actions.push(HubAction::EnforceFocusEverywhere);
            }
            ChromeCommand::FocusRemoveTimeLimit { host } => {
                self.open_focus_unlock_modal(
                    focus,
                    UnlockAction::RaiseOrRemoveLimit {
                        host: host.clone(),
                        new_minutes: None,
                    },
                    format!("Remove daily time limit for {host}"),
                    actions,
                );
                self.push_focus_data(focus, None);
            }
            ChromeCommand::SwitchWorkspace { workspace_id } => {
                self.switch_workspace(workspace_id, db, focus, settings, env);
            }
            ChromeCommand::CreateWorkspace { name, profile_id } => {
                let status = match db.create_workspace(name, profile_id) {
                    Ok(ws) => format!("Created workspace \"{}\".", ws.name),
                    Err(e) => format!("Could not create workspace: {e}"),
                };
                self.push_settings_data(db, settings, Some(status));
                actions.push(HubAction::SyncAllWindows);
            }
            ChromeCommand::RenameWorkspace { id, name } => {
                let status = match db.rename_workspace(id, name) {
                    Ok(()) => "Workspace renamed.".to_string(),
                    Err(e) => format!("Could not rename workspace: {e}"),
                };
                self.push_settings_data(db, settings, Some(status));
                actions.push(HubAction::SyncAllWindows);
            }
            ChromeCommand::SetWorkspaceProfile { id, profile_id } => {
                let status = match db.set_workspace_profile(id, profile_id) {
                    Ok(()) => {
                        if !self.is_private && self.workspace_id == id {
                            self.switch_profile_in_place(profile_id, db, focus, settings, env);
                        }
                        "Workspace profile updated.".to_string()
                    }
                    Err(e) => format!("Could not update workspace profile: {e}"),
                };
                self.push_settings_data(db, settings, Some(status));
                actions.push(HubAction::SyncAllWindows);
            }
            ChromeCommand::DeleteWorkspace { id } => {
                let status = if !self.is_private && id == self.workspace_id {
                    "Switch to another workspace before deleting this one.".to_string()
                } else {
                    match db.delete_workspace(id) {
                        Ok(()) => "Workspace deleted.".to_string(),
                        Err(e) => format!("Could not delete workspace: {e}"),
                    }
                };
                self.push_settings_data(db, settings, Some(status));
                actions.push(HubAction::SyncAllWindows);
            }
            ChromeCommand::RegisterDefaultBrowser => {
                let status = match register_default_browser_hkcu() {
                    Ok(()) => "Registered Light Browser with Windows. Click \"Open Windows Default Apps\" to set it as default.".to_string(),
                    Err(e) => format!("Registration failed: {e}"),
                };
                self.push_settings_data(db, settings, Some(status));
            }
            ChromeCommand::OpenDefaultAppsSettings => {
                if !is_registered_with_windows() {
                    let _ = register_default_browser_hkcu();
                }
                let status = match open_windows_default_apps_settings() {
                    Ok(()) => Some(
                        "Opened Windows Default Apps. Select Light Browser to set it as your default browser."
                            .to_string(),
                    ),
                    Err(e) => Some(e),
                };
                self.push_settings_data(db, settings, status);
            }
        }
    }

    fn handle_overlay_message(
        &mut self,
        raw_json: &str,
        db: &Db,
        focus: &mut FocusEngine,
        settings: &AppSettings,
        env: Option<&ICoreWebView2Environment>,
        actions: &mut Vec<HubAction>,
    ) {
        let Ok(cmd) = serde_json::from_str::<OverlayCommand>(raw_json) else {
            return;
        };

        match cmd {
            OverlayCommand::Ready => {
                self.overlay_ui_ready = true;
                if let Some(overlay) = &self.overlay {
                    overlay.post_json(&OverlayMessageOut::Theme {
                        theme: settings.theme.clone(),
                    });
                    if let Some(pending) = self.pending_overlay_json.take() {
                        overlay.post_raw_json(&pending);
                    }
                }
                self.show_next_permission_prompt();
            }
            OverlayCommand::Close => {
                if self.overlay_mode == OverlayMode::FocusUnlock {
                    focus.cancel_unlock();
                    actions.push(HubAction::SetFocusUnlockWindow(None));
                }
                self.close_overlay();
                self.show_next_permission_prompt();
            }
            OverlayCommand::MenuAction { action, tab_id } => {
                self.close_overlay();
                match action.as_str() {
                    "pin" => {
                        if let Some(id) = tab_id {
                            self.toggle_pin(id, db, focus, settings);
                        }
                    }
                    "mute" => {
                        if let Some(id) = tab_id {
                            self.toggle_mute(id);
                        }
                    }
                    "close" => {
                        if let Some(id) = tab_id {
                            self.close_tab(id, db, focus, settings, env);
                        }
                    }
                    "reopen" => self.reopen_closed_tab(db, focus, settings, env),
                    _ => {}
                }
            }
            OverlayCommand::AppMenuAction { action } => {
                self.close_overlay();
                match action.as_str() {
                    "new_tab" => {
                        self.new_tab_with_url(NEWTAB_URL, true, db, focus, settings, env)
                    }
                    "new_private_window" => actions.push(HubAction::OpenPrivateWindow {
                        source_profile_id: self.profile_id,
                    }),
                    "bookmarks" => self.open_panel(BuiltInPanel::Bookmarks, db, focus, settings),
                    "history" => self.open_panel(BuiltInPanel::History, db, focus, settings),
                    "downloads" => self.open_panel(BuiltInPanel::Downloads, db, focus, settings),
                    "print" => {
                        self.close_panel(db, focus, settings);
                        if let Some(h) = self.active_tab_handle() {
                            h.show_print_ui();
                        }
                    }
                    "focus" => self.open_panel(BuiltInPanel::Focus, db, focus, settings),
                    "settings" => self.open_panel(BuiltInPanel::Settings, db, focus, settings),
                    "exit" => actions.push(HubAction::ExitApp),
                    _ => {}
                }
            }
            OverlayCommand::AppMenuZoom { action } => {
                let mut zoom_percent = 100u32;
                if let Some(h) = self.active_tab_handle() {
                    let cur = h.zoom_factor();
                    let next = match action.as_str() {
                        "in" => ZOOM_STEPS
                            .iter()
                            .copied()
                            .find(|&s| s > cur + 0.01)
                            .unwrap_or(*ZOOM_STEPS.last().unwrap()),
                        "out" => ZOOM_STEPS
                            .iter()
                            .rev()
                            .copied()
                            .find(|&s| s < cur - 0.01)
                            .unwrap_or(ZOOM_STEPS[0]),
                        _ => 1.0,
                    };
                    h.set_zoom_factor(next);
                    zoom_percent = (next * 100.0).round() as u32;
                }
                self.post_to_overlay(&OverlayMessageOut::AppMenu {
                    zoom_percent,
                    is_private: self.is_private,
                });
            }
            OverlayCommand::ProfileMenuAction { action, profile_id } => {
                self.close_overlay();
                match action.as_str() {
                    "switch_profile" | "open_profile" => {
                        if let Some(pid) = profile_id {
                            if self.is_private {
                                actions.push(HubAction::OpenProfileWindow { profile_id: pid });
                            } else {
                                self.switch_profile_in_place(pid, db, focus, settings, env);
                            }
                        }
                    }
                    "new_private_window" => actions.push(HubAction::OpenPrivateWindow {
                        source_profile_id: self.profile_id,
                    }),
                    "manage_profiles" => {
                        self.open_panel(BuiltInPanel::Settings, db, focus, settings)
                    }
                    _ => {}
                }
            }
            OverlayCommand::ProfileCreateAndSwitch { name } => {
                self.close_overlay();
                if let Ok(profile) = db.create_profile(name) {
                    if self.is_private {
                        actions.push(HubAction::OpenProfileWindow {
                            profile_id: profile.id,
                        });
                    } else {
                        self.switch_profile_in_place(profile.id, db, focus, settings, env);
                    }
                    actions.push(HubAction::SyncAllWindows);
                }
            }
            OverlayCommand::BookmarkSave {
                bookmark_id,
                title,
                parent_id,
            } => {
                self.close_overlay();
                let t = title.trim();
                if let Some(id) = bookmark_id {
                    if !t.is_empty() {
                        let _ = db.update_bookmark(id, parent_id, t.to_string());
                    }
                }
                self.sync_chrome_ui(db, focus, settings);
                if self.active_panel == Some(BuiltInPanel::Bookmarks) {
                    self.push_bookmarks_data(db, None);
                }
            }
            OverlayCommand::BookmarkRemove { bookmark_id } => {
                self.close_overlay();
                let _ = db.delete_bookmark_recursive(bookmark_id);
                self.sync_chrome_ui(db, focus, settings);
                if self.active_panel == Some(BuiltInPanel::Bookmarks) {
                    self.push_bookmarks_data(db, None);
                }
            }
            OverlayCommand::BookmarkBarMenuAction {
                action,
                bookmark_id,
            } => {
                self.close_overlay();
                match action.as_str() {
                    "open_new_tab" => {
                        if let Some(bm) = db.get_bookmark(bookmark_id) {
                            if is_http_url(&bm.url) {
                                self.new_tab_with_url(&bm.url, false, db, focus, settings, env);
                            }
                        }
                    }
                    "rename" => {
                        self.open_bookmark_bar_rename(bookmark_id, db);
                    }
                    "delete" => {
                        let _ = db.delete_bookmark_recursive(bookmark_id);
                        self.sync_chrome_ui(db, focus, settings);
                        if self.active_panel == Some(BuiltInPanel::Bookmarks) {
                            self.push_bookmarks_data(db, None);
                        }
                    }
                    _ => {}
                }
            }
            OverlayCommand::BookmarkBarRenameSave { bookmark_id, title } => {
                self.close_overlay();
                let trimmed = title.trim();
                if !trimmed.is_empty() {
                    let _ = db.rename_bookmark(bookmark_id, trimmed.to_string());
                    self.sync_chrome_ui(db, focus, settings);
                    if self.active_panel == Some(BuiltInPanel::Bookmarks) {
                        self.push_bookmarks_data(db, None);
                    }
                }
            }
            OverlayCommand::OpenOverflowBookmark { url, background } => {
                self.close_overlay();
                if !is_http_url(&url) {
                    return;
                }
                if background {
                    let tab_id = self.tabs.create_tab(&url, false, None, false);
                    self.ensure_tab_instantiated(tab_id, env);
                    self.persist_session(db);
                    self.sync_chrome_ui(db, focus, settings);
                } else {
                    self.close_panel(db, focus, settings);
                    if let Some(h) = self.active_tab_handle() {
                        h.navigate(&url);
                    }
                }
            }
            OverlayCommand::PermissionDecision { allow } => {
                if let Some(perm) = self.active_permission.take() {
                    let (state, decision) = if allow {
                        (COREWEBVIEW2_PERMISSION_STATE_ALLOW, "allow")
                    } else {
                        (COREWEBVIEW2_PERMISSION_STATE_DENY, "deny")
                    };
                    unsafe {
                        let _ = perm.args.SetState(state);
                        let _ = perm.deferral.Complete();
                    }
                    if self.is_private {
                        self.private_permissions
                            .insert((perm.origin, perm.kind), decision.to_string());
                    } else {
                        let _ = db.set_permission(
                            self.profile_id,
                            perm.origin,
                            perm.kind,
                            decision.to_string(),
                        );
                    }
                }
                self.overlay_mode = OverlayMode::None;
                self.overlay_rect = None;
                if let Some(overlay) = &self.overlay {
                    overlay.set_visible(false);
                }
                if self.active_panel == Some(BuiltInPanel::Settings) {
                    self.push_settings_data(db, settings, None);
                }
                self.show_next_permission_prompt();
            }
            OverlayCommand::ToggleAdblockSite { host } => {
                self.close_overlay();
                if !host.is_empty() {
                    let next_disabled = !self.adblocker.is_host_whitelisted(&host);
                    self.adblocker.set_host_whitelisted(&host, next_disabled);
                    let _ = db.set_adblock_site_disabled(host, next_disabled);
                    if let Some(h) = self.active_tab_handle() {
                        h.reload();
                    }
                    actions.push(HubAction::SyncAllWindows);
                }
            }
            OverlayCommand::RefreshAdblockLists => {
                self.close_overlay();
                self.adblocker.trigger_refresh();
            }
            OverlayCommand::SelectSuggestion { url } => {
                self.close_overlay();
                self.close_panel(db, focus, settings);
                if is_http_url(&url) {
                    if let Some(h) = self.active_tab_handle() {
                        h.navigate(&url);
                    }
                }
            }
            OverlayCommand::FocusUnlockPickTile { id, index } => {
                if let Some(modal) = focus.pick_grid_tile(id, index) {
                    if let Some(overlay) = &self.overlay {
                        overlay.post_json(&OverlayMessageOut::FocusUnlockModal { modal });
                    }
                }
            }
            OverlayCommand::FocusUnlockSubmitTyping { id, typed } => {
                if let Some(modal) = focus.submit_typing(id, &typed) {
                    if let Some(overlay) = &self.overlay {
                        overlay.post_json(&OverlayMessageOut::FocusUnlockModal { modal });
                    }
                }
            }
            OverlayCommand::FocusUnlockConfirm { id } => {
                match focus.confirm_unlock(id) {
                    Ok(action) => {
                        apply_unlock_action(focus, action);
                        self.close_overlay();
                        actions.push(HubAction::SetFocusUnlockWindow(None));
                        actions.push(HubAction::EnforceFocusEverywhere);
                    }
                    Err(_) => {
                        if let Some(modal) = focus.unlock_modal_dto() {
                            if let Some(overlay) = &self.overlay {
                                overlay.post_json(&OverlayMessageOut::FocusUnlockModal { modal });
                            }
                        }
                    }
                }
            }
            OverlayCommand::FocusUnlockCancel => {
                focus.cancel_unlock();
                self.close_overlay();
                actions.push(HubAction::SetFocusUnlockWindow(None));
                self.sync_chrome_ui(db, focus, settings);
                if self.active_panel == Some(BuiltInPanel::Focus) {
                    self.push_focus_data(focus, None);
                }
            }
        }
    }

    fn update_layout(&self) {
        let mut client = RECT::default();
        if unsafe { GetClientRect(self.hwnd, &mut client) }.is_err() {
            return;
        }
        let width = (client.right - client.left).max(0);
        let height = (client.bottom - client.top).max(0);

        if self.is_fullscreen {
            if let Some(chrome) = &self.chrome {
                chrome.set_visible(false);
            }
            if let Some(overlay) = &self.overlay {
                overlay.set_visible(false);
            }
            let active_id = self.tabs.active_id();
            for (&id, handle) in &self.tab_handles {
                if Some(id) == active_id {
                    handle.set_bounds(RECT {
                        left: 0,
                        top: 0,
                        right: width,
                        bottom: height,
                    });
                    handle.set_visible(true);
                    handle.bring_to_top();
                } else {
                    handle.set_visible(false);
                }
            }
            return;
        }

        let toolbar_h = ((TOOLBAR_HEIGHT_DIP * self.scale_factor).round() as i32).clamp(0, height);
        let bar_h = if self.show_bookmarks_bar {
            ((BOOKMARKS_BAR_HEIGHT_DIP * self.scale_factor).round() as i32)
                .clamp(0, height.saturating_sub(toolbar_h))
        } else {
            0
        };
        let content_top = (toolbar_h + bar_h).clamp(0, height);
        let sidebar_w = if self.sidebar_collapsed {
            0
        } else {
            ((SIDEBAR_WIDTH_DIP * self.scale_factor).round() as i32).clamp(0, width)
        };

        if let Some(chrome) = &self.chrome {
            chrome.set_bounds(RECT {
                left: 0,
                top: 0,
                right: width,
                bottom: height,
            });
            chrome.set_visible(true);
        }

        let show_web_tab = self.active_panel.is_none();
        let active_id = self.tabs.active_id();
        for (&id, handle) in &self.tab_handles {
            if show_web_tab && Some(id) == active_id {
                handle.set_bounds(RECT {
                    left: sidebar_w,
                    top: content_top,
                    right: width,
                    bottom: height,
                });
                handle.set_visible(true);
                handle.bring_to_top();
            } else {
                handle.set_visible(false);
            }
        }

        if let Some(overlay) = &self.overlay {
            if self.overlay_mode == OverlayMode::FocusUnlock {
                overlay.set_bounds(RECT {
                    left: 0,
                    top: 0,
                    right: width,
                    bottom: height,
                });
                overlay.set_visible(true);
                overlay.bring_to_top();
            } else if self.overlay_mode != OverlayMode::None {
                if let Some(rect) = self.overlay_rect {
                    overlay.set_bounds(rect);
                }
                overlay.set_visible(true);
                overlay.bring_to_top();
            } else {
                overlay.set_visible(false);
            }
        }
    }

    fn sync_chrome_ui(&self, db: &Db, focus: &FocusEngine, settings: &AppSettings) {
        let Some(tab) = self.tabs.active_tab() else {
            return;
        };

        let suffix = if self.is_private {
            "Private - Light Browser"
        } else {
            "Light Browser"
        };
        let window_title = match self.active_panel {
            Some(BuiltInPanel::Bookmarks) => format!("Bookmarks - {suffix}"),
            Some(BuiltInPanel::History) => format!("History - {suffix}"),
            Some(BuiltInPanel::Downloads) => format!("Downloads - {suffix}"),
            Some(BuiltInPanel::Focus) => format!("Focus Mode - {suffix}"),
            Some(BuiltInPanel::Settings) => format!("Settings - {suffix}"),
            None if tab.title.is_empty() || tab.is_internal_newtab => suffix.to_string(),
            None => format!("{} - {suffix}", tab.title),
        };
        self.window.set_title(&window_title);

        if !self.chrome_ui_ready {
            return;
        }
        if let Some(chrome) = &self.chrome {
            let display_url = if tab.is_internal_newtab {
                ""
            } else {
                tab.url.as_str()
            };
            let is_bookmarked = !tab.is_internal_newtab
                && !tab.url.is_empty()
                && db
                    .find_bookmark_by_url(self.profile_id, self.workspace_id, &tab.url)
                    .is_some();
            let bookmarks_bar: Vec<BookmarkBarItemDto> = db
                .list_bookmarks_bar(self.profile_id, self.workspace_id)
                .into_iter()
                .map(|b| BookmarkBarItemDto {
                    id: b.id,
                    title: b.title,
                    url: b.url,
                    favicon_url: b.favicon_url,
                })
                .collect();
            let site_host = if tab.is_internal_newtab {
                None
            } else {
                extract_host(&tab.url)
            };
            let adblock_site_disabled = site_host
                .as_deref()
                .is_some_and(|h| self.adblocker.is_host_whitelisted(h));
            let now_clock = current_local_time();
            let focus_active = focus.is_any_blocking_active(&now_clock);

            let active_id = self.tabs.active_id();
            let tabs: Vec<TabDto<'_>> = self
                .tabs
                .tabs()
                .iter()
                .map(|t| TabDto {
                    id: t.id,
                    title: t.title.as_str(),
                    url: t.url.as_str(),
                    favicon_url: t.favicon_url.as_str(),
                    pinned: t.pinned,
                    is_playing_audio: t.is_playing_audio,
                    is_muted: t.is_muted,
                    is_loading: t.is_loading,
                    is_sleeping: t.lifecycle == TabLifecycle::Suspended
                        || (t.lifecycle == TabLifecycle::Lazy && active_id != Some(t.id)),
                })
                .collect();

            let profile_names: HashMap<i64, String> = db
                .list_profiles()
                .into_iter()
                .map(|p| (p.id, p.name))
                .collect();
            let workspaces: Vec<WorkspaceDto> = db
                .list_workspaces()
                .into_iter()
                .map(|w| WorkspaceDto {
                    id: w.id,
                    name: w.name,
                    profile_id: w.profile_id,
                    profile_name: profile_names
                        .get(&w.profile_id)
                        .cloned()
                        .unwrap_or_else(|| "Default".to_string()),
                })
                .collect();

            let profile_label = if self.is_private {
                "Private"
            } else {
                self.profile_name.as_str()
            };

            chrome.post_json(&ChromeMessageOut::State {
                url: display_url,
                title: tab.title.as_str(),
                can_go_back: tab.can_go_back,
                can_go_forward: tab.can_go_forward,
                is_loading: tab.is_loading,
                is_newtab: tab.is_internal_newtab,
                is_bookmarked,
                adblock_enabled: self.adblocker.is_enabled(),
                adblock_site_disabled,
                blocked_count: tab.blocked_count,
                focus_master_enabled: focus.config.master_enabled,
                focus_active,
                security_state: tab.security_state,
                is_private: self.is_private,
                profile_name: profile_label,
                active_workspace_id: self.workspace_id,
                workspaces,
                show_bookmarks_bar: self.show_bookmarks_bar,
                bookmarks_bar,
                active_downloads_count: self.active_downloads.len(),
                sidebar_collapsed: self.sidebar_collapsed,
                active_tab_id: active_id,
                has_closed_tabs: self.tabs.has_closed_tabs(),
                active_panel: self.active_panel,
                theme: settings.theme.as_str(),
                tabs,
            });
        }
    }
}

fn apply_unlock_action(focus: &mut FocusEngine, action: UnlockAction) {
    match action {
        UnlockAction::DisableMaster => focus.config.master_enabled = false,
        UnlockAction::DisableRule { rule_id } => {
            focus.config.toggles.insert(rule_id, false);
        }
        UnlockAction::RemoveCustomPattern { pattern } => {
            focus.config.custom_blocklist.retain(|p| p != &pattern);
        }
        UnlockAction::DisableSchedule { schedule_id } => {
            if let Some(s) = focus
                .config
                .schedules
                .iter_mut()
                .find(|s| s.id == schedule_id)
            {
                s.enabled = false;
            }
        }
        UnlockAction::DeleteSchedule { schedule_id } => {
            focus.config.schedules.retain(|s| s.id != schedule_id);
        }
        UnlockAction::RaiseOrRemoveLimit { host, new_minutes } => {
            if let Some(mins) = new_minutes {
                if let Some(lim) = focus.config.time_limits.iter_mut().find(|l| l.host == host) {
                    lim.daily_limit_minutes = mins;
                }
            } else {
                focus.config.time_limits.retain(|l| l.host != host);
            }
        }
    }
}

fn sanitize_shortcut_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    let candidate = if lower.starts_with("http://") || lower.starts_with("https://") {
        trimmed.to_string()
    } else if lower.contains(':') || trimmed.chars().any(char::is_whitespace) {
        return None;
    } else {
        format!("https://{trimmed}")
    };
    let parsed = url::Url::parse(&candidate).ok()?;
    if matches!(parsed.scheme(), "http" | "https") && parsed.host_str().is_some() {
        Some(parsed.to_string())
    } else {
        None
    }
}

fn is_safe_wallpaper_filename(name: &str) -> bool {
    !name.is_empty()
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains("..")
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.')
}

fn cleanup_unused_wallpapers(dir: &Path, db: &Db) {
    let referenced = db.list_referenced_wallpapers();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if !referenced.contains(&name) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

fn unix_now_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

fn deny_and_complete(perm: PendingPermission) {
    unsafe {
        let _ = perm.args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY);
        let _ = perm.deferral.Complete();
    }
}

fn is_http_url(url: &str) -> bool {
    url.starts_with("http://") || url.starts_with("https://")
}

const EMBEDDED_UI_FILES: &[(&str, &[u8])] = &[
    ("theme.css", include_bytes!("../ui/theme.css")),
    ("chrome.html", include_bytes!("../ui/chrome.html")),
    ("chrome.css", include_bytes!("../ui/chrome.css")),
    ("chrome.js", include_bytes!("../ui/chrome.js")),
    ("overlay.html", include_bytes!("../ui/overlay.html")),
    ("overlay.css", include_bytes!("../ui/overlay.css")),
    ("overlay.js", include_bytes!("../ui/overlay.js")),
    ("newtab/index.html", include_bytes!("../ui/newtab/index.html")),
    (
        "newtab/blocked.html",
        include_bytes!("../ui/newtab/blocked.html"),
    ),
];

fn resolve_ui_dir(data_root: &Path) -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let candidate = dir.join("ui");
            if candidate.join("chrome.html").is_file() && candidate.join("theme.css").is_file() {
                return candidate;
            }
        }
    }
    let dev_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui");
    if dev_dir.join("chrome.html").is_file() && dev_dir.join("theme.css").is_file() {
        return dev_dir;
    }

    // Standalone executable fallback: extract embedded UI bundle into %LOCALAPPDATA%\LightBrowser\app-ui\
    let extracted = data_root
        .join("app-ui")
        .join(concat!("v", env!("CARGO_PKG_VERSION")));
    for (rel, bytes) in EMBEDDED_UI_FILES {
        let dest = extracted.join(rel);
        if let Some(parent) = dest.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let needs_write = std::fs::metadata(&dest)
            .map(|m| m.len() != bytes.len() as u64)
            .unwrap_or(true);
        if needs_write {
            let _ = std::fs::write(&dest, bytes);
        }
    }
    extracted
}

fn resolve_data_root() -> PathBuf {
    if let Some(local_app_data) = std::env::var_os("LOCALAPPDATA") {
        return PathBuf::from(local_app_data).join("LightBrowser");
    }
    if let Some(user_profile) = std::env::var_os("USERPROFILE") {
        return PathBuf::from(user_profile)
            .join("AppData")
            .join("Local")
            .join("LightBrowser");
    }
    std::env::temp_dir().join("LightBrowser")
}
