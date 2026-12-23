//! Opens, closes and brings back the one window.

use gpui::{App, Bounds, Entity, WindowBounds, WindowOptions, prelude::*, px, size};

use crate::{store::Store, ui::MainView};

/// Brings the window to the front, opening it if needed.
pub fn show(store: &Entity<Store>, cx: &mut App) {
    let bounds = Bounds::centered(None, size(px(880.), px(640.)), cx);
    let store = store.clone();
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(420.), px(480.))),
            ..Default::default()
        },
        |window, cx| cx.new(|cx| MainView::new(store, window, cx)),
    )
    .detach();
}
