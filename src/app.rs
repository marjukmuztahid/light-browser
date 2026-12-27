use std::collections::HashMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tao::event_loop::EventLoopProxy;
use tao::platform::windows::WindowExtWindows;
use tao::window::Window;
use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Environment;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::WindowsAndMessaging::GetClientRect;

use crate::tabs::{
    resolve_omnibox_input, TabId, TabLifecycle, TabManager, DEFAULT_SEARCH_URL, NEWTAB_URL,
};
use crate::webview::{
    create_controller, create_shared_environment, UiEvent, WebViewHandle, WebViewRole,
};

const TOOLBAR_HEIGHT_DIP: f64 = 48.0;
const CHROME_PROFILE_NAME: &str = "__chrome_ui";
const DEFAULT_PROFILE_NAME: &str = "default";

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
}

#[derive(Debug, Serialize)]
struct ChromeState<'a> {
    url: &'a str,
    title: &'a str,
    can_go_back: bool,
    can_go_forward: bool,
    is_loading: bool,
    is_newtab: bool,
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
    tab_handles: HashMap<TabId, WebViewHandle>,
    tabs: TabManager,
    chrome_ui_ready: bool,
}

impl BrowserApp {
    pub fn new(window: Window, proxy: EventLoopProxy<()>) -> Self {
        let hwnd = HWND(window.hwnd() as *mut std::ffi::c_void);
        let scale_factor = window.scale_factor();
        let ui_dir = resolve_ui_dir();
        let mut tabs = TabManager::new();
        tabs.create_tab(NEWTAB_URL, true);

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
            tab_handles: HashMap::new(),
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
                self.env = Some(env.clone());
                // Create controllers sequentially so child HWND diffing uniquely maps each layer.
                create_controller(
                    &env,
                    self.hwnd,
                    CHROME_PROFILE_NAME,
                    false,
                    WebViewRole::Chrome,
                    self.ui_dir.clone(),
                    self.proxy.clone(),
                );
            }
            UiEvent::EnvironmentReady(Err(err)) => {
                eprintln!("Fatal WebView2 environment error: {err}");
            }
            UiEvent::ChromeReady(handle) => {
                self.chrome = Some(handle);
                self.update_layout();
                if let Some(env) = self.env.clone() {
                    create_controller(
                        &env,
                        self.hwnd,
                        CHROME_PROFILE_NAME,
                        false,
                        WebViewRole::Overlay,
                        self.ui_dir.clone(),
                        self.proxy.clone(),
                    );
                }
            }
            UiEvent::OverlayReady(handle) => {
                self.overlay = Some(handle);
                self.update_layout();
                if let (Some(env), Some(tab_id)) = (self.env.clone(), self.tabs.active_id()) {
                    create_controller(
                        &env,
                        self.hwnd,
                        DEFAULT_PROFILE_NAME,
                        false,
                        WebViewRole::Tab(tab_id),
                        self.ui_dir.clone(),
                        self.proxy.clone(),
                    );
                }
            }
            UiEvent::TabReady { tab_id, handle } => {
                let target_url = self
                    .tabs
                    .get_mut(tab_id)
                    .map(|t| {
                        t.lifecycle = TabLifecycle::Ready;
                        t.url.clone()
                    });
                handle.navigate(target_url.as_deref().unwrap_or(NEWTAB_URL));
                self.tab_handles.insert(tab_id, handle);
                self.update_layout();
                self.sync_chrome_ui();
            }
            UiEvent::WebViewError(err) => {
                eprintln!("WebView2 error: {err}");
            }
            UiEvent::ChromeMessage(raw) => self.handle_chrome_message(&raw),
            UiEvent::OverlayMessage(_raw) => {
                // Populated in Phase 2/3 for menus and address suggestions.
            }
            UiEvent::TabSourceChanged { tab_id, url } => {
                if let Some(tab) = self.tabs.get_mut(tab_id) {
                    tab.is_internal_newtab = url.starts_with("https://newtab.lightbrowser/");
                    tab.url = url;
                }
                if self.tabs.active_id() == Some(tab_id) {
                    self.sync_chrome_ui();
                }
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
                    } else {
                        title
                    };
                }
                if self.tabs.active_id() == Some(tab_id) {
                    self.sync_chrome_ui();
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
                if self.tabs.active_id() == Some(tab_id) {
                    self.sync_chrome_ui();
                }
            }
            UiEvent::TabNavigationCompleted { tab_id } => {
                if let Some(tab) = self.tabs.get_mut(tab_id) {
                    tab.is_loading = false;
                    tab.lifecycle = TabLifecycle::Ready;
                }
                if self.tabs.active_id() == Some(tab_id) {
                    self.sync_chrome_ui();
                }
            }
        }
    }

    pub fn on_resize(&self) {
        self.update_layout();
    }

    pub fn on_scale_factor_changed(&mut self, scale_factor: f64) {
        self.scale_factor = scale_factor;
        self.update_layout();
    }

    fn handle_chrome_message(&mut self, raw_json: &str) {
        let Ok(cmd) = serde_json::from_str::<ChromeCommand>(raw_json) else {
            return;
        };

        let Some(active_id) = self.tabs.active_id() else {
            return;
        };
        let Some(tab_handle) = self.tab_handles.get(&active_id) else {
            if matches!(cmd, ChromeCommand::Ready) {
                self.chrome_ui_ready = true;
                self.sync_chrome_ui();
            }
            return;
        };

        match cmd {
            ChromeCommand::Ready => {
                self.chrome_ui_ready = true;
                self.sync_chrome_ui();
            }
            ChromeCommand::Navigate { input } => {
                if let Some(url) = resolve_omnibox_input(&input, DEFAULT_SEARCH_URL) {
                    tab_handle.navigate(&url);
                }
            }
            ChromeCommand::Back => tab_handle.go_back(),
            ChromeCommand::Forward => tab_handle.go_forward(),
            ChromeCommand::Refresh => tab_handle.reload(),
            ChromeCommand::Stop => tab_handle.stop(),
            ChromeCommand::Home => tab_handle.navigate(NEWTAB_URL),
        }
    }

    fn update_layout(&self) {
        let mut client = RECT::default();
        if unsafe { GetClientRect(self.hwnd, &mut client) }.is_err() {
            return;
        }
        let width = (client.right - client.left).max(0);
        let height = (client.bottom - client.top).max(0);
        let toolbar_h = (TOOLBAR_HEIGHT_DIP * self.scale_factor).round() as i32;
        let toolbar_h = toolbar_h.clamp(0, height);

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
                    left: 0,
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
            chrome.post_json(&ChromeState {
                url: display_url,
                title: tab.title.as_str(),
                can_go_back: tab.can_go_back,
                can_go_forward: tab.can_go_forward,
                is_loading: tab.is_loading,
                is_newtab: tab.is_internal_newtab,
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
