//! The tray icon and its menu.

#[cfg_attr(target_os = "linux", path = "linux.rs")]
#[cfg_attr(not(target_os = "linux"), path = "desktop.rs")]
mod system;

use gpui::{App, Global};

use crate::Requests;

const OPEN: &str = "Open Leftovers";
const REFRESH: &str = "Refresh";
/// Also says which version runs, without opening anything.
const ABOUT: &str = concat!("About Leftovers ", env!("CARGO_PKG_VERSION"));
const QUIT: &str = "Quit Leftovers";

struct Tray(system::Tray);

impl Global for Tray {}

/// The app works without a tray, so a failure here only changes what closing
/// the window does.
pub fn create(requests: Requests, cx: &mut App) {
    match system::Tray::new(requests) {
        Ok(tray) => cx.set_global(Tray(tray)),
        Err(error) => eprintln!("Running without a tray icon: {error}"),
    }
}

/// Whether the tray can bring back a closed window. If not, closing it quits.
pub fn can_reopen(cx: &App) -> bool {
    cx.try_global::<Tray>().is_some_and(|tray| tray.0.is_visible())
}

/// Windows keeps showing the icon of a program that ends without this.
pub fn remove(cx: &mut App) {
    if cx.has_global::<Tray>() {
        cx.remove_global::<Tray>();
    }
}

/// Only for the images built into the app.
pub fn icon(png: &[u8]) -> image::RgbaImage {
    image::load_from_memory(png).expect("the app's own icons are valid").into_rgba8()
}

#[cfg(test)]
mod tests {
    #[test]
    fn icons_can_be_read() {
        for png in [
            &include_bytes!("../../icons/tray-template.png")[..],
            include_bytes!("../../icons/32x32.png"),
            include_bytes!("../../icons/128x128.png"),
        ] {
            assert!(super::icon(png).pixels().any(|pixel| pixel.0[3] > 0));
        }
    }
}
