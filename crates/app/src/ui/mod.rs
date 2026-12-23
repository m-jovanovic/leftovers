//! Everything drawn in the window.

use gpui::{App, Context, Entity, IntoElement, Render, Window, div, prelude::*};

use crate::store::Store;

/// Loads fonts and key bindings. Called once, before the first window.
pub fn init(_cx: &mut App) {}

pub struct MainView {
    store: Entity<Store>,
}

impl MainView {
    pub fn new(store: Entity<Store>, _window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |_, _, cx| cx.notify()).detach();
        Self { store }
    }
}

impl Render for MainView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.store.read(cx).query.clone())
    }
}
