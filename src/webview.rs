use std::cell::RefCell;
use std::collections::{HashSet, VecDeque};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::thread;

use serde::Serialize;
use tao::event_loop::EventLoopProxy;
use tao::window::WindowId;
use url::Url;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    CreateCoreWebView2EnvironmentWithOptions, GetAvailableCoreWebView2BrowserVersionString,
    ICoreWebView2, ICoreWebView2Controller, ICoreWebView2Controller2, ICoreWebView2Deferral,
    ICoreWebView2DownloadOperation, ICoreWebView2Environment, ICoreWebView2Environment10,
    ICoreWebView2NewWindowRequestedEventArgs, ICoreWebView2PermissionRequestedEventArgs,
    ICoreWebView2Profile2, ICoreWebView2Profile6, ICoreWebView2Settings4, ICoreWebView2_13,
    ICoreWebView2_14, ICoreWebView2_15, ICoreWebView2_16, ICoreWebView2_22, ICoreWebView2_3,
    ICoreWebView2_4, ICoreWebView2_8, COREWEBVIEW2_BROWSING_DATA_KINDS,
    COREWEBVIEW2_BROWSING_DATA_KINDS_CACHE_STORAGE, COREWEBVIEW2_BROWSING_DATA_KINDS_COOKIES,
    COREWEBVIEW2_BROWSING_DATA_KINDS_DISK_CACHE,
    COREWEBVIEW2_BROWSING_DATA_KINDS_PASSWORD_AUTOSAVE, COREWEBVIEW2_COLOR,
    COREWEBVIEW2_DOWNLOAD_STATE, COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED,
    COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED, COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS,
    COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND, COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_ALLOW,
    COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_DENY, COREWEBVIEW2_KEY_EVENT_KIND,
    COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN, COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN,
    COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC, COREWEBVIEW2_PERMISSION_KIND,
    COREWEBVIEW2_PERMISSION_KIND_CAMERA, COREWEBVIEW2_PERMISSION_KIND_GEOLOCATION,
    COREWEBVIEW2_PERMISSION_KIND_MICROPHONE, COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS,
    COREWEBVIEW2_PREFERRED_COLOR_SCHEME_AUTO, COREWEBVIEW2_PREFERRED_COLOR_SCHEME_DARK,
    COREWEBVIEW2_PREFERRED_COLOR_SCHEME_LIGHT, COREWEBVIEW2_PRINT_DIALOG_KIND_BROWSER,
    COREWEBVIEW2_SERVER_CERTIFICATE_ERROR_ACTION_DEFAULT, COREWEBVIEW2_WEB_ERROR_STATUS,
    COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_COMMON_NAME_IS_INCORRECT,
    COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_EXPIRED,
    COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_IS_INVALID,
    COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_REVOKED, COREWEBVIEW2_WEB_RESOURCE_CONTEXT,
    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT,
    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_EVENT_SOURCE, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FETCH,
    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FONT, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE,
    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_MEDIA, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_PING,
    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_STYLESHEET,
    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_WEBSOCKET,
    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XML_HTTP_REQUEST,
    COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
};
use webview2_com::{
    take_pwstr, AcceleratorKeyPressedEventHandler,
    AddScriptToExecuteOnDocumentCreatedCompletedHandler, BytesReceivedChangedEventHandler,
    ClearBrowsingDataCompletedHandler, ContainsFullScreenElementChangedEventHandler,
    CreateCoreWebView2ControllerCompletedHandler, CreateCoreWebView2EnvironmentCompletedHandler,
    DocumentTitleChangedEventHandler, DownloadStartingEventHandler, FaviconChangedEventHandler,
    FocusChangedEventHandler, HistoryChangedEventHandler,
    IsDocumentPlayingAudioChangedEventHandler, IsMutedChangedEventHandler,
    NavigationCompletedEventHandler, NavigationStartingEventHandler,
    NewWindowRequestedEventHandler, PermissionRequestedEventHandler,
    ServerCertificateErrorDetectedEventHandler, SourceChangedEventHandler,
    StateChangedEventHandler, TrySuspendCompletedHandler, WebMessageReceivedEventHandler,
    WebResourceRequestedEventHandler, WindowCloseRequestedEventHandler,
};
use windows::core::{w, Interface, BOOL, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_PIPE_CONNECTED, HINSTANCE, HWND, LPARAM, RECT, WPARAM,
};
use windows::Win32::Storage::FileSystem::{ReadFile, PIPE_ACCESS_INBOUND};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE, PIPE_TYPE_BYTE,
    PIPE_WAIT,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegGetValueW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
    KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ, RRF_RT_REG_SZ,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_MENU, VK_SHIFT};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FileOpenDialog, IFileOpenDialog, ShellExecuteW, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM,
    FOS_NOCHANGEDIR, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, GetParent, LoadImageW, MessageBoxW, SendMessageW, SetWindowPos, HWND_TOP,
    ICON_BIG, ICON_SMALL, IDYES, IMAGE_ICON, LR_SHARED, MB_ICONERROR, MB_YESNO,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SW_SHOWNORMAL, WM_SETICON,
};

use crate::adblock::{AdBlocker, MAX_COSMETIC_MSG_BYTES};
use crate::tabs::TabId;

const SINGLE_INSTANCE_PIPE: &str = r"\\.\pipe\LightBrowserSingleInstanceV1";
pub const FOCUS_ONLY_TOKEN: &str = "__FOCUS__";

pub const CHROME_UI_URL: &str = "https://appassets.lightbrowser/chrome.html";
pub const OVERLAY_UI_URL: &str = "https://appassets.lightbrowser/overlay.html";
const CHROME_VIRTUAL_HOST: &str = "appassets.lightbrowser";
const NEWTAB_VIRTUAL_HOST: &str = "newtab.lightbrowser";
pub const WALLPAPERS_VIRTUAL_HOST: &str = "wallpapers.lightbrowser.local";
const THEME_VIRTUAL_HOST: &str = "theme.lightbrowser.local";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shortcut {
    NewTab,
    CloseTab,
    ReopenClosedTab,
    NextTab,
    PrevTab,
    SelectTabSlot(u8),
    SelectLastTab,
    FocusAddressBar,
    Back,
    Forward,
    Refresh,
    BookmarkPage,
    OpenBookmarks,
    OpenHistory,
    OpenDownloads,
    NewPrivateWindow,
}

/// Maps Win32 virtual key + modifier state to browser shortcuts, leaving WebView2 built-ins
/// (Ctrl+F find, Ctrl+P print, Ctrl+Plus/Minus/0 zoom, Esc, PDF controls, AltGr) untouched.
pub fn match_shortcut(vk: u32, ctrl: bool, shift: bool, alt: bool) -> Option<Shortcut> {
    const VK_TAB: u32 = 0x09;
    const VK_LEFT: u32 = 0x25;
    const VK_RIGHT: u32 = 0x27;
    const VK_D: u32 = 0x44;
    const VK_H: u32 = 0x48;
    const VK_J: u32 = 0x4A;
    const VK_L: u32 = 0x4C;
    const VK_N: u32 = 0x4E;
    const VK_O: u32 = 0x4F;
    const VK_T: u32 = 0x54;
    const VK_W: u32 = 0x57;
    const VK_F5: u32 = 0x74;

    if ctrl && !alt {
        match (shift, vk) {
            (false, VK_T) => return Some(Shortcut::NewTab),
            (true, VK_T) => return Some(Shortcut::ReopenClosedTab),
            (false, VK_W) => return Some(Shortcut::CloseTab),
            (false, VK_TAB) => return Some(Shortcut::NextTab),
            (true, VK_TAB) => return Some(Shortcut::PrevTab),
            (false, 0x31..=0x38) => return Some(Shortcut::SelectTabSlot((vk - 0x30) as u8)),
            (false, 0x39) => return Some(Shortcut::SelectLastTab),
            (false, VK_L) => return Some(Shortcut::FocusAddressBar),
            (false, VK_D) => return Some(Shortcut::BookmarkPage),
            (false, VK_H) => return Some(Shortcut::OpenHistory),
            (false, VK_J) => return Some(Shortcut::OpenDownloads),
            (true, VK_N) => return Some(Shortcut::NewPrivateWindow),
            (true, VK_O) => return Some(Shortcut::OpenBookmarks),
            _ => return None,
        }
    }

    if alt && !ctrl && !shift {
        match vk {
            VK_LEFT => return Some(Shortcut::Back),
            VK_RIGHT => return Some(Shortcut::Forward),
            _ => return None,
        }
    }

    if !ctrl && !shift && !alt && vk == VK_F5 {
        return Some(Shortcut::Refresh);
    }

    None
}

