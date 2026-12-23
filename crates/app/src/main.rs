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
    gpui_platform::application().run(|cx: &mut App| {
        ui::init(cx);
        let store = cx.new(|_| Store::default());
        window::show(&store, cx);
    });
}
