use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tao::event_loop::EventLoopProxy;
use tao::platform::windows::WindowExtWindows;
use tao::window::{Fullscreen, Window};
use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2Deferral, ICoreWebView2Environment, ICoreWebView2NewWindowRequestedEventArgs,
};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::WindowsAndMessaging::GetClientRect;

use crate::tabs::{
    resolve_omnibox_input, TabId, TabLifecycle, TabManager, DEFAULT_SEARCH_URL, NEWTAB_URL,
};
use crate::webview::{
    create_controller, create_shared_environment, Shortcut, UiEvent, WebViewHandle, WebViewRole,
};

const TOOLBAR_HEIGHT_DIP: f64 = 48.0;
const SIDEBAR_WIDTH_DIP: f64 = 228.0;
const OVERLAY_MENU_WIDTH_DIP: f64 = 192.0;
const CHROME_PROFILE_NAME: &str = "__chrome_ui";
const DEFAULT_PROFILE_NAME: &str = "default";

struct CreateRequest {
    profile_name: String,
    in_private: bool,
    role: WebViewRole,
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
    DismissOverlay,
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
        sidebar_collapsed: bool,
        active_tab_id: Option<TabId>,
        has_closed_tabs: bool,
        tabs: Vec<TabDto<'a>>,
    },
    FocusAddressBar,
}

#[derive(Debug, Serialize)]
struct MenuItemDto {
    action: &'static str,
    label: &'static str,
    disabled: bool,
}

#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum OverlayMessageOut {
    TabMenu {
        tab_id: TabId,
        items: Vec<MenuItemDto>,
    },
}

pub struct BrowserApp {
    window: Window,
    hwnd: HWND,
    scale_factor: f64,
    proxy: EventLoopProxy<()>,
    ui_dir: PathBuf,
    env: Option<ICoreWebView2Environment>,
    chrome: Option<WebViewHandle>,
    overlay: Option<WebViewHandle>,
    overlay_visible: bool,
    overlay_rect: Option<RECT>,
    overlay_ui_ready: bool,
    sidebar_collapsed: bool,
    is_fullscreen: bool,
    tab_handles: HashMap<TabId, WebViewHandle>,
    pending_creations: VecDeque<CreateRequest>,
    creating_controller: bool,
    pending_popups: HashMap<TabId, (ICoreWebView2NewWindowRequestedEventArgs, ICoreWebView2Deferral)>,
    tabs: TabManager,
    chrome_ui_ready: bool,
}

impl BrowserApp {
    pub fn new(window: Window, proxy: EventLoopProxy<()>) -> Self {
        let hwnd = HWND(window.hwnd() as *mut std::ffi::c_void);
        let scale_factor = window.scale_factor();
        let ui_dir = resolve_ui_dir();
        let mut tabs = TabManager::new();
        tabs.create_tab(NEWTAB_URL, true, None, true);

        let app = Self {
            window,
            hwnd,
            scale_factor,
            proxy,
            ui_dir,
            env: None,
            chrome: None,
            overlay: None,
            overlay_visible: false,
            overlay_rect: None,
            overlay_ui_ready: false,
            sidebar_collapsed: false,
            is_fullscreen: false,
            tab_handles: HashMap::new(),
            pending_creations: VecDeque::new(),
            creating_controller: false,
            pending_popups: HashMap::new(),
            tabs,
            chrome_ui_ready: false,
        };

        let user_data_dir = resolve_user_data_dir();
        let _ = std::fs::create_dir_all(&user_data_dir);
        create_shared_environment(&user_data_dir, app.proxy.clone());

        app
    }