pub fn extract_origin(uri: &str) -> String {
    if let Ok(parsed) = Url::parse(uri) {
        let origin = parsed.origin().ascii_serialization();
        if origin != "null" && !origin.is_empty() {
            return origin;
        }
    }
    uri.to_string()
}

fn is_cert_web_error(status: COREWEBVIEW2_WEB_ERROR_STATUS) -> bool {
    status == COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_COMMON_NAME_IS_INCORRECT
        || status == COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_EXPIRED
        || status == COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_IS_INVALID
        || status == COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_REVOKED
}

/// All WebView2 COM callbacks fire on the Win32 UI thread, so events are queued
/// thread-locally and signaled via `EventLoopProxy<()>` without unsafe Send impls.
pub enum UiEvent {
    EnvironmentReady(Result<ICoreWebView2Environment, String>),
    ChromeReady {
        window_id: WindowId,
        handle: WebViewHandle,
    },
    OverlayReady {
        window_id: WindowId,
        handle: WebViewHandle,
    },
    TabReady {
        window_id: WindowId,
        tab_id: TabId,
        handle: WebViewHandle,
    },
    WebViewError {
        window_id: WindowId,
        role: WebViewRole,
        message: String,
    },
    Shortcut {
        window_id: WindowId,
        shortcut: Shortcut,
    },
    OverlayLostFocus {
        window_id: WindowId,
    },
    ChromeMessage {
        window_id: WindowId,
        raw: String,
    },
    OverlayMessage {
        window_id: WindowId,
        raw: String,
    },
    TabSourceChanged {
        window_id: WindowId,
        tab_id: TabId,
        url: String,
    },
    TabHistoryChanged {
        window_id: WindowId,
        tab_id: TabId,
        can_go_back: bool,
        can_go_forward: bool,
    },
    TabTitleChanged {
        window_id: WindowId,
        tab_id: TabId,
        title: String,
    },
    TabFaviconChanged {
        window_id: WindowId,
        tab_id: TabId,
        favicon_url: String,
    },
    TabAudioPlayingChanged {
        window_id: WindowId,
        tab_id: TabId,
        is_playing: bool,
    },
    TabMutedChanged {
        window_id: WindowId,
        tab_id: TabId,
        is_muted: bool,
    },
    TabFullScreenChanged {
        window_id: WindowId,
        tab_id: TabId,
        is_fullscreen: bool,
    },
    TabCertError {
        window_id: WindowId,
        tab_id: TabId,
    },
    TabPermissionRequested {
        window_id: WindowId,
        tab_id: TabId,
        origin: String,
        kind: String,
        args: ICoreWebView2PermissionRequestedEventArgs,
        deferral: ICoreWebView2Deferral,
    },
    TabNewWindowRequested {
        window_id: WindowId,
        opener_tab_id: TabId,
        uri: String,
        args: ICoreWebView2NewWindowRequestedEventArgs,
        deferral: ICoreWebView2Deferral,
    },
    TabWindowCloseRequested {
        window_id: WindowId,
        tab_id: TabId,
    },
    TabDownloadStarting {
        window_id: WindowId,
        tab_id: TabId,
        url: String,
        file_path: String,
        total_bytes: i64,
        operation: ICoreWebView2DownloadOperation,
    },
    DownloadProgress {
        window_id: WindowId,
        download_id: i64,
        received_bytes: i64,
        total_bytes: i64,
    },
    DownloadStateChanged {
        window_id: WindowId,
        download_id: i64,
        state: String,
    },
    BrowsingDataCleared {
        window_id: WindowId,
        success: bool,
    },
    PasswordsCleared {
        window_id: WindowId,
        success: bool,
    },
    TabNavigationStarting {
        window_id: WindowId,
        tab_id: TabId,
        url: String,
    },
    TabNavigationCompleted {
        window_id: WindowId,
        tab_id: TabId,
        cert_error: bool,
    },
    TabBlockedRequest {
        window_id: WindowId,
        tab_id: TabId,
    },
    TabCosmeticProbe {
        window_id: WindowId,
        tab_id: TabId,
        raw_json: String,
    },
    TabDocScriptRegistered {
        window_id: WindowId,
        tab_id: TabId,
        script_id: String,
    },
    TabSuspended {
        window_id: WindowId,
        tab_id: TabId,
        succeeded: bool,
    },
    NewTabMessage {
        window_id: WindowId,
        tab_id: TabId,
        raw_json: String,
    },
}

thread_local! {
    static PENDING_EVENTS: RefCell<VecDeque<UiEvent>> = const { RefCell::new(VecDeque::new()) };
}

fn push_event(proxy: &EventLoopProxy<()>, event: UiEvent) {
    PENDING_EVENTS.with(|q| q.borrow_mut().push_back(event));
    let _ = proxy.send_event(());
}

pub fn drain_events() -> Vec<UiEvent> {
    PENDING_EVENTS.with(|q| q.borrow_mut().drain(..).collect())
}

#[derive(Debug, Clone, Copy)]
pub enum WebViewRole {
    Chrome,
    Overlay,
    Tab(TabId),
}

#[derive(Clone)]
pub struct WebViewHandle {
    pub controller: ICoreWebView2Controller,
    pub webview: ICoreWebView2,
    pub child_hwnd: Option<HWND>,
}

impl WebViewHandle {
    pub fn set_bounds(&self, rect: RECT) {
        unsafe {
            let _ = self.controller.SetBounds(rect);
        }
    }

    pub fn set_visible(&self, visible: bool) {
        unsafe {
            let _ = self.controller.SetIsVisible(visible);
        }
    }

