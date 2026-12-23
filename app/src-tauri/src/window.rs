//! The one window: created hidden, shown when its page is ready, and hidden
//! instead of closed while the tray can bring it back.

use std::{
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use tauri::{
    AppHandle, Emitter, Manager, Theme, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
    WindowEvent,
    webview::{Color, NewWindowResponse, PageLoadEvent},
};

use crate::tray;

const LABEL: &str = "main";

/// Tells the page to scan again.
const REFRESH: &str = "refresh";

/// The window appears after this long even if its page never reports back.
const SHOW_ANYWAY: Duration = Duration::from_secs(3);

/// A click on the tray icon takes the focus from the window just before it is
/// reported. A window that lost focus this recently was in front.
const JUST_NOW: Duration = Duration::from_millis(500);

/// The second half of a double click on the tray icon does not undo the first.
const DOUBLE_CLICK: Duration = Duration::from_millis(500);

#[derive(Default)]
struct WindowState {
    shown_once: AtomicBool,
    lost_focus: Mutex<Option<Instant>>,
    tray_click: Mutex<Option<Instant>>,
}

pub fn create(app: &AppHandle) -> tauri::Result<()> {
    app.manage(WindowState::default());

    let window = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::default())
        .title("Leftovers")
        .inner_size(880.0, 640.0)
        .min_inner_size(420.0, 480.0)
        .center()
        .visible(false)
        .on_navigation(is_own_page)
        .on_new_window(|_, _| NewWindowResponse::Deny)
        .on_page_load(|window, page| {
            if page.event() == PageLoadEvent::Finished {
                show_first_time(window.app_handle());
            }
        })
        .build()?;

    let theme = window.theme().unwrap_or(Theme::Light);
    window.set_background_color(Some(background(theme)))?;

    let app = app.clone();
    window.on_window_event({
        let window = window.clone();
        let app = app.clone();
        move |event| match event {
            WindowEvent::CloseRequested { api, .. } if tray::can_reopen(&app) => {
                api.prevent_close();
                hide(&window);
            }
            WindowEvent::Focused(false) => {
                *app.state::<WindowState>().lost_focus.lock().unwrap() = Some(Instant::now());
            }
            WindowEvent::ThemeChanged(theme) => {
                let _ = window.set_background_color(Some(background(*theme)));
            }
            _ => {}
        }
    });

    thread::spawn(move || {
        thread::sleep(SHOW_ANYWAY);
        show_first_time(&app);
    });
    Ok(())
}

/// Brings the window to the front. If it was hidden, its page is out of date.
pub fn show(app: &AppHandle) {
    let first_time = !app.state::<WindowState>().shown_once.swap(true, Ordering::Relaxed);
    let Some(window) = app.get_webview_window(LABEL) else { return };
    let was_hidden = !window.is_visible().unwrap_or(false);

    // Undoes `hide` and "Hide Leftovers" (Cmd+H), which hide the whole app.
    #[cfg(target_os = "macos")]
    let _ = app.show();
    let _ = window.unminimize();
    let _ = window.show();
    let _ = window.set_focus();

    // The page scans by itself when it loads.
    if was_hidden && !first_time {
        refresh(app);
    }
}

/// For a click on the tray icon: hides the window if it is in front.
pub fn toggle(app: &AppHandle) {
    let last = app.state::<WindowState>().tray_click.lock().unwrap().replace(Instant::now());
    if last.is_some_and(|at| at.elapsed() < DOUBLE_CLICK) {
        return;
    }
    let Some(window) = app.get_webview_window(LABEL) else { return };
    if window.is_visible().unwrap_or(false) && is_in_front(app, &window) {
        hide(&window);
    } else {
        show(app);
    }
}

fn hide(window: &WebviewWindow) {
    #[cfg(target_os = "macos")]
    {
        // Hiding a full-screen window leaves an empty black space behind.
        if window.is_fullscreen().unwrap_or(false) {
            let _ = window.set_fullscreen(false);
            return;
        }
        // Gives the keyboard back to the app that was in front before.
        let _ = window.app_handle().hide();
    }
    let _ = window.hide();
}

pub fn refresh(app: &AppHandle) {
    let _ = app.emit_to(LABEL, REFRESH, ());
}

fn show_first_time(app: &AppHandle) {
    if !app.state::<WindowState>().shown_once.load(Ordering::Relaxed) {
        show(app);
    }
}

fn is_in_front(app: &AppHandle, window: &WebviewWindow) -> bool {
    let lost_focus = *app.state::<WindowState>().lost_focus.lock().unwrap();
    window.is_focused().unwrap_or(false) || lost_focus.is_some_and(|at| at.elapsed() < JUST_NOW)
}

/// The window never leaves the app's own files (or the dev server).
fn is_own_page(url: &Url) -> bool {
    match (url.scheme(), url.host_str()) {
        ("tauri", Some("localhost")) => true,
        ("http" | "https", Some("tauri.localhost")) => cfg!(windows),
        ("http", Some("localhost")) => tauri::is_dev() && url.port() == Some(1420),
        _ => false,
    }
}

/// Matches `--shelf` in app/src/main.css, so nothing flashes before it is drawn.
fn background(theme: Theme) -> Color {
    match theme {
        Theme::Dark => Color(0x1c, 0x28, 0x30, 0xff),
        _ => Color(0xf3, 0xf6, 0xf8, 0xff),
    }
}
