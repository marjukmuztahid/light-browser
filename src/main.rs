#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod adblock;
mod app;
mod db;
mod focus;
mod tabs;
mod webview;

use std::time::{Duration, Instant};

use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::WindowBuilder;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};

use crate::app::BrowserHub;
use crate::webview::{
    drain_events, drain_external_urls, extract_cli_url, is_webview2_runtime_available,
    show_missing_webview2_dialog, start_single_instance_listener, try_forward_to_running_instance,
};

fn main() {
    let initial_url = extract_cli_url(std::env::args().skip(1));
    if try_forward_to_running_instance(initial_url.as_deref()) {
        return;
    }

    if !is_webview2_runtime_available() {
        show_missing_webview2_dialog();
        return;
    }

    let com_hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let should_uninit = com_hr.is_ok();

    let event_loop = EventLoopBuilder::<()>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    start_single_instance_listener(proxy.clone());

    let window = WindowBuilder::new()
        .with_title("Light Browser")
        .with_inner_size(LogicalSize::new(1280.0, 800.0))
        .with_min_inner_size(LogicalSize::new(480.0, 360.0))
        .build(&event_loop)
        .expect("Failed to create main browser window");

    let mut hub = BrowserHub::new(window, proxy, initial_url);
    let mut next_tick = Instant::now() + Duration::from_secs(1);

    event_loop.run(move |event, target, control_flow| {
        let now = Instant::now();
        if now >= next_tick {
            next_tick = now + Duration::from_secs(1);
            hub.on_second_tick();
            hub.process_pending_actions(target);
            if hub.should_exit() {
                *control_flow = ControlFlow::Exit;
                return;
            }
        }
        *control_flow = ControlFlow::WaitUntil(next_tick);

        match event {
            Event::UserEvent(()) => {
                for ext_url in drain_external_urls() {
                    hub.open_external_url(ext_url);
                }
                for ui_event in drain_events() {
                    hub.handle_event(ui_event);
                }
                hub.process_pending_actions(target);
                if hub.should_exit() {
                    *control_flow = ControlFlow::Exit;
                }
            }
            Event::WindowEvent {
                window_id,
                event: WindowEvent::Resized(_),
                ..
            } => hub.on_resize(window_id),
            Event::WindowEvent {
                window_id,
                event: WindowEvent::ScaleFactorChanged { scale_factor, .. },
                ..
            } => hub.on_scale_factor_changed(window_id, scale_factor),
            Event::WindowEvent {
                window_id,
                event: WindowEvent::CloseRequested,
                ..
            } => {
                hub.close_window(window_id);
                if hub.is_empty() {
                    hub.shutdown();
                    *control_flow = ControlFlow::Exit;
                }
            }
            Event::LoopDestroyed => {
                hub.shutdown();
                if should_uninit {
                    unsafe { CoUninitialize() };
                }
            }
            _ => {}
        }
    });
}
