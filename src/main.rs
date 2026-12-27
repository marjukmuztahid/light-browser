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
use crate::webview::drain_events;

fn main() {
    let com_hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let should_uninit = com_hr.is_ok();

    let event_loop = EventLoopBuilder::<()>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let window = WindowBuilder::new()
        .with_title("Light Browser")
        .with_inner_size(LogicalSize::new(1280.0, 800.0))
        .with_min_inner_size(LogicalSize::new(480.0, 360.0))
        .build(&event_loop)
        .expect("Failed to create main browser window");

    let mut hub = BrowserHub::new(window, proxy);
    let mut next_tick = Instant::now() + Duration::from_secs(1);

    event_loop.run(move |event, target, control_flow| {
        let now = Instant::now();
        if now >= next_tick {
            next_tick = now + Duration::from_secs(1);
            hub.on_second_tick();
            hub.process_pending_actions(target);
        }
        *control_flow = ControlFlow::WaitUntil(next_tick);

        match event {
            Event::UserEvent(()) => {
                for ui_event in drain_events() {
                    hub.handle_event(ui_event);
                }
                hub.process_pending_actions(target);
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