    pub fn bring_to_top(&self) {
        if let Some(hwnd) = self.child_hwnd {
            unsafe {
                let _ = SetWindowPos(
                    hwnd,
                    Some(HWND_TOP),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
        }
    }

    pub fn focus(&self) {
        unsafe {
            let _ = self
                .controller
                .MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
        }
    }

    pub fn close(&self) {
        unsafe {
            let _ = self.controller.Close();
        }
    }

    pub fn navigate(&self, url: &str) {
        let wide = HSTRING::from(url);
        unsafe {
            let _ = self.webview.Navigate(&wide);
        }
    }

    pub fn go_back(&self) {
        unsafe {
            let _ = self.webview.GoBack();
        }
    }

    pub fn go_forward(&self) {
        unsafe {
            let _ = self.webview.GoForward();
        }
    }

    pub fn reload(&self) {
        unsafe {
            let _ = self.webview.Reload();
        }
    }

    pub fn stop(&self) {
        unsafe {
            let _ = self.webview.Stop();
        }
    }

    pub fn zoom_factor(&self) -> f64 {
        let mut factor = 1.0f64;
        if unsafe { self.controller.ZoomFactor(&mut factor) }.is_ok() && factor.is_finite() {
            factor
        } else {
            1.0
        }
    }

    pub fn set_zoom_factor(&self, factor: f64) {
        let clamped = factor.clamp(0.25, 3.0);
        unsafe {
            let _ = self.controller.SetZoomFactor(clamped);
        }
    }

    pub fn show_print_ui(&self) {
        if let Ok(wv16) = self.webview.cast::<ICoreWebView2_16>() {
            if unsafe { wv16.ShowPrintUI(COREWEBVIEW2_PRINT_DIALOG_KIND_BROWSER) }.is_ok() {
                return;
            }
        }
        self.execute_script("window.print();");
    }

    pub fn set_muted(&self, muted: bool) {
        if let Ok(wv8) = self.webview.cast::<ICoreWebView2_8>() {
            unsafe {
                let _ = wv8.SetIsMuted(muted);
            }
        }
    }

    pub fn try_suspend(
        &self,
        window_id: WindowId,
        tab_id: TabId,
        proxy: EventLoopProxy<()>,
    ) {
        // WebView2 requires the controller to be hidden before TrySuspend succeeds.
        self.set_visible(false);
        let Ok(wv3) = self.webview.cast::<ICoreWebView2_3>() else {
            push_event(
                &proxy,
                UiEvent::TabSuspended {
                    window_id,
                    tab_id,
                    succeeded: false,
                },
            );
            return;
        };
        let cb_proxy = proxy.clone();
        let handler = TrySuspendCompletedHandler::create(Box::new(move |hr, succeeded| {
            push_event(
                &cb_proxy,
                UiEvent::TabSuspended {
                    window_id,
                    tab_id,
                    succeeded: hr.is_ok() && succeeded,
                },
            );
            Ok(())
        }));
        if unsafe { wv3.TrySuspend(&handler) }.is_err() {
            push_event(
                &proxy,
                UiEvent::TabSuspended {
                    window_id,
                    tab_id,
                    succeeded: false,
                },
            );
        }
    }

    pub fn resume(&self) {
        if let Ok(wv3) = self.webview.cast::<ICoreWebView2_3>() {
            unsafe {
                let _ = wv3.Resume();
            }
        }
    }

    pub fn set_preferred_color_scheme(&self, theme: &str) {
        let Ok(wv13) = self.webview.cast::<ICoreWebView2_13>() else {
            return;
        };
        let Ok(profile) = (unsafe { wv13.Profile() }) else {
            return;
        };
        let scheme = match theme {
            "dark" => COREWEBVIEW2_PREFERRED_COLOR_SCHEME_DARK,
            "light" => COREWEBVIEW2_PREFERRED_COLOR_SCHEME_LIGHT,
            _ => COREWEBVIEW2_PREFERRED_COLOR_SCHEME_AUTO,
        };
        unsafe {
            let _ = profile.SetPreferredColorScheme(scheme);
        }
    }

    pub fn post_json<T: Serialize>(&self, value: &T) {
        if let Ok(json) = serde_json::to_string(value) {
            self.post_raw_json(&json);
        }
    }

    pub fn post_raw_json(&self, json: &str) {
        let wide = HSTRING::from(json);
        unsafe {
            let _ = self.webview.PostWebMessageAsJson(&wide);
        }
    }

    pub fn remove_document_script(&self, id: &str) {
        let wide = HSTRING::from(id);
        unsafe {
            let _ = self.webview.RemoveScriptToExecuteOnDocumentCreated(&wide);
        }
    }

    pub fn replace_document_script(
        &self,
        window_id: WindowId,
        tab_id: TabId,
        old_id: Option<&str>,
        js: &str,
        proxy: EventLoopProxy<()>,
    ) {
        if let Some(old) = old_id {
            self.remove_document_script(old);
        }
        let wide = HSTRING::from(js);
        let handler = AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(
            move |hr, script_id| {
                if hr.is_ok() && !script_id.is_empty() {
                    push_event(
                        &proxy,
                        UiEvent::TabDocScriptRegistered {
                            window_id,
                            tab_id,
                            script_id,
                        },
                    );
                }
                Ok(())
            },
        ));
        unsafe {
            let _ = self
                .webview
                .AddScriptToExecuteOnDocumentCreated(&wide, &handler);
        }
    }

    pub fn execute_script(&self, js: &str) {
        if js.is_empty() {
            return;
        }
        let wide = HSTRING::from(js);
        unsafe {
            let _ = self.webview.ExecuteScript(&wide, None);
        }
    }

    pub fn inject_cosmetic_css(&self, css: &str) {
        if css.is_empty() {
            return;
        }
        let Ok(css_json) = serde_json::to_string(css) else {
            return;
        };
        let script = format!(
            "(function(){{const r=document.head||document.documentElement;if(!r)return;let s=document.getElementById('__lb_cosmetic_dyn');if(!s){{s=document.createElement('style');s.id='__lb_cosmetic_dyn';r.appendChild(s);}}s.textContent+='\\n'+{css_json};}})();"
        );
        let wide = HSTRING::from(script);
        unsafe {
            let _ = self.webview.ExecuteScript(&wide, None);
        }
    }
}

pub fn attach_download_listeners(
    window_id: WindowId,
    download_id: i64,
    op: &ICoreWebView2DownloadOperation,
    proxy: EventLoopProxy<()>,
) {
    let mut token = 0i64;
    {
        let proxy = proxy.clone();
        let handler = BytesReceivedChangedEventHandler::create(Box::new(move |sender, _args| {
            if let Some(op) = sender {
                let mut received = 0i64;
                let mut total = -1i64;
                let _ = unsafe { op.BytesReceived(&mut received) };
                let _ = unsafe { op.TotalBytesToReceive(&mut total) };
                push_event(
                    &proxy,
                    UiEvent::DownloadProgress {
                        window_id,
                        download_id,
                        received_bytes: received,
                        total_bytes: total,
                    },
                );
            }
            Ok(())
        }));
        unsafe {
            let _ = op.add_BytesReceivedChanged(&handler, &mut token);
        }
    }

    {
        let handler = StateChangedEventHandler::create(Box::new(move |sender, _args| {
            if let Some(op) = sender {
                let mut state = COREWEBVIEW2_DOWNLOAD_STATE::default();
                if unsafe { op.State(&mut state) }.is_ok() {
                    let state_str = if state == COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED {
                        "completed"
                    } else if state == COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED {
                        "interrupted"
                    } else if state == COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS {
                        "in_progress"
                    } else {
                        "interrupted"
                    };
                    push_event(
                        &proxy,
                        UiEvent::DownloadStateChanged {
                            window_id,
                            download_id,
                            state: state_str.to_string(),
                        },
                    );
                }
            }
            Ok(())
        }));
        unsafe {
            let _ = op.add_StateChanged(&handler, &mut token);
        }
    }
}

pub fn clear_browsing_data(
    window_id: WindowId,
    webview: &ICoreWebView2,
    start_ts: Option<i64>,
    end_ts: Option<i64>,
    proxy: EventLoopProxy<()>,
) {
    let Ok(wv13) = webview.cast::<ICoreWebView2_13>() else {
        push_event(
            &proxy,
            UiEvent::BrowsingDataCleared {
                window_id,
                success: false,
            },
        );
        return;
    };
    let Ok(profile) = (unsafe { wv13.Profile() }) else {
        push_event(
            &proxy,
            UiEvent::BrowsingDataCleared {
                window_id,
                success: false,
            },
        );
        return;
    };
    let Ok(profile2) = profile.cast::<ICoreWebView2Profile2>() else {
        push_event(
            &proxy,
            UiEvent::BrowsingDataCleared {
                window_id,
                success: false,
            },
        );
        return;
    };

    let kinds = COREWEBVIEW2_BROWSING_DATA_KINDS(
        COREWEBVIEW2_BROWSING_DATA_KINDS_COOKIES.0
            | COREWEBVIEW2_BROWSING_DATA_KINDS_DISK_CACHE.0
            | COREWEBVIEW2_BROWSING_DATA_KINDS_CACHE_STORAGE.0,
    );

    let cb_proxy = proxy.clone();
    let handler = ClearBrowsingDataCompletedHandler::create(Box::new(move |hr| {
        push_event(
            &cb_proxy,
            UiEvent::BrowsingDataCleared {
                window_id,
                success: hr.is_ok(),
            },
        );
        Ok(())
    }));

    let res = match (start_ts, end_ts) {
        (None, None) => unsafe { profile2.ClearBrowsingData(kinds, &handler) },
        (s, e) => {
            let start_f64 = s.unwrap_or(0) as f64;
            let end_f64 = e.unwrap_or(i64::MAX / 2) as f64;
            unsafe { profile2.ClearBrowsingDataInTimeRange(kinds, start_f64, end_f64, &handler) }
        }
    };
    if res.is_err() {
        push_event(
            &proxy,
            UiEvent::BrowsingDataCleared {
                window_id,
                success: false,
            },
        );
    }
}

pub fn clear_saved_passwords(
    window_id: WindowId,
    webview: &ICoreWebView2,
    proxy: EventLoopProxy<()>,
) {
    let Ok(wv13) = webview.cast::<ICoreWebView2_13>() else {
        push_event(
            &proxy,
            UiEvent::PasswordsCleared {
                window_id,
                success: false,
            },
        );
        return;
    };
    let Ok(profile) = (unsafe { wv13.Profile() }) else {
        push_event(
            &proxy,
            UiEvent::PasswordsCleared {
                window_id,
                success: false,
            },
        );
        return;
    };
    let Ok(profile2) = profile.cast::<ICoreWebView2Profile2>() else {
        push_event(
            &proxy,
            UiEvent::PasswordsCleared {
                window_id,
                success: false,
            },
        );
        return;
    };

    let cb_proxy = proxy.clone();
    let handler = ClearBrowsingDataCompletedHandler::create(Box::new(move |hr| {
        push_event(
            &cb_proxy,
            UiEvent::PasswordsCleared {
                window_id,
                success: hr.is_ok(),
            },
        );
        Ok(())
    }));

    if unsafe {
        profile2.ClearBrowsingData(COREWEBVIEW2_BROWSING_DATA_KINDS_PASSWORD_AUTOSAVE, &handler)
    }
    .is_err()
    {
        push_event(
            &proxy,
            UiEvent::PasswordsCleared {
                window_id,
                success: false,
            },
        );
    }
}

pub fn open_downloaded_file(path: &str) {
    if !Path::new(path).is_file() {
        return;
    }
    let wide = HSTRING::from(path);
    unsafe {
        ShellExecuteW(None, w!("open"), &wide, None, None, SW_SHOWNORMAL);
    }
}

pub fn show_file_in_folder(path: &str) {
    let p = Path::new(path);
    if p.exists() {
        let _ = Command::new("explorer.exe")
            .arg(format!("/select,{path}"))
            .spawn();
    } else if let Some(parent) = p.parent() {
        if parent.is_dir() {
            let _ = Command::new("explorer.exe").arg(parent).spawn();
        }
    }
}

pub fn pick_wallpaper_image(owner_hwnd: HWND) -> Option<PathBuf> {
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let _ = dialog.SetTitle(w!("Choose Wallpaper Image"));
        let _ = dialog.SetOptions(FOS_FILEMUSTEXIST | FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR);
        let filter = [COMDLG_FILTERSPEC {
            pszName: w!("Image Files (*.png;*.jpg;*.jpeg;*.webp)"),
            pszSpec: w!("*.png;*.jpg;*.jpeg;*.webp"),
        }];
        let _ = dialog.SetFileTypes(&filter);
        dialog.Show(Some(owner_hwnd)).ok()?;
        let item = dialog.GetResult().ok()?;
        let pwstr = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path_str = take_pwstr(pwstr);
        if path_str.is_empty() {
            None
        } else {
            Some(PathBuf::from(path_str))
        }
    }
}

