//! Light, dark, or whatever the system is.

use gpui::{App, Global, Window, WindowAppearance};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Appearance {
    /// Changes along with the system.
    #[default]
    System,
    Light,
    Dark,
}

impl Global for Appearance {}

pub fn is_dark(window: &Window, cx: &App) -> bool {
    match forced().or(cx.try_global().copied()).unwrap_or_default() {
        Appearance::System => {
            matches!(window.appearance(), WindowAppearance::Dark | WindowAppearance::VibrantDark)
        }
        Appearance::Light => false,
        Appearance::Dark => true,
    }
}

/// Draws everything again if this is not how it looks already.
pub fn choose(appearance: Appearance, window: &Window, cx: &mut App) {
    if *cx.default_global::<Appearance>() != appearance {
        cx.set_global(appearance);
        cx.refresh_windows();
        paint_title_bar(window, cx);
    }
}

/// The system draws the title bar, and by itself only in its own appearance.
/// Later than now, because Windows is still painting it in its own when it
/// says that it changed, and AppKit calls back into GPUI.
#[cfg_attr(target_os = "linux", allow(unused_variables))]
pub fn paint_title_bar(window: &Window, cx: &App) {
    #[cfg(windows)]
    if let Some(bar) = windows::TitleBar::of(window) {
        let dark = is_dark(window, cx);
        cx.spawn(async move |_| bar.paint(dark)).detach();
    }
    #[cfg(target_os = "macos")]
    {
        let appearance = cx.try_global().copied().unwrap_or_default();
        cx.spawn(async move |_| mac::dress(appearance)).detach();
    }
}

/// `LEFTOVERS_THEME=dark` or `light` in a debug build, for screenshots.
fn forced() -> Option<Appearance> {
    if !cfg!(debug_assertions) {
        return None;
    }
    match std::env::var("LEFTOVERS_THEME").ok()?.as_str() {
        "dark" => Some(Appearance::Dark),
        "light" => Some(Appearance::Light),
        _ => None,
    }
}

#[cfg(windows)]
mod windows {
    use std::ptr;

    use gpui::Window;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::{
        Win32::{
            Foundation::HWND,
            Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute},
        },
        core::BOOL,
    };

    pub struct TitleBar(HWND);

    impl TitleBar {
        pub fn of(window: &Window) -> Option<Self> {
            match HasWindowHandle::window_handle(window).ok()?.as_raw() {
                RawWindowHandle::Win32(handle) => Some(Self(handle.hwnd.get() as HWND)),
                _ => None,
            }
        }

        pub fn paint(&self, dark: bool) {
            let dark = BOOL::from(dark);
            // SAFETY: the value is a BOOL that outlives the call. A window that
            // is gone by now is refused, and an old Windows ignores this.
            unsafe {
                DwmSetWindowAttribute(
                    self.0,
                    DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
                    ptr::from_ref(&dark).cast(),
                    size_of::<BOOL>() as u32,
                );
            }
        }
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{
        NSAppearance, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSApplication,
    };

    use super::Appearance;

    pub fn dress(appearance: Appearance) {
        let Some(main) = MainThreadMarker::new() else { return };
        // SAFETY: AppKit's own constants.
        let name = unsafe {
            match appearance {
                Appearance::System => None,
                Appearance::Light => Some(NSAppearanceNameAqua),
                Appearance::Dark => Some(NSAppearanceNameDarkAqua),
            }
        };
        let appearance = name.and_then(NSAppearance::appearanceNamed);
        NSApplication::sharedApplication(main).setAppearance(appearance.as_deref());
    }
}
