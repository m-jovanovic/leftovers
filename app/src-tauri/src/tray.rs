//! The tray icon and its menu.

use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::atomic::{AtomicBool, Ordering},
};

use tauri::{
    AppHandle, Manager,
    image::Image,
    include_image,
    menu::{MenuBuilder, MenuEvent},
    tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent},
};

use crate::window;

const OPEN: &str = "open";
const REFRESH: &str = "refresh";
const QUIT: &str = "quit";

struct HasTray(AtomicBool);

/// The app works without a tray, so a failure here only changes what closing
/// the window does.
pub fn create(app: &AppHandle) {
    app.manage(HasTray(AtomicBool::new(false)));
    // On Linux the tray library is loaded on first use, and panics if it is
    // not installed.
    match catch_unwind(AssertUnwindSafe(|| build(app))) {
        Ok(Ok(())) => app.state::<HasTray>().0.store(true, Ordering::Relaxed),
        Ok(Err(error)) => eprintln!("Running without a tray icon: {error}"),
        Err(_) => eprintln!("Running without a tray icon: the tray library is missing."),
    }
}

/// Whether the tray can bring back a hidden window. If not, closing it quits.
pub fn can_reopen(app: &AppHandle) -> bool {
    app.state::<HasTray>().0.load(Ordering::Relaxed) && desktop_shows_trays()
}

fn build(app: &AppHandle) -> tauri::Result<()> {
    let menu = MenuBuilder::new(app)
        .text(OPEN, "Open Leftovers")
        .text(REFRESH, "Refresh")
        .separator()
        .text(QUIT, "Quit Leftovers")
        .build()?;
    with_icon(TrayIconBuilder::with_id("main"))
        .tooltip("Leftovers")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(on_menu)
        .on_tray_icon_event(on_click)
        .build(app)?;
    Ok(())
}

/// The menu bar recolours a template; the other trays show the app's own icon.
fn with_icon(tray: TrayIconBuilder<tauri::Wry>) -> TrayIconBuilder<tauri::Wry> {
    const TEMPLATE: Image<'_> = include_image!("icons/tray-template.png");
    const COLOUR: Image<'_> = include_image!("icons/32x32.png");
    if cfg!(target_os = "macos") { tray.icon_templated(TEMPLATE) } else { tray.icon(COLOUR) }
}

fn on_menu(app: &AppHandle, event: MenuEvent) {
    match event.id().as_ref() {
        OPEN => window::show(app),
        REFRESH => window::refresh(app),
        QUIT => app.exit(0),
        _ => {}
    }
}

/// Linux trays do not report clicks; there the menu does everything.
fn on_click(tray: &TrayIcon, event: TrayIconEvent) {
    if let TrayIconEvent::Click {
        button: MouseButton::Left,
        button_state: MouseButtonState::Up,
        ..
    } = event
    {
        window::toggle(tray.app_handle());
    }
}

/// Some Linux desktops, such as plain GNOME, have no place for tray icons.
/// Asked each time, because an extension can add or remove it.
#[cfg(target_os = "linux")]
fn desktop_shows_trays() -> bool {
    let ask = || -> zbus::Result<bool> {
        let bus = zbus::blocking::Connection::session()?;
        let names = zbus::blocking::fdo::DBusProxy::new(&bus)?;
        Ok(names.name_has_owner("org.kde.StatusNotifierWatcher".try_into()?)?)
    };
    ask().unwrap_or(false)
}

#[cfg(not(target_os = "linux"))]
fn desktop_shows_trays() -> bool {
    true
}