// ---- Windows Default Browser Registration (HKCU, no elevation required) ----

fn reg_set_sz(subkey: &str, value_name: Option<&str>, data: &str) -> Result<(), String> {
    let subkey_w = HSTRING::from(subkey);
    let mut hkey = HKEY::default();
    let open_err = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            &subkey_w,
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut hkey,
            None,
        )
    };
    if open_err.is_err() {
        return Err(format!("RegCreateKeyExW({subkey}) failed: {open_err:?}"));
    }

    let utf16: Vec<u16> = data.encode_utf16().chain(std::iter::once(0)).collect();
    let bytes: &[u8] =
        unsafe { std::slice::from_raw_parts(utf16.as_ptr().cast::<u8>(), utf16.len() * 2) };
    let val_w = value_name.map(HSTRING::from);
    let set_err = unsafe {
        RegSetValueExW(
            hkey,
            val_w.as_ref().map_or(PCWSTR::null(), |s| PCWSTR(s.as_ptr())),
            None,
            REG_SZ,
            Some(bytes),
        )
    };
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    if set_err.is_err() {
        return Err(format!("RegSetValueExW({subkey}) failed: {set_err:?}"));
    }
    Ok(())
}

pub fn register_default_browser_hkcu() -> Result<(), String> {
    let exe = std::env::current_exe()
        .map_err(|e| format!("Could not resolve executable path: {e}"))?;
    let exe_str = exe.to_string_lossy();
    let open_cmd = format!("\"{exe_str}\" \"%1\"");
    let icon = format!("{exe_str},0");

    reg_set_sz(r"Software\Classes\LightBrowserURL", None, "Light Browser URL")?;
    reg_set_sz(r"Software\Classes\LightBrowserURL", Some("URL Protocol"), "")?;
    reg_set_sz(r"Software\Classes\LightBrowserURL\DefaultIcon", None, &icon)?;
    reg_set_sz(r"Software\Classes\LightBrowserURL\shell\open\command", None, &open_cmd)?;

    reg_set_sz(
        r"Software\Clients\StartMenuInternet\LightBrowser",
        None,
        "Light Browser",
    )?;
    reg_set_sz(
        r"Software\Clients\StartMenuInternet\LightBrowser\Capabilities",
        Some("ApplicationName"),
        "Light Browser",
    )?;
    reg_set_sz(
        r"Software\Clients\StartMenuInternet\LightBrowser\Capabilities",
        Some("ApplicationDescription"),
        "Fast, lightweight Windows desktop browser",
    )?;
    reg_set_sz(
        r"Software\Clients\StartMenuInternet\LightBrowser\Capabilities\URLAssociations",
        Some("http"),
        "LightBrowserURL",
    )?;
    reg_set_sz(
        r"Software\Clients\StartMenuInternet\LightBrowser\Capabilities\URLAssociations",
        Some("https"),
        "LightBrowserURL",
    )?;
    reg_set_sz(
        r"Software\Clients\StartMenuInternet\LightBrowser\Capabilities\FileAssociations",
        Some(".htm"),
        "LightBrowserURL",
    )?;
    reg_set_sz(
        r"Software\Clients\StartMenuInternet\LightBrowser\Capabilities\FileAssociations",
        Some(".html"),
        "LightBrowserURL",
    )?;
    reg_set_sz(
        r"Software\Clients\StartMenuInternet\LightBrowser\shell\open\command",
        None,
        &open_cmd,
    )?;
    reg_set_sz(
        r"Software\RegisteredApplications",
        Some("LightBrowser"),
        r"Software\Clients\StartMenuInternet\LightBrowser\Capabilities",
    )?;
    Ok(())
}

pub fn is_registered_with_windows() -> bool {
    let subkey = w!(r"Software\RegisteredApplications");
    let val = w!("LightBrowser");
    let mut size = 0u32;
    let err = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey,
            val,
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut size),
        )
    };
    err.is_ok() && size > 0
}

pub fn open_windows_default_apps_settings() -> Result<(), String> {
    let inst = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            w!("ms-settings:defaultapps"),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
    if (inst.0 as isize) > 32 {
        Ok(())
    } else {
        Err(format!(
            "Failed to open Windows Default Apps (code {})",
            inst.0 as isize
        ))
    }
}

// ---- Single-Instance Link Handoff (Win32 Named Pipe) ----

static EXTERNAL_URLS: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());

pub fn drain_external_urls() -> Vec<String> {
    EXTERNAL_URLS
        .lock()
        .map(|mut q| q.drain(..).collect())
        .unwrap_or_default()
}

pub fn extract_cli_url<I: Iterator<Item = String>>(args: I) -> Option<String> {
    for arg in args {
        let trimmed = arg.trim();
        if trimmed.is_empty() || trimmed.starts_with('-') {
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("http://") || lower.starts_with("https://") {
            if let Ok(parsed) = Url::parse(trimmed) {
                return Some(parsed.to_string());
            }
        }
        let path = Path::new(trimmed);
        if path.is_file() {
            if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
                if ext.eq_ignore_ascii_case("html") || ext.eq_ignore_ascii_case("htm") {
                    if let Ok(file_url) = Url::from_file_path(path) {
                        return Some(file_url.to_string());
                    }
                }
            }
        }
    }
    None
}

pub fn try_forward_to_running_instance(url: Option<&str>) -> bool {
    let Ok(mut pipe) = std::fs::OpenOptions::new()
        .write(true)
        .open(SINGLE_INSTANCE_PIPE)
    else {
        return false;
    };
    let payload = url.unwrap_or(FOCUS_ONLY_TOKEN);
    let _ = pipe.write_all(payload.as_bytes());
    let _ = pipe.flush();
    true
}

pub fn start_single_instance_listener(proxy: EventLoopProxy<()>) {
    let _ = thread::Builder::new()
        .name("single-instance-pipe".to_string())
        .spawn(move || {
            let pipe_name = HSTRING::from(SINGLE_INSTANCE_PIPE);
            loop {
                let handle = unsafe {
                    CreateNamedPipeW(
                        &pipe_name,
                        PIPE_ACCESS_INBOUND,
                        PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                        4,
                        4096,
                        4096,
                        0,
                        None,
                    )
                };
                if handle.is_invalid() {
                    thread::sleep(std::time::Duration::from_millis(500));
                    continue;
                }

                let connected = match unsafe { ConnectNamedPipe(handle, None) } {
                    Ok(()) => true,
                    Err(e) => e.code() == ERROR_PIPE_CONNECTED.to_hresult(),
                };

                if connected {
                    let mut buf = [0u8; 4096];
                    let mut read = 0u32;
                    if unsafe { ReadFile(handle, Some(&mut buf), Some(&mut read), None) }.is_ok()
                        && read > 0
                    {
                        if let Ok(msg) = std::str::from_utf8(&buf[..read as usize]) {
                            let trimmed = msg.trim();
                            let valid = trimmed == FOCUS_ONLY_TOKEN
                                || trimmed.starts_with("http://")
                                || trimmed.starts_with("https://")
                                || trimmed.starts_with("file://");
                            if valid {
                                if let Ok(mut q) = EXTERNAL_URLS.lock() {
                                    q.push_back(trimmed.to_string());
                                }
                                let _ = proxy.send_event(());
                            }
                        }
                    }
                    unsafe {
                        let _ = DisconnectNamedPipe(handle);
                    }
                }
                unsafe {
                    let _ = CloseHandle(handle);
                }
            }
        });
}

struct DirectChildSearch {
    parent: HWND,
    children: Vec<isize>,
}

unsafe extern "system" fn enum_direct_child_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let state = &mut *(lparam.0 as *mut DirectChildSearch);
    if GetParent(hwnd).ok() == Some(state.parent) {
        state.children.push(hwnd.0 as isize);
    }
    BOOL(1)
}

