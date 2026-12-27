use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tao::event_loop::EventLoopProxy;
use tao::platform::windows::WindowExtWindows;
use tao::window::{Fullscreen, Window};
use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2Deferral, ICoreWebView2DownloadOperation, ICoreWebView2Environment,
    ICoreWebView2NewWindowRequestedEventArgs,
};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::WindowsAndMessaging::GetClientRect;

use crate::db::{
    AppSettings, BookmarkRow, Db, DownloadRow, HistoryRow, SuggestionRow, DEFAULT_PROFILE_ID,
    DEFAULT_WORKSPACE_ID,
};
use crate::tabs::{resolve_omnibox_input, TabId, TabLifecycle, TabManager, NEWTAB_URL};
use crate::webview::{
    attach_download_listeners, clear_browsing_data, create_controller, create_shared_environment,
    open_downloaded_file, show_file_in_folder, Shortcut, UiEvent, WebViewHandle, WebViewRole,
};

const TOOLBAR_HEIGHT_DIP: f64 = 48.0;
const SIDEBAR_WIDTH_DIP: f64 = 228.0;
const OVERLAY_MENU_WIDTH_DIP: f64 = 200.0;
const OVERLAY_BOOKMARK_WIDTH_DIP: f64 = 300.0;
const OVERLAY_BOOKMARK_HEIGHT_DIP: f64 = 212.0;
const CHROME_PROFILE_NAME: &str = "__chrome_ui";
const DEFAULT_PROFILE_NAME: &str = "default";

