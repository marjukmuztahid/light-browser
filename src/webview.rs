use std::cell::RefCell;
use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};

use serde::Serialize;
use tao::event_loop::EventLoopProxy;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    CreateCoreWebView2EnvironmentWithOptions, ICoreWebView2, ICoreWebView2Controller,
    ICoreWebView2Controller2, ICoreWebView2Environment, ICoreWebView2Environment10,
    ICoreWebView2_3, COREWEBVIEW2_COLOR, COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_DENY,
};
use webview2_com::{
    take_pwstr, CreateCoreWebView2ControllerCompletedHandler,
    CreateCoreWebView2EnvironmentCompletedHandler, DocumentTitleChangedEventHandler,
    HistoryChangedEventHandler, NavigationCompletedEventHandler, NavigationStartingEventHandler,
    SourceChangedEventHandler, WebMessageReceivedEventHandler,
};
use windows::core::{Interface, BOOL, HSTRING, PWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, SetWindowPos, HWND_TOP, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
};

use crate::tabs::TabId;

pub const CHROME_UI_URL: &str = "https://appassets.lightbrowser/chrome.html";
pub const OVERLAY_UI_URL: &str = "https://appassets.lightbrowser/overlay.html";
const CHROME_VIRTUAL_HOST: &str = "appassets.lightbrowser";
const NEWTAB_VIRTUAL_HOST: &str = "newtab.lightbrowser";

/// All WebView2 COM callbacks fire on the Win32 UI thread, so events are queued
/// thread-locally and signaled via `EventLoopProxy<()>` without unsafe Send impls.
pub enum UiEvent {
    EnvironmentReady(Result<ICoreWebView2Environment, String>),
    ChromeReady(WebViewHandle),
    OverlayReady(WebViewHandle),
    TabReady {
        tab_id: TabId,
        handle: WebViewHandle,
    },
    WebViewError(String),
    ChromeMessage(String),
    OverlayMessage(String),
    TabSourceChanged {
        tab_id: TabId,
        url: String,
    },
    TabHistoryChanged {
        tab_id: TabId,
        can_go_back: bool,
        can_go_forward: bool,
    },
    TabTitleChanged {
        tab_id: TabId,
        title: String,
    },
    TabNavigationStarting {
        tab_id: TabId,
        url: String,
    },
    TabNavigationCompleted {
        tab_id: TabId,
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

    pub fn post_json<T: Serialize>(&self, value: &T) {
        if let Ok(json) = serde_json::to_string(value) {
            let wide = HSTRING::from(json);
            unsafe {
                let _ = self.webview.PostWebMessageAsJson(&wide);
            }
        }
    }
}

unsafe extern "system" fn enum_child_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let list = &mut *(lparam.0 as *mut Vec<isize>);
    list.push(hwnd.0 as isize);
    BOOL(1)
}

fn list_child_hwnds(parent: HWND) -> Vec<isize> {
    let mut hwnds: Vec<isize> = Vec::new();
    unsafe {
        let _ = EnumChildWindows(
            Some(parent),
            Some(enum_child_proc),
            LPARAM(&mut hwnds as *mut Vec<isize> as isize),
        );
    }
    hwnds
}