fn list_child_hwnds(parent: HWND) -> Vec<isize> {
    let mut state = DirectChildSearch {
        parent,
        children: Vec::new(),
    };
    unsafe {
        let _ = EnumChildWindows(
            Some(parent),
            Some(enum_direct_child_proc),
            LPARAM(&mut state as *mut DirectChildSearch as isize),
        );
    }
    state.children
}

fn find_new_child_hwnd(parent: HWND, before: &HashSet<isize>) -> Option<HWND> {
    list_child_hwnds(parent)
        .into_iter()
        .find(|id| !before.contains(id))
        .map(|id| HWND(id as *mut std::ffi::c_void))
}

pub fn is_webview2_runtime_available() -> bool {
    let mut version_raw = PWSTR::null();
    if unsafe { GetAvailableCoreWebView2BrowserVersionString(PCWSTR::null(), &mut version_raw) }
        .is_ok()
    {
        let version = take_pwstr(version_raw);
        !version.trim().is_empty()
    } else {
        false
    }
}

pub fn show_missing_webview2_dialog() {
    let choice = unsafe {
        MessageBoxW(
            None,
            w!(
                "Light Browser requires Microsoft Edge WebView2 Runtime, which was not found on this PC.\n\n\
                 Click Yes to open the official Microsoft WebView2 download page and install the Evergreen Standalone Installer, then reopen Light Browser."
            ),
            w!("Light Browser — WebView2 Runtime Required"),
            MB_ICONERROR | MB_YESNO,
        )
    };
    if choice == IDYES {
        unsafe {
            ShellExecuteW(
                None,
                w!("open"),
                w!("https://developer.microsoft.com/en-us/microsoft-edge/webview2/#download-section"),
                None,
                None,
                SW_SHOWNORMAL,
            );
        }
    }
}

pub fn apply_embedded_window_icon(hwnd: HWND) {
    let Ok(hmod) = (unsafe { GetModuleHandleW(None) }) else {
        return;
    };
    let hinst = Some(HINSTANCE(hmod.0));
    let res_id = PCWSTR::from_raw(std::ptr::without_provenance(1));
    unsafe {
        if let Ok(big) = LoadImageW(hinst, res_id, IMAGE_ICON, 32, 32, LR_SHARED) {
            let _ = SendMessageW(
                hwnd,
                WM_SETICON,
                Some(WPARAM(ICON_BIG as usize)),
                Some(LPARAM(big.0 as isize)),
            );
        }
        if let Ok(small) = LoadImageW(hinst, res_id, IMAGE_ICON, 16, 16, LR_SHARED) {
            let _ = SendMessageW(
                hwnd,
                WM_SETICON,
                Some(WPARAM(ICON_SMALL as usize)),
                Some(LPARAM(small.0 as isize)),
            );
        }
    }
}

pub fn create_shared_environment(user_data_dir: &Path, proxy: EventLoopProxy<()>) {
    let data_dir_wide = HSTRING::from(user_data_dir.to_string_lossy().as_ref());
    let cb_proxy = proxy.clone();
    let handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
        move |error_code, env| {
            let result = error_code
                .map_err(|e| format!("WebView2 environment creation failed: {e}"))
                .and_then(|()| env.ok_or_else(|| "WebView2 environment was null".to_string()));
            push_event(&cb_proxy, UiEvent::EnvironmentReady(result));
            Ok(())
        },
    ));

    let res =
        unsafe { CreateCoreWebView2EnvironmentWithOptions(None, &data_dir_wide, None, &handler) };
    if let Err(e) = res {
        push_event(
            &proxy,
            UiEvent::EnvironmentReady(Err(format!(
                "CreateCoreWebView2EnvironmentWithOptions failed: {e}"
            ))),
        );
    }
}