    pub fn handle_event(&mut self, event: UiEvent) {
        match event {
            UiEvent::EnvironmentReady(Ok(env)) => {
                self.env = Some(env);
                self.enqueue_controller(CHROME_PROFILE_NAME, false, WebViewRole::Chrome);
                self.enqueue_controller(CHROME_PROFILE_NAME, false, WebViewRole::Overlay);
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
                    // Tab was closed while its controller was still initializing.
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
                    // Supplying SetNewWindow preserves window.opener for OAuth sign-in popups.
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
            UiEvent::OverlayLostFocus => self.close_overlay(),
            UiEvent::ChromeMessage(raw) => self.handle_chrome_message(&raw),
            UiEvent::OverlayMessage(raw) => self.handle_overlay_message(&raw),
            UiEvent::TabSourceChanged { tab_id, url } => {
                if let Some(tab) = self.tabs.get_mut(tab_id) {
                    tab.is_internal_newtab = url.starts_with("https://newtab.lightbrowser/");
                    tab.url = url;
                }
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
                if let Some(tab) = self.tabs.get_mut(tab_id) {
                    tab.title = if title.is_empty() && tab.is_internal_newtab {
                        "New Tab".to_string()
                    } else if title.is_empty() {
                        tab.url.clone()
                    } else {
                        title
                    };
                }
                self.sync_chrome_ui();
            }
            UiEvent::TabFaviconChanged {
                tab_id,
                favicon_url,
            } => {
                if let Some(tab) = self.tabs.get_mut(tab_id) {
                    tab.favicon_url = favicon_url;
                }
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
                self.exit_fullscreen();
                let new_tab_id = self.tabs.create_tab(uri, false, Some(opener_tab_id), true);
                self.pending_popups.insert(new_tab_id, (args, deferral));
                self.enqueue_controller(DEFAULT_PROFILE_NAME, false, WebViewRole::Tab(new_tab_id));
                self.update_layout();
                self.sync_chrome_ui();
            }
            UiEvent::TabWindowCloseRequested { tab_id } => {
                self.close_tab(tab_id);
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
                self.sync_chrome_ui();
            }
            UiEvent::TabNavigationCompleted { tab_id } => {
                if let Some(tab) = self.tabs.get_mut(tab_id) {
                    tab.is_loading = false;
                    tab.lifecycle = TabLifecycle::Ready;
                }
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

    fn enqueue_controller(&mut self, profile_name: &str, in_private: bool, role: WebViewRole) {
        // Avoid queueing duplicate tab controller creation.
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
        self.close_overlay();
        self.exit_fullscreen();
        let tab_id = self.tabs.create_tab(NEWTAB_URL, true, None, true);
        self.ensure_tab_instantiated(tab_id);
        self.update_layout();
        self.sync_chrome_ui();
    }

    fn activate_tab(&mut self, tab_id: TabId) {
        self.close_overlay();
        if self.tabs.active_id() == Some(tab_id) {
            return;
        }
        self.exit_fullscreen();
        if self.tabs.activate_tab(tab_id) {
            self.ensure_tab_instantiated(tab_id);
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
        self.update_layout();
        self.sync_chrome_ui();
    }

    fn reopen_closed_tab(&mut self) {
        self.close_overlay();
        self.exit_fullscreen();
        if let Some(tab_id) = self.tabs.reopen_closed_tab() {
            self.ensure_tab_instantiated(tab_id);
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
            self.sync_chrome_ui();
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

    fn open_tab_menu(&mut self, tab_id: TabId, x_dip: f64, y_dip: f64) {
        if !self.overlay_ui_ready {
            return;
        }
        let Some(tab) = self.tabs.get(tab_id) else {
            return;
        };
        let Some(overlay) = &self.overlay else {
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

        let mut client = RECT::default();
        if unsafe { GetClientRect(self.hwnd, &mut client) }.is_err() {
            return;
        }
        let client_w = (client.right - client.left).max(0);
        let client_h = (client.bottom - client.top).max(0);

        let menu_w = (OVERLAY_MENU_WIDTH_DIP * self.scale_factor).round() as i32;
        let menu_h = (((items.len() as f64) * 32.0 + 16.0) * self.scale_factor).round() as i32;
        let left = ((x_dip * self.scale_factor).round() as i32)
            .clamp(0, (client_w - menu_w).max(0));
        let top = ((y_dip * self.scale_factor).round() as i32)
            .clamp(0, (client_h - menu_h).max(0));
        let rect = RECT {
            left,
            top,
            right: (left + menu_w).min(client_w),
            bottom: (top + menu_h).min(client_h),
        };

        overlay.post_json(&OverlayMessageOut::TabMenu { tab_id, items });
        self.overlay_rect = Some(rect);
        self.overlay_visible = true;
        overlay.set_bounds(rect);
        overlay.bring_to_top();
        overlay.set_visible(true);
        overlay.focus();
    }

    fn close_overlay(&mut self) {
        if self.overlay_visible {
            self.overlay_visible = false;
            self.overlay_rect = None;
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
                if let Some(id) = self.tabs.activate_next() {
                    self.exit_fullscreen();
                    self.ensure_tab_instantiated(id);
                    self.update_layout();
                    self.sync_chrome_ui();
                }
            }
            Shortcut::PrevTab => {
                if let Some(id) = self.tabs.activate_prev() {
                    self.exit_fullscreen();
                    self.ensure_tab_instantiated(id);
                    self.update_layout();
                    self.sync_chrome_ui();
                }
            }
            Shortcut::SelectTabSlot(slot) => {
                if let Some(id) = self.tabs.activate_slot(slot) {
                    self.exit_fullscreen();
                    self.ensure_tab_instantiated(id);
                    self.update_layout();
                    self.sync_chrome_ui();
                }
            }
            Shortcut::SelectLastTab => {
                if let Some(id) = self.tabs.activate_slot(9) {
                    self.exit_fullscreen();
                    self.ensure_tab_instantiated(id);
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
                if let Some(h) = self.active_tab_handle() {
                    h.go_back();
                }
            }
            Shortcut::Forward => {
                if let Some(h) = self.active_tab_handle() {
                    h.go_forward();
                }
            }
            Shortcut::Refresh => {
                if let Some(h) = self.active_tab_handle() {
                    h.reload();
                }
            }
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
                    self.sync_chrome_ui();
                }
            }
            ChromeCommand::OpenTabMenu { tab_id, x, y } => self.open_tab_menu(tab_id, x, y),
            ChromeCommand::Navigate { input } => {
                self.close_overlay();
                if let (Some(url), Some(handle)) = (
                    resolve_omnibox_input(&input, DEFAULT_SEARCH_URL),
                    self.active_tab_handle(),
                ) {
                    handle.navigate(&url);
                }
            }
            ChromeCommand::Back => {
                if let Some(h) = self.active_tab_handle() {
                    h.go_back();
                }
            }
            ChromeCommand::Forward => {
                if let Some(h) = self.active_tab_handle() {
                    h.go_forward();
                }
            }
            ChromeCommand::Refresh => {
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
                if let Some(h) = self.active_tab_handle() {
                    h.navigate(NEWTAB_URL);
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

        let active_id = self.tabs.active_id();
        for (&id, handle) in &self.tab_handles {
            if Some(id) == active_id {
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
            if self.overlay_visible {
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

        let window_title = if tab.title.is_empty() || tab.is_internal_newtab {
            "Light Browser".to_string()
        } else {
            format!("{} - Light Browser", tab.title)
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
                sidebar_collapsed: self.sidebar_collapsed,
                active_tab_id: self.tabs.active_id(),
                has_closed_tabs: self.tabs.has_closed_tabs(),
                tabs,
            });
        }
    }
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

fn resolve_user_data_dir() -> PathBuf {
    if let Some(local_app_data) = std::env::var_os("LOCALAPPDATA") {
        return PathBuf::from(local_app_data)
            .join("LightBrowser")
            .join("WebView2");
    }
    PathBuf::from(".lightbrowser-data").join("WebView2")
}