fn find_new_child_hwnd(parent: HWND, before: &HashSet<isize>) -> Option<HWND> {
    list_child_hwnds(parent)
        .into_iter()
        .find(|id| !before.contains(id))
        .map(|id| HWND(id as *mut std::ffi::c_void))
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

pub fn create_controller(
    env: &ICoreWebView2Environment,
    parent_hwnd: HWND,
    profile_name: &str,
    in_private: bool,
    role: WebViewRole,
    ui_dir: PathBuf,
    proxy: EventLoopProxy<()>,
) {
    let env10 = match env.cast::<ICoreWebView2Environment10>() {
        Ok(e) => e,
        Err(e) => {
            push_event(
                &proxy,
                UiEvent::WebViewError(format!("ICoreWebView2Environment10 unavailable: {e}")),
            );
            return;
        }
    };

    let options = match unsafe { env10.CreateCoreWebView2ControllerOptions() } {
        Ok(o) => o,
        Err(e) => {
            push_event(
                &proxy,
                UiEvent::WebViewError(format!("CreateCoreWebView2ControllerOptions failed: {e}")),
            );
            return;
        }
    };

    let profile_wide = HSTRING::from(profile_name);
    if let Err(e) = unsafe { options.SetProfileName(&profile_wide) } {
        push_event(
            &proxy,
            UiEvent::WebViewError(format!("SetProfileName failed: {e}")),
        );
        return;
    }
    if let Err(e) = unsafe { options.SetIsInPrivateModeEnabled(in_private) } {
        push_event(
            &proxy,
            UiEvent::WebViewError(format!("SetIsInPrivateModeEnabled failed: {e}")),
        );
        return;
    }

    let before_hwnds: HashSet<isize> = list_child_hwnds(parent_hwnd).into_iter().collect();
    let cb_proxy = proxy.clone();

    let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
        move |error_code, controller| {
            if let Err(e) = error_code {
                push_event(
                    &cb_proxy,
                    UiEvent::WebViewError(format!("Controller creation failed: {e}")),
                );
                return Ok(());
            }
            let Some(controller) = controller else {
                push_event(
                    &cb_proxy,
                    UiEvent::WebViewError("Controller returned null".to_string()),
                );
                return Ok(());
            };

            let webview = match unsafe { controller.CoreWebView2() } {
                Ok(w) => w,
                Err(e) => {
                    push_event(
                        &cb_proxy,
                        UiEvent::WebViewError(format!("CoreWebView2() failed: {e}")),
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

            if let Err(e) = configure_role(&handle, role, &ui_dir, &cb_proxy) {
                push_event(
                    &cb_proxy,
                    UiEvent::WebViewError(format!("Role configuration failed: {e}")),
                );
                return Ok(());
            }

            let event = match role {
                WebViewRole::Chrome => UiEvent::ChromeReady(handle),
                WebViewRole::Overlay => UiEvent::OverlayReady(handle),
                WebViewRole::Tab(tab_id) => UiEvent::TabReady { tab_id, handle },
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
            UiEvent::WebViewError(format!("CreateCoreWebView2ControllerWithOptions failed: {e}")),
        );
    }
}

fn configure_role(
    handle: &WebViewHandle,
    role: WebViewRole,
    ui_dir: &Path,
    proxy: &EventLoopProxy<()>,
) -> windows::core::Result<()> {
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
            hook_web_message(&handle.webview, proxy.clone(), true);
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
            map_virtual_host(&handle.webview, CHROME_VIRTUAL_HOST, ui_dir)?;
            hook_web_message(&handle.webview, proxy.clone(), false);
            handle.navigate(OVERLAY_UI_URL);
        }
        WebViewRole::Tab(tab_id) => {
            // Security boundary: content tabs cannot access host objects or post messages to Rust.
            unsafe {
                settings.SetAreHostObjectsAllowed(false)?;
                settings.SetIsWebMessageEnabled(false)?;
                settings.SetIsBuiltInErrorPageEnabled(true)?;
            }
            let newtab_dir = ui_dir.join("newtab");
            map_virtual_host(&handle.webview, NEWTAB_VIRTUAL_HOST, &newtab_dir)?;
            hook_tab_events(&handle.webview, tab_id, proxy.clone())?;
        }
    }

    Ok(())
}

fn map_virtual_host(webview: &ICoreWebView2, host: &str, folder: &Path) -> windows::core::Result<()> {
    let wv3: ICoreWebView2_3 = webview.cast()?;
    let host_wide = HSTRING::from(host);
    let folder_wide = HSTRING::from(folder.to_string_lossy().as_ref());
    unsafe {
        wv3.SetVirtualHostNameToFolderMapping(
            &host_wide,
            &folder_wide,
            COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_DENY,
        )
    }
}

fn hook_web_message(webview: &ICoreWebView2, proxy: EventLoopProxy<()>, is_chrome: bool) {
    let handler = WebMessageReceivedEventHandler::create(Box::new(move |_sender, args| {
        if let Some(args) = args {
            let mut raw = PWSTR::null();
            if unsafe { args.WebMessageAsJson(&mut raw) }.is_ok() {
                let json = take_pwstr(raw);
                let ev = if is_chrome {
                    UiEvent::ChromeMessage(json)
                } else {
                    UiEvent::OverlayMessage(json)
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

fn hook_tab_events(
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
                    push_event(&proxy, UiEvent::TabSourceChanged { tab_id, url });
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
                    push_event(&proxy, UiEvent::TabTitleChanged { tab_id, title });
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
                push_event(&proxy, UiEvent::TabNavigationStarting { tab_id, url });
            }
            Ok(())
        }));
        unsafe { webview.add_NavigationStarting(&handler, &mut token)? };
    }

    {
        let handler = NavigationCompletedEventHandler::create(Box::new(move |_sender, _args| {
            push_event(&proxy, UiEvent::TabNavigationCompleted { tab_id });
            Ok(())
        }));
        unsafe { webview.add_NavigationCompleted(&handler, &mut token)? };
    }

    Ok(())
}