struct CreateRequest {
    profile_name: String,
    in_private: bool,
    role: WebViewRole,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum BuiltInPanel {
    Bookmarks,
    History,
    Downloads,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OverlayMode {
    None,
    TabMenu,
    AppMenu,
    BookmarkPopover,
    AddressSuggestions,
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
    OpenBookmarkPopover { x: f64, y: f64 },
    DismissOverlay,
    ClosePanel,
    OpenUrlFromPanel { url: String, new_tab: bool },
    // Omnibox suggestions
    OmniboxQuery {
        text: String,
        left: f64,
        top: f64,
        width: f64,
    },
    OmniboxHighlight { delta: i32 },
    OmniboxAcceptSuggestion,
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
    // Settings panel
    UpdateSetting { key: String, value: String },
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
    BookmarkSave {
        bookmark_id: Option<i64>,
        title: String,
        parent_id: Option<i64>,
    },
    BookmarkRemove {
        bookmark_id: i64,
    },
    SelectSuggestion {
        url: String,
    },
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
    },
    DownloadsData {
        items: Vec<DownloadRow>,
    },
    SettingsData {
        settings: AppSettings,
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
#[serde(tag = "type", rename_all = "snake_case")]
enum OverlayMessageOut {
    TabMenu {
        tab_id: TabId,
        items: Vec<MenuItemDto>,
    },
    AppMenu {
        items: Vec<MenuItemDto>,
    },
    BookmarkPopover {
        bookmark_id: Option<i64>,
        title: String,
        url: String,
        parent_id: Option<i64>,
        folders: Vec<FolderOptionDto>,
    },
    Suggestions {
        items: Vec<SuggestionRow>,
        highlighted: i32,
    },
}

pub struct BrowserApp {
    window: Window,
    hwnd: HWND,
    scale_factor: f64,
    proxy: EventLoopProxy<()>,
    ui_dir: PathBuf,
    db: Db,
    settings: AppSettings,
    active_profile_id: i64,
    active_workspace_id: i64,
    env: Option<ICoreWebView2Environment>,
    chrome: Option<WebViewHandle>,
    overlay: Option<WebViewHandle>,
    overlay_mode: OverlayMode,
    overlay_rect: Option<RECT>,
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
    active_downloads: HashMap<i64, (TabId, ICoreWebView2DownloadOperation)>,
    tabs: TabManager,
    chrome_ui_ready: bool,
}

impl BrowserApp {
    pub fn new(window: Window, proxy: EventLoopProxy<()>) -> Self {
        let hwnd = HWND(window.hwnd() as *mut std::ffi::c_void);
        let scale_factor = window.scale_factor();
        let ui_dir = resolve_ui_dir();
        let data_root = resolve_data_root();
        let db = Db::open(&data_root.join("browser.db")).expect("Failed to open SQLite database");
        let settings = db.load_settings();

        let active_profile_id = DEFAULT_PROFILE_ID;
        let active_workspace_id = DEFAULT_WORKSPACE_ID;

        let mut tabs = TabManager::new();
        let saved_tabs = db.load_session_tabs(active_profile_id, active_workspace_id);
        tabs.restore_tabs(saved_tabs);

        let app = Self {
            window,
            hwnd,
            scale_factor,
            proxy,
            ui_dir,
            db,
            settings,
            active_profile_id,
            active_workspace_id,
            env: None,
            chrome: None,
            overlay: None,
            overlay_mode: OverlayMode::None,
            overlay_rect: None,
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
            active_downloads: HashMap::new(),
            tabs,
            chrome_ui_ready: false,
        };

        let webview_dir = data_root.join("WebView2");
        let _ = std::fs::create_dir_all(&webview_dir);
        create_shared_environment(&webview_dir, app.proxy.clone());

        app
    }

    pub fn shutdown(&mut self) {
        self.persist_session();
        self.db.shutdown();
    }

    pub fn handle_event(&mut self, event: UiEvent) {
        match event {
            UiEvent::EnvironmentReady(Ok(env)) => {
                self.env = Some(env);
                self.enqueue_controller(CHROME_PROFILE_NAME, false, WebViewRole::Chrome);
                self.enqueue_controller(CHROME_PROFILE_NAME, false, WebViewRole::Overlay);
                // True Lazy Tabs: only instantiate the single active tab on startup.
                if let Some(tab_id) = self.tabs.active_id() {
                    self.enqueue_controller(DEFAULT_PROFILE_NAME, false, WebViewRole::Tab(tab_id));
                }
            }
            UiEvent::EnvironmentReady(Err(err)) => {
                eprintln!("Fatal WebView2 environment error: {err}");
            }
            UiEvent::ChromeReady(handle) => {
                self.creating_controller = false;
                self.chrome = Some(handle);
                self.update_layout();
                self.pump_controller_queue();
            }
            UiEvent::OverlayReady(handle) => {
                self.creating_controller = false;
                self.overlay = Some(handle);
                self.update_layout();
                self.pump_controller_queue();
            }
            UiEvent::TabReady { tab_id, handle } => {
                self.creating_controller = false;
                let pending_popup = self.pending_popups.remove(&tab_id);

                if self.tabs.get(tab_id).is_none() {
                    if let Some((_args, deferral)) = pending_popup {
                        unsafe {
                            let _ = deferral.Complete();
                        }
                    }
                    handle.close();
                    self.pump_controller_queue();
                    return;
                }

                let target_url = self.tabs.get_mut(tab_id).map(|t| {
                    t.lifecycle = TabLifecycle::Ready;
                    t.url.clone()
                });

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
                self.sync_chrome_ui();
                self.pump_controller_queue();
            }
            UiEvent::WebViewError { role, message } => {
                self.creating_controller = false;
                eprintln!("WebView2 error ({role:?}): {message}");
                if let WebViewRole::Tab(tab_id) = role {
                    if let Some((_args, deferral)) = self.pending_popups.remove(&tab_id) {
                        unsafe {
                            let _ = deferral.Complete();
                        }
                    }
                }
                self.pump_controller_queue();
            }
            UiEvent::Shortcut(shortcut) => self.handle_shortcut(shortcut),
            UiEvent::OverlayLostFocus => {
                // Suggestions stay open while the address bar owns focus.
                if self.overlay_mode != OverlayMode::AddressSuggestions {
                    self.close_overlay();
                }
            }
            UiEvent::ChromeMessage(raw) => self.handle_chrome_message(&raw),
            UiEvent::OverlayMessage(raw) => self.handle_overlay_message(&raw),
            UiEvent::TabSourceChanged { tab_id, url } => {
                if let Some(tab) = self.tabs.get_mut(tab_id) {
                    tab.is_internal_newtab = url.starts_with("https://newtab.lightbrowser/");
                    tab.url = url;
                }
                self.persist_session();
                self.sync_chrome_ui();
            }
            UiEvent::TabHistoryChanged {
                tab_id,
                can_go_back,
                can_go_forward,
            } => {
                if let Some(tab) = self.tabs.get_mut(tab_id) {
                    tab.can_go_back = can_go_back;
                    tab.can_go_forward = can_go_forward;
                }
                if self.tabs.active_id() == Some(tab_id) {
                    self.sync_chrome_ui();
                }
            }
            UiEvent::TabTitleChanged { tab_id, title } => {
                let mut history_update = None;
                if let Some(tab) = self.tabs.get_mut(tab_id) {
                    tab.title = if title.is_empty() && tab.is_internal_newtab {
                        "New Tab".to_string()
                    } else if title.is_empty() {
                        tab.url.clone()
                    } else {
                        title.clone()
                    };
                    if !tab.is_internal_newtab && !title.is_empty() && is_http_url(&tab.url) {
                        history_update = Some((tab.url.clone(), title));
                    }
                }
                if let Some((url, t)) = history_update {
                    self.db
                        .update_latest_history_title(self.active_profile_id, url, t);
                }
                self.persist_session();
                self.sync_chrome_ui();
            }
            UiEvent::TabFaviconChanged {
                tab_id,
                favicon_url,
            } => {
                if let Some(tab) = self.tabs.get_mut(tab_id) {
                    tab.favicon_url = favicon_url;
                }
                self.persist_session();
                self.sync_chrome_ui();
            }
            UiEvent::TabAudioPlayingChanged { tab_id, is_playing } => {
                if let Some(tab) = self.tabs.get_mut(tab_id) {
                    tab.is_playing_audio = is_playing;
                }
                self.sync_chrome_ui();
            }
            UiEvent::TabMutedChanged { tab_id, is_muted } => {
                if let Some(tab) = self.tabs.get_mut(tab_id) {
                    tab.is_muted = is_muted;
                }
                self.sync_chrome_ui();
            }
            UiEvent::TabFullScreenChanged {
                tab_id,
                is_fullscreen,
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
            UiEvent::TabNewWindowRequested {
                opener_tab_id,
                uri,
                args,
                deferral,
            } => {
                self.close_overlay();
                self.close_panel();
                self.exit_fullscreen();
                let new_tab_id = self.tabs.create_tab(uri, false, Some(opener_tab_id), true);
                self.pending_popups.insert(new_tab_id, (args, deferral));
                self.enqueue_controller(DEFAULT_PROFILE_NAME, false, WebViewRole::Tab(new_tab_id));
                self.persist_session();
                self.update_layout();
                self.sync_chrome_ui();
            }
            UiEvent::TabWindowCloseRequested { tab_id } => {
                self.close_tab(tab_id);
            }
            UiEvent::TabDownloadStarting {
                tab_id,
                url,
                file_path,
                total_bytes,
                operation,
            } => {
                let file_name = Path::new(&file_path)
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "download".to_string());

                if let Ok(download_id) = self.db.insert_download(
                    self.active_profile_id,
                    url,
                    file_name,
                    file_path,
                    total_bytes,
                ) {
                    attach_download_listeners(download_id, &operation, self.proxy.clone());
                    self.active_downloads
                        .insert(download_id, (tab_id, operation));
                    self.sync_chrome_ui();
                    if self.active_panel == Some(BuiltInPanel::Downloads) {
                        self.push_downloads_data();
                    }
                }
            }
            UiEvent::DownloadProgress {
                download_id,
                received_bytes,
                total_bytes,
            } => {
                self.db
                    .update_download_progress(download_id, received_bytes, total_bytes, None);
                if self.active_panel == Some(BuiltInPanel::Downloads) {
                    self.db.flush();
                    self.push_downloads_data();
                }
            }
            UiEvent::DownloadStateChanged { download_id, state } => {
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
                self.db
                    .update_download_progress(download_id, received, total, Some(state));
                self.sync_chrome_ui();
                if self.active_panel == Some(BuiltInPanel::Downloads) {
                    self.db.flush();
                    self.push_downloads_data();
                }
            }
            UiEvent::BrowsingDataCleared { success } => {
                if self.active_panel == Some(BuiltInPanel::History) {
                    let msg = if success {
                        "Cleared history, cookies, and cache."
                    } else {
                        "History cleared (cookies/cache could not be cleared)."
                    };
                    self.push_history_data(Some(msg.to_string()));
                }
            }
            UiEvent::TabNavigationStarting { tab_id, url } => {
                if let Some(tab) = self.tabs.get_mut(tab_id) {
                    tab.is_loading = true;
                    tab.lifecycle = TabLifecycle::Loading;
                    if !url.is_empty() {
                        tab.is_internal_newtab = url.starts_with("https://newtab.lightbrowser/");
                        tab.url = url;
                    }
                }
                self.persist_session();
                self.sync_chrome_ui();
            }
            UiEvent::TabNavigationCompleted { tab_id } => {
                let mut visit = None;
                if let Some(tab) = self.tabs.get_mut(tab_id) {
                    tab.is_loading = false;
                    tab.lifecycle = TabLifecycle::Ready;
                    if !tab.is_internal_newtab && is_http_url(&tab.url) {
                        visit = Some((tab.url.clone(), tab.title.clone()));
                    }
                }
                if let Some((url, title)) = visit {
                    self.db
                        .record_history_visit(self.active_profile_id, url, title);
                }
                self.persist_session();
                self.sync_chrome_ui();
            }
        }
    }

    pub fn on_resize(&mut self) {
        self.close_overlay();
        self.update_layout();
    }

    pub fn on_scale_factor_changed(&mut self, scale_factor: f64) {
        self.scale_factor = scale_factor;
        self.close_overlay();
        self.update_layout();
    }

    fn persist_session(&self) {
        self.db.replace_session_tabs(
            self.active_profile_id,
            self.active_workspace_id,
            self.tabs.to_saved_rows(),
        );
    }

    fn enqueue_controller(&mut self, profile_name: &str, in_private: bool, role: WebViewRole) {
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
        self.pump_controller_queue();
    }

    fn pump_controller_queue(&mut self) {
        if self.creating_controller {
            return;
        }
        let Some(env) = self.env.clone() else {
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
                &env,
                self.hwnd,
                &req.profile_name,
                req.in_private,
                req.role,
                self.ui_dir.clone(),
                self.proxy.clone(),
            );
            break;
        }
    }

    fn ensure_tab_instantiated(&mut self, tab_id: TabId) {
        if !self.tab_handles.contains_key(&tab_id) {
            self.enqueue_controller(DEFAULT_PROFILE_NAME, false, WebViewRole::Tab(tab_id));
        }
    }

    fn new_tab(&mut self) {
        self.new_tab_with_url(NEWTAB_URL, true);
    }

    fn new_tab_with_url(&mut self, url: &str, is_newtab: bool) {
        self.close_overlay();
        self.close_panel();
        self.exit_fullscreen();
        let tab_id = self.tabs.create_tab(url, is_newtab, None, true);
        self.ensure_tab_instantiated(tab_id);
        self.persist_session();
        self.update_layout();
        self.sync_chrome_ui();
    }

    fn activate_tab(&mut self, tab_id: TabId) {
        self.close_overlay();
        let had_panel = self.active_panel.take().is_some();
        if self.tabs.active_id() == Some(tab_id) {
            if had_panel {
                self.update_layout();
                self.sync_chrome_ui();
            }
            return;
        }
        self.exit_fullscreen();
        if self.tabs.activate_tab(tab_id) {
            self.ensure_tab_instantiated(tab_id);
            self.persist_session();
            self.update_layout();
            self.sync_chrome_ui();
        }
    }

    fn close_tab(&mut self, tab_id: TabId) {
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
        if let Some(handle) = self.tab_handles.remove(&outcome.closed_id) {
            handle.close();
        }

        self.ensure_tab_instantiated(outcome.new_active_id);
        self.persist_session();
        self.update_layout();
        self.sync_chrome_ui();
    }

    fn reopen_closed_tab(&mut self) {
        self.close_overlay();
        self.close_panel();
        self.exit_fullscreen();
        if let Some(tab_id) = self.tabs.reopen_closed_tab() {
            self.ensure_tab_instantiated(tab_id);
            self.persist_session();
            self.update_layout();
            self.sync_chrome_ui();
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

    fn toggle_pin(&mut self, tab_id: TabId) {
        if self.tabs.toggle_pin(tab_id) {
            self.persist_session();
            self.sync_chrome_ui();
        }
    }

    fn open_panel(&mut self, panel: BuiltInPanel) {
        self.close_overlay();
        self.exit_fullscreen();
        self.active_panel = Some(panel);
        self.update_layout();
        self.sync_chrome_ui();
        match panel {
            BuiltInPanel::Bookmarks => self.push_bookmarks_data(None),
            BuiltInPanel::History => self.push_history_data(None),
            BuiltInPanel::Downloads => self.push_downloads_data(),
            BuiltInPanel::Settings => self.push_settings_data(),
        }
        if let Some(chrome) = &self.chrome {
            chrome.focus();
        }
    }

    fn close_panel(&mut self) {
        if self.active_panel.take().is_some() {
            self.update_layout();
            self.sync_chrome_ui();
        }
    }

    fn push_bookmarks_data(&self, status: Option<String>) {
        if let Some(chrome) = &self.chrome {
            let items = self.db.list_bookmarks(
                self.active_profile_id,
                Some(self.bookmarks_search_query.as_str()),
            );
            chrome.post_json(&ChromeMessageOut::BookmarksData { items, status });
        }
    }

    fn push_history_data(&self, status: Option<String>) {
        if let Some(chrome) = &self.chrome {
            let items =
                self.db
                    .query_history(self.active_profile_id, &self.history_search_query, 300);
            chrome.post_json(&ChromeMessageOut::HistoryData { items, status });
        }
    }

    fn push_downloads_data(&self) {
        if let Some(chrome) = &self.chrome {
            let items = self.db.list_downloads(self.active_profile_id, 200);
            chrome.post_json(&ChromeMessageOut::DownloadsData { items });
        }
    }

    fn push_settings_data(&self) {
        if let Some(chrome) = &self.chrome {
            chrome.post_json(&ChromeMessageOut::SettingsData {
                settings: self.settings.clone(),
            });
        }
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

    fn show_overlay_rect(&mut self, mode: OverlayMode, rect: RECT, focus_overlay: bool) {
        let Some(overlay) = &self.overlay else {
            return;
        };
        self.overlay_mode = mode;
        self.overlay_rect = Some(rect);
        overlay.set_bounds(rect);
        overlay.bring_to_top();
        overlay.set_visible(true);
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
        if !self.overlay_ui_ready {
            return;
        }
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
        if let Some(overlay) = &self.overlay {
            overlay.post_json(&OverlayMessageOut::TabMenu { tab_id, items });
        }
        self.show_overlay_rect(OverlayMode::TabMenu, rect, true);
    }

    fn open_app_menu(&mut self, x_dip: f64, y_dip: f64) {
        if !self.overlay_ui_ready {
            return;
        }
        let items = vec![
            MenuItemDto {
                action: "bookmarks",
                label: "Bookmarks",
                disabled: false,
            },
            MenuItemDto {
                action: "history",
                label: "History (Ctrl+H)",
                disabled: false,
            },
            MenuItemDto {
                action: "downloads",
                label: "Downloads (Ctrl+J)",
                disabled: false,
            },
            MenuItemDto {
                action: "settings",
                label: "Settings",
                disabled: false,
            },
        ];
        let h_dip = (items.len() as f64) * 32.0 + 18.0;
        let Some(rect) = self.clamped_overlay_rect(
            x_dip - OVERLAY_MENU_WIDTH_DIP,
            y_dip,
            OVERLAY_MENU_WIDTH_DIP,
            h_dip,
        ) else {
            return;
        };
        if let Some(overlay) = &self.overlay {
            overlay.post_json(&OverlayMessageOut::AppMenu { items });
        }
        self.show_overlay_rect(OverlayMode::AppMenu, rect, true);
    }

    fn open_bookmark_popover(&mut self, x_dip: f64, y_dip: f64) {
        if !self.overlay_ui_ready {
            return;
        }
        let Some(tab) = self.tabs.active_tab().cloned() else {
            return;
        };
        if tab.is_internal_newtab || !is_http_url(&tab.url) {
            return;
        }

        let existing = self.db.find_bookmark_by_url(self.active_profile_id, &tab.url);
        let (bookmark_id, title, parent_id) = match existing {
            Some(bm) => (Some(bm.id), bm.title, bm.parent_id),
            None => {
                // Immediately add the bookmark on Ctrl+D / star click so it's saved even if user presses Esc/closes popover.
                let title = if tab.title.is_empty() {
                    tab.url.clone()
                } else {
                    tab.title.clone()
                };
                let added_id = self
                    .db
                    .add_bookmark(
                        self.active_profile_id,
                        None,
                        false,
                        title.clone(),
                        tab.url.clone(),
                    )
                    .ok();
                self.sync_chrome_ui();
                (added_id, title, None)
            }
        };

        let folders = self
            .db
            .list_bookmark_folders(self.active_profile_id)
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
        if let Some(overlay) = &self.overlay {
            overlay.post_json(&OverlayMessageOut::BookmarkPopover {
                bookmark_id,
                title,
                url: tab.url,
                parent_id,
                folders,
            });
        }
        self.show_overlay_rect(OverlayMode::BookmarkPopover, rect, true);
    }

    fn show_address_suggestions(&mut self, text: &str, left_dip: f64, top_dip: f64, width_dip: f64) {
        if !self.overlay_ui_ready {
            return;
        }
        let items = self.db.query_suggestions(self.active_profile_id, text, 6);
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
        // Never steal focus from the Chrome address bar while typing!
        self.show_overlay_rect(OverlayMode::AddressSuggestions, rect, false);
    }

    fn close_overlay(&mut self) {
        if self.overlay_mode != OverlayMode::None {
            self.overlay_mode = OverlayMode::None;
            self.overlay_rect = None;
            self.current_suggestions.clear();
            self.highlighted_suggestion = -1;
            if let Some(overlay) = &self.overlay {
                overlay.set_visible(false);
            }
        }
    }

    fn handle_shortcut(&mut self, shortcut: Shortcut) {
        self.close_overlay();
        match shortcut {
            Shortcut::NewTab => self.new_tab(),
            Shortcut::CloseTab => {
                if let Some(active_id) = self.tabs.active_id() {
                    self.close_tab(active_id);
                }
            }
            Shortcut::ReopenClosedTab => self.reopen_closed_tab(),
            Shortcut::NextTab => {
                self.close_panel();
                if let Some(id) = self.tabs.activate_next() {
                    self.exit_fullscreen();
                    self.ensure_tab_instantiated(id);
                    self.persist_session();
                    self.update_layout();
                    self.sync_chrome_ui();
                }
            }
            Shortcut::PrevTab => {
                self.close_panel();
                if let Some(id) = self.tabs.activate_prev() {
                    self.exit_fullscreen();
                    self.ensure_tab_instantiated(id);
                    self.persist_session();
                    self.update_layout();
                    self.sync_chrome_ui();
                }
            }
            Shortcut::SelectTabSlot(slot) => {
                self.close_panel();
                if let Some(id) = self.tabs.activate_slot(slot) {
                    self.exit_fullscreen();
                    self.ensure_tab_instantiated(id);
                    self.persist_session();
                    self.update_layout();
                    self.sync_chrome_ui();
                }
            }
            Shortcut::SelectLastTab => {
                self.close_panel();
                if let Some(id) = self.tabs.activate_slot(9) {
                    self.exit_fullscreen();
                    self.ensure_tab_instantiated(id);
                    self.persist_session();
                    self.update_layout();
                    self.sync_chrome_ui();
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
                self.close_panel();
                if let Some(h) = self.active_tab_handle() {
                    h.go_back();
                }
            }
            Shortcut::Forward => {
                self.close_panel();
                if let Some(h) = self.active_tab_handle() {
                    h.go_forward();
                }
            }
            Shortcut::Refresh => {
                self.close_panel();
                if let Some(h) = self.active_tab_handle() {
                    h.reload();
                }
            }
            Shortcut::BookmarkPage => {
                let mut client = RECT::default();
                let right_dip = if unsafe { GetClientRect(self.hwnd, &mut client) }.is_ok() {
                    f64::from((client.right - client.left).max(0)) / self.scale_factor - 48.0
                } else {
                    900.0
                };
                self.open_bookmark_popover(right_dip, TOOLBAR_HEIGHT_DIP + 2.0);
            }
            Shortcut::OpenHistory => self.open_panel(BuiltInPanel::History),
            Shortcut::OpenDownloads => self.open_panel(BuiltInPanel::Downloads),
        }
    }

    fn active_tab_handle(&self) -> Option<&WebViewHandle> {
        let id = self.tabs.active_id()?;
        self.tab_handles.get(&id)
    }

    fn handle_chrome_message(&mut self, raw_json: &str) {
        let Ok(cmd) = serde_json::from_str::<ChromeCommand>(raw_json) else {
            return;
        };

        match cmd {
            ChromeCommand::Ready => {
                self.chrome_ui_ready = true;
                self.sync_chrome_ui();
            }
            ChromeCommand::DismissOverlay => self.close_overlay(),
            ChromeCommand::ClosePanel => self.close_panel(),
            ChromeCommand::OpenUrlFromPanel { url, new_tab } => {
                if !is_http_url(&url) {
                    return;
                }
                if new_tab {
                    self.new_tab_with_url(&url, false);
                } else {
                    self.close_panel();
                    if let Some(h) = self.active_tab_handle() {
                        h.navigate(&url);
                    }
                }
            }
            ChromeCommand::NewTab => self.new_tab(),
            ChromeCommand::ActivateTab { tab_id } => self.activate_tab(tab_id),
            ChromeCommand::CloseTab { tab_id } => self.close_tab(tab_id),
            ChromeCommand::ToggleSidebar => {
                self.close_overlay();
                self.sidebar_collapsed = !self.sidebar_collapsed;
                self.update_layout();
                self.sync_chrome_ui();
            }
            ChromeCommand::ToggleMute { tab_id } => self.toggle_mute(tab_id),
            ChromeCommand::TogglePin { tab_id } => self.toggle_pin(tab_id),
            ChromeCommand::ReorderTab {
                dragged_id,
                target_id,
            } => {
                if self.tabs.reorder_tab(dragged_id, target_id) {
                    self.persist_session();
                    self.sync_chrome_ui();
                }
            }
            ChromeCommand::OpenTabMenu { tab_id, x, y } => self.open_tab_menu(tab_id, x, y),
            ChromeCommand::OpenAppMenu { x, y } => self.open_app_menu(x, y),
            ChromeCommand::OpenBookmarkPopover { x, y } => self.open_bookmark_popover(x, y),
            ChromeCommand::OmniboxQuery {
                text,
                left,
                top,
                width,
            } => {
                self.show_address_suggestions(&text, left, top, width);
            }
            ChromeCommand::OmniboxHighlight { delta } => {
                if self.overlay_mode != OverlayMode::AddressSuggestions
                    || self.current_suggestions.is_empty()
                {
                    return;
                }
                let len = self.current_suggestions.len() as i32;
                self.highlighted_suggestion = if self.highlighted_suggestion < 0 {
                    if delta > 0 {
                        0
                    } else {
                        len - 1
                    }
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
            ChromeCommand::OmniboxAcceptSuggestion => {
                if self.overlay_mode == OverlayMode::AddressSuggestions
                    && self.highlighted_suggestion >= 0
                {
                    if let Some(item) = self
                        .current_suggestions
                        .get(self.highlighted_suggestion as usize)
                        .cloned()
                    {
                        self.close_overlay();
                        self.close_panel();
                        if let Some(handle) = self.active_tab_handle() {
                            handle.navigate(&item.url);
                        }
                    }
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
                        self.close_panel();
                        if let Some(handle) = self.active_tab_handle() {
                            handle.navigate(&item.url);
                        }
                        return;
                    }
                }
                self.close_overlay();
                self.close_panel();
                let template = self.settings.search_template();
                if let (Some(url), Some(handle)) = (
                    resolve_omnibox_input(&input, template),
                    self.active_tab_handle(),
                ) {
                    handle.navigate(&url);
                }
            }
            ChromeCommand::Back => {
                self.close_panel();
                if let Some(h) = self.active_tab_handle() {
                    h.go_back();
                }
            }
            ChromeCommand::Forward => {
                self.close_panel();
                if let Some(h) = self.active_tab_handle() {
                    h.go_forward();
                }
            }
            ChromeCommand::Refresh => {
                self.close_panel();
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
                self.close_panel();
                if let Some(h) = self.active_tab_handle() {
                    h.navigate(NEWTAB_URL);
                }
            }
            ChromeCommand::QueryBookmarks { query } => {
                self.bookmarks_search_query = query;
                self.push_bookmarks_data(None);
            }
            ChromeCommand::CreateBookmarkFolder { parent_id, title } => {
                let t = title.trim();
                if !t.is_empty() {
                    let _ = self.db.add_bookmark(
                        self.active_profile_id,
                        parent_id,
                        true,
                        t.to_string(),
                        String::new(),
                    );
                    self.push_bookmarks_data(Some(format!("Created folder \"{t}\".")));
                }
            }
            ChromeCommand::RenameBookmark { id, title } => {
                let t = title.trim();
                if !t.is_empty() {
                    let _ = self.db.rename_bookmark(id, t.to_string());
                    self.push_bookmarks_data(None);
                }
            }
            ChromeCommand::DeleteBookmark { id } => {
                let _ = self.db.delete_bookmark_recursive(id);
                self.sync_chrome_ui();
                self.push_bookmarks_data(None);
            }
            ChromeCommand::ImportBookmarksHtml { html } => {
                let status = match self.db.import_bookmarks_html(self.active_profile_id, &html) {
                    Ok(count) => format!("Imported {count} bookmark(s)."),
                    Err(e) => format!("Import failed: {e}"),
                };
                self.sync_chrome_ui();
                self.push_bookmarks_data(Some(status));
            }
            ChromeCommand::QueryHistory { query } => {
                self.history_search_query = query;
                self.push_history_data(None);
            }
            ChromeCommand::DeleteHistoryEntry { id } => {
                let _ = self.db.delete_history_entry(id);
                self.push_history_data(None);
            }
            ChromeCommand::ClearHistory {
                start_ts,
                end_ts,
                clear_cookies_cache,
            } => {
                let _ = self
                    .db
                    .delete_history_range(self.active_profile_id, start_ts, end_ts);
                if clear_cookies_cache {
                    if let Some(handle) = self.active_tab_handle() {
                        clear_browsing_data(
                            &handle.webview,
                            start_ts,
                            end_ts,
                            self.proxy.clone(),
                        );
                    }
                    self.push_history_data(Some("Clearing cookies and cache...".to_string()));
                } else {
                    self.push_history_data(Some("History cleared.".to_string()));
                }
            }
            ChromeCommand::QueryDownloads => self.push_downloads_data(),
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
                let valid = matches!(
                    key.as_str(),
                    "search_engine"
                        | "custom_search_url"
                        | "theme"
                        | "adblock_enabled"
                        | "focus_mode_enabled"
                        | "sleeping_tabs_enabled"
                );
                if valid {
                    let _ = self.db.save_setting_sync(0, &key, &value);
                    self.settings = self.db.load_settings();
                    self.sync_chrome_ui();
                    self.push_settings_data();
                }
            }
        }
    }

    fn handle_overlay_message(&mut self, raw_json: &str) {
        let Ok(cmd) = serde_json::from_str::<OverlayCommand>(raw_json) else {
            return;
        };

        match cmd {
            OverlayCommand::Ready => {
                self.overlay_ui_ready = true;
            }
            OverlayCommand::Close => self.close_overlay(),
            OverlayCommand::MenuAction { action, tab_id } => {
                self.close_overlay();
                match action.as_str() {
                    "pin" => {
                        if let Some(id) = tab_id {
                            self.toggle_pin(id);
                        }
                    }
                    "mute" => {
                        if let Some(id) = tab_id {
                            self.toggle_mute(id);
                        }
                    }
                    "close" => {
                        if let Some(id) = tab_id {
                            self.close_tab(id);
                        }
                    }
                    "reopen" => self.reopen_closed_tab(),
                    _ => {}
                }
            }
            OverlayCommand::AppMenuAction { action } => {
                self.close_overlay();
                match action.as_str() {
                    "bookmarks" => self.open_panel(BuiltInPanel::Bookmarks),
                    "history" => self.open_panel(BuiltInPanel::History),
                    "downloads" => self.open_panel(BuiltInPanel::Downloads),
                    "settings" => self.open_panel(BuiltInPanel::Settings),
                    _ => {}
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
                        let _ = self.db.update_bookmark(id, parent_id, t.to_string());
                    }
                }
                self.sync_chrome_ui();
                if self.active_panel == Some(BuiltInPanel::Bookmarks) {
                    self.push_bookmarks_data(None);
                }
            }
            OverlayCommand::BookmarkRemove { bookmark_id } => {
                self.close_overlay();
                let _ = self.db.delete_bookmark_recursive(bookmark_id);
                self.sync_chrome_ui();
                if self.active_panel == Some(BuiltInPanel::Bookmarks) {
                    self.push_bookmarks_data(None);
                }
            }
            OverlayCommand::SelectSuggestion { url } => {
                self.close_overlay();
                self.close_panel();
                if is_http_url(&url) {
                    if let Some(h) = self.active_tab_handle() {
                        h.navigate(&url);
                    }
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
                    top: toolbar_h,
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
            if self.overlay_mode != OverlayMode::None {
                if let Some(rect) = self.overlay_rect {
                    overlay.set_bounds(rect);
                }
                overlay.bring_to_top();
                overlay.set_visible(true);
            } else {
                overlay.set_visible(false);
            }
        }
    }

    fn sync_chrome_ui(&self) {
        let Some(tab) = self.tabs.active_tab() else {
            return;
        };

        let window_title = match self.active_panel {
            Some(BuiltInPanel::Bookmarks) => "Bookmarks - Light Browser".to_string(),
            Some(BuiltInPanel::History) => "History - Light Browser".to_string(),
            Some(BuiltInPanel::Downloads) => "Downloads - Light Browser".to_string(),
            Some(BuiltInPanel::Settings) => "Settings - Light Browser".to_string(),
            None if tab.title.is_empty() || tab.is_internal_newtab => "Light Browser".to_string(),
            None => format!("{} - Light Browser", tab.title),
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
                && self
                    .db
                    .find_bookmark_by_url(self.active_profile_id, &tab.url)
                    .is_some();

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
                })
                .collect();

            chrome.post_json(&ChromeMessageOut::State {
                url: display_url,
                title: tab.title.as_str(),
                can_go_back: tab.can_go_back,
                can_go_forward: tab.can_go_forward,
                is_loading: tab.is_loading,
                is_newtab: tab.is_internal_newtab,
                is_bookmarked,
                active_downloads_count: self.active_downloads.len(),
                sidebar_collapsed: self.sidebar_collapsed,
                active_tab_id: self.tabs.active_id(),
                has_closed_tabs: self.tabs.has_closed_tabs(),
                active_panel: self.active_panel,
                theme: self.settings.theme.as_str(),
                tabs,
            });
        }
    }
}

fn is_http_url(url: &str) -> bool {
    url.starts_with("http://") || url.starts_with("https://")
}

fn resolve_ui_dir() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let candidate = dir.join("ui");
            if candidate.join("chrome.html").is_file() {
                return candidate;
            }
        }
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui")
}

fn resolve_data_root() -> PathBuf {
    if let Some(local_app_data) = std::env::var_os("LOCALAPPDATA") {
        return PathBuf::from(local_app_data).join("LightBrowser");
    }
    PathBuf::from(".lightbrowser-data")
}