#[allow(clippy::too_many_arguments)]
pub fn create_controller(
    env: &ICoreWebView2Environment,
    window_id: WindowId,
    parent_hwnd: HWND,
    profile_name: &str,
    in_private: bool,
    role: WebViewRole,
    ui_dir: PathBuf,
    wallpapers_dir: PathBuf,
    adblocker: Arc<AdBlocker>,
    proxy: EventLoopProxy<()>,
) {
    let env10 = match env.cast::<ICoreWebView2Environment10>() {
        Ok(e) => e,
        Err(e) => {
            push_event(
                &proxy,
                UiEvent::WebViewError {
                    window_id,
                    role,
                    message: format!("ICoreWebView2Environment10 unavailable: {e}"),
                },
            );
            return;
        }
    };

    let options = match unsafe { env10.CreateCoreWebView2ControllerOptions() } {
        Ok(o) => o,
        Err(e) => {
            push_event(
                &proxy,
                UiEvent::WebViewError {
                    window_id,
                    role,
                    message: format!("CreateCoreWebView2ControllerOptions failed: {e}"),
                },
            );
            return;
        }
    };

    let profile_wide = HSTRING::from(profile_name);
    if let Err(e) = unsafe { options.SetProfileName(&profile_wide) } {
        push_event(
            &proxy,
            UiEvent::WebViewError {
                window_id,
                role,
                message: format!("SetProfileName failed: {e}"),
            },
        );
        return;
    }
    if let Err(e) = unsafe { options.SetIsInPrivateModeEnabled(in_private) } {
        push_event(
            &proxy,
            UiEvent::WebViewError {
                window_id,
                role,
                message: format!("SetIsInPrivateModeEnabled failed: {e}"),
            },
        );
        return;
    }

    let before_hwnds: HashSet<isize> = list_child_hwnds(parent_hwnd).into_iter().collect();
    let cb_proxy = proxy.clone();
    let env_clone = env.clone();

    let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
        move |error_code, controller| {
            if let Err(e) = error_code {
                push_event(
                    &cb_proxy,
                    UiEvent::WebViewError {
                        window_id,
                        role,
                        message: format!("Controller creation failed: {e}"),
                    },
                );
                return Ok(());
            }
            let Some(controller) = controller else {
                push_event(
                    &cb_proxy,
                    UiEvent::WebViewError {
                        window_id,
                        role,
                        message: "Controller returned null".to_string(),
                    },
                );
                return Ok(());
            };

            let webview = match unsafe { controller.CoreWebView2() } {
                Ok(w) => w,
                Err(e) => {
                    push_event(
                        &cb_proxy,
                        UiEvent::WebViewError {
                            window_id,
                            role,
                            message: format!("CoreWebView2() failed: {e}"),
                        },
                    );
                    return Ok(());
                }
            };

            let child_hwnd = find_new_child_hwnd(parent_hwnd, &before_hwnds);
            let handle = WebViewHandle {
                controller,
                webview,
                child_hwnd,
            };

            if let Err(e) = configure_role(
                window_id,
                &env_clone,
                &handle,
                role,
                in_private,
                &ui_dir,
                &wallpapers_dir,
                adblocker.clone(),
                &cb_proxy,
            ) {
                push_event(
                    &cb_proxy,
                    UiEvent::WebViewError {
                        window_id,
                        role,
                        message: format!("Role configuration failed: {e}"),
                    },
                );
                return Ok(());
            }

            let event = match role {
                WebViewRole::Chrome => UiEvent::ChromeReady { window_id, handle },
                WebViewRole::Overlay => UiEvent::OverlayReady { window_id, handle },
                WebViewRole::Tab(tab_id) => UiEvent::TabReady {
                    window_id,
                    tab_id,
                    handle,
                },
            };
            push_event(&cb_proxy, event);
            Ok(())
        },
    ));

    if let Err(e) = unsafe {
        env10.CreateCoreWebView2ControllerWithOptions(parent_hwnd, &options, &handler)
    } {
        push_event(
            &proxy,
            UiEvent::WebViewError {
                window_id,
                role,
                message: format!("CreateCoreWebView2ControllerWithOptions failed: {e}"),
            },
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn configure_role(
    window_id: WindowId,
    env: &ICoreWebView2Environment,
    handle: &WebViewHandle,
    role: WebViewRole,
    in_private: bool,
    ui_dir: &Path,
    wallpapers_dir: &Path,
    adblocker: Arc<AdBlocker>,
    proxy: &EventLoopProxy<()>,
) -> windows::core::Result<()> {
    hook_accelerator_keys(window_id, &handle.controller, proxy.clone())?;

    let settings = unsafe { handle.webview.Settings()? };

    match role {
        WebViewRole::Chrome => {
            unsafe {
                settings.SetAreHostObjectsAllowed(false)?;
                settings.SetAreDefaultContextMenusEnabled(false)?;
                settings.SetIsStatusBarEnabled(false)?;
                settings.SetIsZoomControlEnabled(false)?;
                settings.SetIsWebMessageEnabled(true)?;
            }
            map_virtual_host(&handle.webview, CHROME_VIRTUAL_HOST, ui_dir)?;
            hook_web_message(window_id, &handle.webview, proxy.clone(), true);
            handle.navigate(CHROME_UI_URL);
        }
        WebViewRole::Overlay => {
            unsafe {
                settings.SetAreHostObjectsAllowed(false)?;
                settings.SetAreDefaultContextMenusEnabled(false)?;
                settings.SetIsStatusBarEnabled(false)?;
                settings.SetIsZoomControlEnabled(false)?;
                settings.SetIsWebMessageEnabled(true)?;
            }
            let controller2: ICoreWebView2Controller2 = handle.controller.cast()?;
            unsafe {
                controller2.SetDefaultBackgroundColor(COREWEBVIEW2_COLOR {
                    A: 0,
                    R: 0,
                    G: 0,
                    B: 0,
                })?;
            }
            handle.set_visible(false);
            hook_overlay_lost_focus(window_id, &handle.controller, proxy.clone())?;
            map_virtual_host(&handle.webview, CHROME_VIRTUAL_HOST, ui_dir)?;
            hook_web_message(window_id, &handle.webview, proxy.clone(), false);
            handle.navigate(OVERLAY_UI_URL);
        }
        WebViewRole::Tab(tab_id) => {
            // Security boundary: host objects are strictly OFF; web messages are ONLY deserialized
            // as capped `{ classes, ids }` cosmetic probes and never invoke Rust commands.
            unsafe {
                settings.SetAreHostObjectsAllowed(false)?;
                settings.SetIsWebMessageEnabled(true)?;
                settings.SetIsBuiltInErrorPageEnabled(true)?;
            }
            // Enable WebView2 password saving for standard profiles, disabled in private mode.
            if let Ok(s4) = settings.cast::<ICoreWebView2Settings4>() {
                unsafe {
                    let _ = s4.SetIsPasswordAutosaveEnabled(!in_private);
                }
            }
            if let Ok(wv13) = handle.webview.cast::<ICoreWebView2_13>() {
                if let Ok(profile) = unsafe { wv13.Profile() } {
                    if let Ok(p6) = profile.cast::<ICoreWebView2Profile6>() {
                        unsafe {
                            let _ = p6.SetIsPasswordAutosaveEnabled(!in_private);
                        }
                    }
                }
            }
            let newtab_dir = ui_dir.join("newtab");
            let _ = std::fs::create_dir_all(wallpapers_dir);
            map_virtual_host_with_access(
                &handle.webview,
                NEWTAB_VIRTUAL_HOST,
                &newtab_dir,
                COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_ALLOW,
            )?;
            map_virtual_host_with_access(
                &handle.webview,
                WALLPAPERS_VIRTUAL_HOST,
                wallpapers_dir,
                COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_ALLOW,
            )?;
            map_virtual_host_with_access(
                &handle.webview,
                THEME_VIRTUAL_HOST,
                ui_dir,
                COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_ALLOW,
            )?;
            hook_tab_adblock(window_id, env, &handle.webview, tab_id, adblocker, proxy.clone())?;
            hook_tab_events(window_id, &handle.webview, tab_id, proxy.clone())?;
        }
    }

    Ok(())
}

fn hook_accelerator_keys(
    window_id: WindowId,
    controller: &ICoreWebView2Controller,
    proxy: EventLoopProxy<()>,
) -> windows::core::Result<()> {
    let handler = AcceleratorKeyPressedEventHandler::create(Box::new(move |_sender, args| {
        let Some(args) = args else {
            return Ok(());
        };
        let mut kind = COREWEBVIEW2_KEY_EVENT_KIND::default();
        unsafe { args.KeyEventKind(&mut kind)? };
        if kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
            && kind != COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN
        {
            return Ok(());
        }

        let mut vk = 0u32;
        unsafe { args.VirtualKey(&mut vk)? };
        let ctrl = unsafe { GetKeyState(i32::from(VK_CONTROL.0)) < 0 };
        let shift = unsafe { GetKeyState(i32::from(VK_SHIFT.0)) < 0 };
        let alt = unsafe { GetKeyState(i32::from(VK_MENU.0)) < 0 };

        if let Some(shortcut) = match_shortcut(vk, ctrl, shift, alt) {
            unsafe { args.SetHandled(true)? };
            push_event(
                &proxy,
                UiEvent::Shortcut {
                    window_id,
                    shortcut,
                },
            );
        }
        Ok(())
    }));

    let mut token = 0i64;
    unsafe { controller.add_AcceleratorKeyPressed(&handler, &mut token) }
}

fn hook_overlay_lost_focus(
    window_id: WindowId,
    controller: &ICoreWebView2Controller,
    proxy: EventLoopProxy<()>,
) -> windows::core::Result<()> {
    let handler = FocusChangedEventHandler::create(Box::new(move |_sender, _args| {
        push_event(&proxy, UiEvent::OverlayLostFocus { window_id });
        Ok(())
    }));
    let mut token = 0i64;
    unsafe { controller.add_LostFocus(&handler, &mut token) }
}

fn map_virtual_host(webview: &ICoreWebView2, host: &str, folder: &Path) -> windows::core::Result<()> {
    map_virtual_host_with_access(
        webview,
        host,
        folder,
        COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_DENY,
    )
}

fn map_virtual_host_with_access(
    webview: &ICoreWebView2,
    host: &str,
    folder: &Path,
    access_kind: COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND,
) -> windows::core::Result<()> {
    let wv3: ICoreWebView2_3 = webview.cast()?;
    let host_wide = HSTRING::from(host);
    let folder_wide = HSTRING::from(folder.to_string_lossy().as_ref());
    unsafe { wv3.SetVirtualHostNameToFolderMapping(&host_wide, &folder_wide, access_kind) }
}

fn hook_web_message(
    window_id: WindowId,
    webview: &ICoreWebView2,
    proxy: EventLoopProxy<()>,
    is_chrome: bool,
) {
    let handler = WebMessageReceivedEventHandler::create(Box::new(move |_sender, args| {
        if let Some(args) = args {
            let mut raw = PWSTR::null();
            if unsafe { args.WebMessageAsJson(&mut raw) }.is_ok() {
                let json = take_pwstr(raw);
                let ev = if is_chrome {
                    UiEvent::ChromeMessage {
                        window_id,
                        raw: json,
                    }
                } else {
                    UiEvent::OverlayMessage {
                        window_id,
                        raw: json,
                    }
                };
                push_event(&proxy, ev);
            }
        }
        Ok(())
    }));

    let mut token = 0i64;
    unsafe {
        let _ = webview.add_WebMessageReceived(&handler, &mut token);
    }
}

fn map_resource_context(ctx: COREWEBVIEW2_WEB_RESOURCE_CONTEXT) -> &'static str {
    if ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT {
        "document"
    } else if ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_STYLESHEET {
        "stylesheet"
    } else if ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_IMAGE {
        "image"
    } else if ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_MEDIA {
        "media"
    } else if ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FONT {
        "font"
    } else if ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT {
        "script"
    } else if ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_XML_HTTP_REQUEST {
        "xmlhttprequest"
    } else if ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_FETCH {
        "fetch"
    } else if ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_PING {
        "ping"
    } else if ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_WEBSOCKET {
        "websocket"
    } else if ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_EVENT_SOURCE {
        "eventsource"
    } else {
        "other"
    }
}

fn hook_tab_adblock(
    window_id: WindowId,
    env: &ICoreWebView2Environment,
    webview: &ICoreWebView2,
    tab_id: TabId,
    adblocker: Arc<AdBlocker>,
    proxy: EventLoopProxy<()>,
) -> windows::core::Result<()> {
    // Use ICoreWebView2_22 so Service Worker and Shared Worker requests are also filtered.
    if let Ok(wv22) = webview.cast::<ICoreWebView2_22>() {
        unsafe {
            wv22.AddWebResourceRequestedFilterWithRequestSourceKinds(
                w!("*"),
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
            )?;
        }
    } else {
        unsafe {
            webview.AddWebResourceRequestedFilter(w!("*"), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)?;
        }
    }

    let mut token = 0i64;
    {
        let env = env.clone();
        let proxy = proxy.clone();
        let handler = WebResourceRequestedEventHandler::create(Box::new(move |sender, args| {
            let Some(args) = args else {
                return Ok(());
            };
            let request = unsafe { args.Request()? };
            let mut uri_raw = PWSTR::null();
            if unsafe { request.Uri(&mut uri_raw) }.is_err() {
                return Ok(());
            }
            let request_url = take_pwstr(uri_raw);

            let mut ctx = COREWEBVIEW2_WEB_RESOURCE_CONTEXT::default();
            let _ = unsafe { args.ResourceContext(&mut ctx) };
            let resource_type = map_resource_context(ctx);

            let source_url = sender
                .and_then(|wv| {
                    let mut raw = PWSTR::null();
                    unsafe { wv.Source(&mut raw) }.ok().map(|()| take_pwstr(raw))
                })
                .unwrap_or_default();

            // Immediately bypass the ad blocker for internal virtual hosts; keep wallpapers scoped
            // exclusively to the internal New Tab origin so external sites cannot read them.
            if request_url.starts_with("https://wallpapers.lightbrowser.local/") {
                if source_url.starts_with("https://newtab.lightbrowser/") {
                    return Ok(());
                }
                if let Ok(response) = unsafe {
                    env.CreateWebResourceResponse(
                        None,
                        403,
                        w!("Forbidden"),
                        w!("Content-Type: text/plain\r\n"),
                    )
                } {
                    let _ = unsafe { args.SetResponse(&response) };
                }
                return Ok(());
            }
            if request_url.starts_with("https://theme.lightbrowser.local/") {
                if request_url == "https://theme.lightbrowser.local/theme.css"
                    && source_url.starts_with("https://newtab.lightbrowser/")
                {
                    return Ok(());
                }
                if let Ok(response) = unsafe {
                    env.CreateWebResourceResponse(
                        None,
                        403,
                        w!("Forbidden"),
                        w!("Content-Type: text/plain\r\n"),
                    )
                } {
                    let _ = unsafe { args.SetResponse(&response) };
                }
                return Ok(());
            }
            if request_url.starts_with("https://newtab.lightbrowser/")
                || request_url.starts_with("https://appassets.lightbrowser/")
            {
                return Ok(());
            }

            if adblocker.should_block_request(&request_url, &source_url, resource_type) {
                if let Ok(response) = unsafe {
                    env.CreateWebResourceResponse(
                        None,
                        200,
                        w!("OK"),
                        w!("Content-Type: text/plain\r\n"),
                    )
                } {
                    let _ = unsafe { args.SetResponse(&response) };
                    push_event(&proxy, UiEvent::TabBlockedRequest { window_id, tab_id });
                }
            }
            Ok(())
        }));
        unsafe { webview.add_WebResourceRequested(&handler, &mut token)? };
    }

    {
        // Security boundary: exact-source-gated IPC for bundled New Tab page; all external sites
        // may ONLY send strictly capped cosmetic class/ID probes and never invoke Rust commands.
        let handler = WebMessageReceivedEventHandler::create(Box::new(move |_sender, args| {
            if let Some(args) = args {
                let mut source_raw = PWSTR::null();
                let source = if unsafe { args.Source(&mut source_raw) }.is_ok() {
                    take_pwstr(source_raw)
                } else {
                    String::new()
                };
                let mut raw = PWSTR::null();
                if unsafe { args.WebMessageAsJson(&mut raw) }.is_ok() {
                    let raw_json = take_pwstr(raw);
                    if raw_json.len() <= MAX_COSMETIC_MSG_BYTES {
                        if source == crate::tabs::NEWTAB_URL {
                            push_event(
                                &proxy,
                                UiEvent::NewTabMessage {
                                    window_id,
                                    tab_id,
                                    raw_json,
                                },
                            );
                        } else {
                            push_event(
                                &proxy,
                                UiEvent::TabCosmeticProbe {
                                    window_id,
                                    tab_id,
                                    raw_json,
                                },
                            );
                        }
                    }
                }
            }
            Ok(())
        }));
        unsafe { webview.add_WebMessageReceived(&handler, &mut token)? };
    }

    Ok(())
}

fn hook_tab_events(
    window_id: WindowId,
    webview: &ICoreWebView2,
    tab_id: TabId,
    proxy: EventLoopProxy<()>,
) -> windows::core::Result<()> {
    let mut token = 0i64;

    {
        let proxy = proxy.clone();
        let handler = SourceChangedEventHandler::create(Box::new(move |sender, _args| {
            if let Some(wv) = sender {
                let mut raw = PWSTR::null();
                if unsafe { wv.Source(&mut raw) }.is_ok() {
                    let url = take_pwstr(raw);
                    push_event(
                        &proxy,
                        UiEvent::TabSourceChanged {
                            window_id,
                            tab_id,
                            url,
                        },
                    );
                }
            }
            Ok(())
        }));
        unsafe { webview.add_SourceChanged(&handler, &mut token)? };
    }

    {
        let proxy = proxy.clone();
        let handler = HistoryChangedEventHandler::create(Box::new(move |sender, _args| {
            if let Some(wv) = sender {
                let mut back = BOOL(0);
                let mut forward = BOOL(0);
                let _ = unsafe { wv.CanGoBack(&mut back) };
                let _ = unsafe { wv.CanGoForward(&mut forward) };
                push_event(
                    &proxy,
                    UiEvent::TabHistoryChanged {
                        window_id,
                        tab_id,
                        can_go_back: back.as_bool(),
                        can_go_forward: forward.as_bool(),
                    },
                );
            }
            Ok(())
        }));
        unsafe { webview.add_HistoryChanged(&handler, &mut token)? };
    }

    {
        let proxy = proxy.clone();
        let handler = DocumentTitleChangedEventHandler::create(Box::new(move |sender, _args| {
            if let Some(wv) = sender {
                let mut raw = PWSTR::null();
                if unsafe { wv.DocumentTitle(&mut raw) }.is_ok() {
                    let title = take_pwstr(raw);
                    push_event(
                        &proxy,
                        UiEvent::TabTitleChanged {
                            window_id,
                            tab_id,
                            title,
                        },
                    );
                }
            }
            Ok(())
        }));
        unsafe { webview.add_DocumentTitleChanged(&handler, &mut token)? };
    }

    {
        let proxy = proxy.clone();
        let handler = NavigationStartingEventHandler::create(Box::new(move |_sender, args| {
            if let Some(args) = args {
                let mut raw = PWSTR::null();
                let url = if unsafe { args.Uri(&mut raw) }.is_ok() {
                    take_pwstr(raw)
                } else {
                    String::new()
                };
                push_event(
                    &proxy,
                    UiEvent::TabNavigationStarting {
                        window_id,
                        tab_id,
                        url,
                    },
                );
            }
            Ok(())
        }));
        unsafe { webview.add_NavigationStarting(&handler, &mut token)? };
    }

    {
        let proxy = proxy.clone();
        let handler = NavigationCompletedEventHandler::create(Box::new(move |_sender, args| {
            let mut cert_error = false;
            if let Some(args) = args {
                let mut status = COREWEBVIEW2_WEB_ERROR_STATUS::default();
                if unsafe { args.WebErrorStatus(&mut status) }.is_ok() {
                    cert_error = is_cert_web_error(status);
                }
            }
            push_event(
                &proxy,
                UiEvent::TabNavigationCompleted {
                    window_id,
                    tab_id,
                    cert_error,
                },
            );
            Ok(())
        }));
        unsafe { webview.add_NavigationCompleted(&handler, &mut token)? };
    }

    {
        let proxy = proxy.clone();
        let handler = PermissionRequestedEventHandler::create(Box::new(move |_sender, args| {
            if let Some(args) = args {
                let mut kind = COREWEBVIEW2_PERMISSION_KIND::default();
                if unsafe { args.PermissionKind(&mut kind) }.is_ok() {
                    let kind_str = if kind == COREWEBVIEW2_PERMISSION_KIND_CAMERA {
                        Some("camera")
                    } else if kind == COREWEBVIEW2_PERMISSION_KIND_MICROPHONE {
                        Some("microphone")
                    } else if kind == COREWEBVIEW2_PERMISSION_KIND_GEOLOCATION {
                        Some("location")
                    } else if kind == COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS {
                        Some("notifications")
                    } else {
                        None
                    };

                    if let Some(kind_name) = kind_str {
                        let mut raw = PWSTR::null();
                        let uri = if unsafe { args.Uri(&mut raw) }.is_ok() {
                            take_pwstr(raw)
                        } else {
                            String::new()
                        };
                        let origin = extract_origin(&uri);
                        let deferral = unsafe { args.GetDeferral()? };
                        push_event(
                            &proxy,
                            UiEvent::TabPermissionRequested {
                                window_id,
                                tab_id,
                                origin,
                                kind: kind_name.to_string(),
                                args,
                                deferral,
                            },
                        );
                    }
                }
            }
            Ok(())
        }));
        unsafe { webview.add_PermissionRequested(&handler, &mut token)? };
    }

    {
        let proxy = proxy.clone();
        let handler = NewWindowRequestedEventHandler::create(Box::new(move |_sender, args| {
            if let Some(args) = args {
                let mut raw = PWSTR::null();
                let uri = if unsafe { args.Uri(&mut raw) }.is_ok() {
                    take_pwstr(raw)
                } else {
                    String::new()
                };
                let deferral = unsafe { args.GetDeferral()? };
                unsafe { args.SetHandled(true)? };
                push_event(
                    &proxy,
                    UiEvent::TabNewWindowRequested {
                        window_id,
                        opener_tab_id: tab_id,
                        uri,
                        args,
                        deferral,
                    },
                );
            }
            Ok(())
        }));
        unsafe { webview.add_NewWindowRequested(&handler, &mut token)? };
    }

    {
        let proxy = proxy.clone();
        let handler = WindowCloseRequestedEventHandler::create(Box::new(move |_sender, _args| {
            push_event(
                &proxy,
                UiEvent::TabWindowCloseRequested { window_id, tab_id },
            );
            Ok(())
        }));
        unsafe { webview.add_WindowCloseRequested(&handler, &mut token)? };
    }

    {
        let proxy = proxy.clone();
        let handler =
            ContainsFullScreenElementChangedEventHandler::create(Box::new(move |sender, _args| {
                if let Some(wv) = sender {
                    let mut fs = BOOL(0);
                    if unsafe { wv.ContainsFullScreenElement(&mut fs) }.is_ok() {
                        push_event(
                            &proxy,
                            UiEvent::TabFullScreenChanged {
                                window_id,
                                tab_id,
                                is_fullscreen: fs.as_bool(),
                            },
                        );
                    }
                }
                Ok(())
            }));
        unsafe { webview.add_ContainsFullScreenElementChanged(&handler, &mut token)? };
    }

    if let Ok(wv4) = webview.cast::<ICoreWebView2_4>() {
        let proxy = proxy.clone();
        let handler = DownloadStartingEventHandler::create(Box::new(move |_sender, args| {
            if let Some(args) = args {
                unsafe { args.SetHandled(true)? };
                let operation = unsafe { args.DownloadOperation()? };
                let mut path_raw = PWSTR::null();
                let file_path = if unsafe { args.ResultFilePath(&mut path_raw) }.is_ok() {
                    take_pwstr(path_raw)
                } else {
                    String::new()
                };
                let mut uri_raw = PWSTR::null();
                let url = if unsafe { operation.Uri(&mut uri_raw) }.is_ok() {
                    take_pwstr(uri_raw)
                } else {
                    String::new()
                };
                let mut total = -1i64;
                let _ = unsafe { operation.TotalBytesToReceive(&mut total) };

                push_event(
                    &proxy,
                    UiEvent::TabDownloadStarting {
                        window_id,
                        tab_id,
                        url,
                        file_path,
                        total_bytes: total,
                        operation,
                    },
                );
            }
            Ok(())
        }));
        unsafe { wv4.add_DownloadStarting(&handler, &mut token)? };
    }

    if let Ok(wv8) = webview.cast::<ICoreWebView2_8>() {
        {
            let proxy = proxy.clone();
            let handler =
                IsDocumentPlayingAudioChangedEventHandler::create(Box::new(move |sender, _args| {
                    if let Some(wv) = sender {
                        if let Ok(wv8) = wv.cast::<ICoreWebView2_8>() {
                            let mut playing = BOOL(0);
                            if unsafe { wv8.IsDocumentPlayingAudio(&mut playing) }.is_ok() {
                                push_event(
                                    &proxy,
                                    UiEvent::TabAudioPlayingChanged {
                                        window_id,
                                        tab_id,
                                        is_playing: playing.as_bool(),
                                    },
                                );
                            }
                        }
                    }
                    Ok(())
                }));
            unsafe { wv8.add_IsDocumentPlayingAudioChanged(&handler, &mut token)? };
        }

        {
            let proxy = proxy.clone();
            let handler = IsMutedChangedEventHandler::create(Box::new(move |sender, _args| {
                if let Some(wv) = sender {
                    if let Ok(wv8) = wv.cast::<ICoreWebView2_8>() {
                        let mut muted = BOOL(0);
                        if unsafe { wv8.IsMuted(&mut muted) }.is_ok() {
                            push_event(
                                &proxy,
                                UiEvent::TabMutedChanged {
                                    window_id,
                                    tab_id,
                                    is_muted: muted.as_bool(),
                                },
                            );
                        }
                    }
                }
                Ok(())
            }));
            unsafe { wv8.add_IsMutedChanged(&handler, &mut token)? };
        }
    }

    if let Ok(wv14) = webview.cast::<ICoreWebView2_14>() {
        let proxy = proxy.clone();
        let handler =
            ServerCertificateErrorDetectedEventHandler::create(Box::new(move |_sender, args| {
                if let Some(args) = args {
                    // Security rule: NEVER bypass certificate warnings; keep WebView2's built-in page.
                    unsafe {
                        let _ = args.SetAction(COREWEBVIEW2_SERVER_CERTIFICATE_ERROR_ACTION_DEFAULT);
                    }
                    push_event(&proxy, UiEvent::TabCertError { window_id, tab_id });
                }
                Ok(())
            }));
        unsafe { wv14.add_ServerCertificateErrorDetected(&handler, &mut token)? };
    }

    if let Ok(wv15) = webview.cast::<ICoreWebView2_15>() {
        let handler = FaviconChangedEventHandler::create(Box::new(move |sender, _args| {
            if let Some(wv) = sender {
                if let Ok(wv15) = wv.cast::<ICoreWebView2_15>() {
                    let mut raw = PWSTR::null();
                    if unsafe { wv15.FaviconUri(&mut raw) }.is_ok() {
                        let favicon_url = take_pwstr(raw);
                        push_event(
                            &proxy,
                            UiEvent::TabFaviconChanged {
                                window_id,
                                tab_id,
                                favicon_url,
                            },
                        );
                    }
                }
            }
            Ok(())
        }));
        unsafe { wv15.add_FaviconChanged(&handler, &mut token)? };
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_all_shortcuts() {
        assert_eq!(match_shortcut(0x54, true, false, false), Some(Shortcut::NewTab));
        assert_eq!(
            match_shortcut(0x54, true, true, false),
            Some(Shortcut::ReopenClosedTab)
        );
        assert_eq!(match_shortcut(0x57, true, false, false), Some(Shortcut::CloseTab));
        assert_eq!(match_shortcut(0x09, true, false, false), Some(Shortcut::NextTab));
        assert_eq!(match_shortcut(0x09, true, true, false), Some(Shortcut::PrevTab));
        for n in 1..=8u8 {
            assert_eq!(
                match_shortcut(0x30 + u32::from(n), true, false, false),
                Some(Shortcut::SelectTabSlot(n))
            );
        }
        assert_eq!(
            match_shortcut(0x39, true, false, false),
            Some(Shortcut::SelectLastTab)
        );
        assert_eq!(
            match_shortcut(0x4C, true, false, false),
            Some(Shortcut::FocusAddressBar)
        );
        assert_eq!(
            match_shortcut(0x44, true, false, false),
            Some(Shortcut::BookmarkPage)
        );
        assert_eq!(
            match_shortcut(0x48, true, false, false),
            Some(Shortcut::OpenHistory)
        );
        assert_eq!(
            match_shortcut(0x4A, true, false, false),
            Some(Shortcut::OpenDownloads)
        );
        assert_eq!(
            match_shortcut(0x4E, true, true, false),
            Some(Shortcut::NewPrivateWindow)
        );
        assert_eq!(
            match_shortcut(0x4F, true, true, false),
            Some(Shortcut::OpenBookmarks)
        );
        assert_eq!(match_shortcut(0x25, false, false, true), Some(Shortcut::Back));
        assert_eq!(match_shortcut(0x27, false, false, true), Some(Shortcut::Forward));
        assert_eq!(match_shortcut(0x74, false, false, false), Some(Shortcut::Refresh));
    }

    #[test]
    fn preserves_webview2_builtins_and_altgr() {
        assert_eq!(match_shortcut(0x46, true, false, false), None);
        assert_eq!(match_shortcut(0x50, true, false, false), None);
        assert_eq!(match_shortcut(0xBB, true, false, false), None);
        assert_eq!(match_shortcut(0x1B, false, false, false), None);
        assert_eq!(match_shortcut(0x54, true, false, true), None);
        assert_eq!(match_shortcut(0x74, true, false, false), None);
    }

    #[test]
    fn extracts_origins_safely() {
        assert_eq!(
            extract_origin("https://meet.example.com/room/123?x=1"),
            "https://meet.example.com"
        );
        assert_eq!(
            extract_origin("http://localhost:3000/test"),
            "http://localhost:3000"
        );
    }

    #[test]
    fn parses_cli_urls_safely() {
        assert_eq!(
            extract_cli_url(vec!["--flag".into(), "https://example.com/a".into()].into_iter())
                .as_deref(),
            Some("https://example.com/a")
        );
        assert_eq!(
            extract_cli_url(vec!["javascript:alert(1)".into()].into_iter()),
            None
        );
    }
}
