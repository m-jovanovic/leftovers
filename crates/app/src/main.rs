//! The Leftovers tray app.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
// Until every part of the skeleton is filled in.
#![allow(dead_code)]

#[cfg(test)]
mod fixtures;
mod format;
mod items;
mod merged;
mod sample;
mod settings;
mod store;
mod summary;
mod ui;
mod window;

use gpui::{App, prelude::*};
use store::Store;

fn main() {
    let sample = std::env::args().skip(1).find_map(|argument| {
        let state = argument.strip_prefix("--sample")?;
        Some(state.strip_prefix('=').unwrap_or("default").to_owned())
    });
    gpui_platform::application().with_assets(ui::Assets).run(move |cx: &mut App| {
        ui::init(cx);
        let store = cx.new(|cx| match sample {
            Some(state) => sample::store(&state, cx),
            None => Store::new(cx),
        });
        window::show(&store, cx);
    });
}
