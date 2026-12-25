//! Which version this is, and where it comes from.

use gpui::{AnyElement, BoxShadow, Context, FontWeight, Role, Window, div, img, prelude::*, px};

use super::{
    MainView,
    assets::{Icon, LOGO},
    controls::{icon_button, soft_button},
    theme::{RADIUS_CARD, Theme},
};
use crate::{store::Store, update::THIS};

const SOURCE: &str = "https://github.com/m-jovanovic/leftovers";
const CHANGES: &str =
    concat!("https://github.com/m-jovanovic/leftovers/releases/tag/v", env!("CARGO_PKG_VERSION"));

impl MainView {
    /// The tray asks for it through the store.
    pub(super) fn about_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let open = self.store.read(cx).about;
        if open == self.about_open {
            return;
        }
        if open {
            if self.settings_open {
                self.settings_open = false;
            } else {
                self.sheet.back = window.focused(cx);
            }
            window.focus(&self.handle("close-about", cx), cx);
        } else {
            let back = self.sheet.back.take().unwrap_or_else(|| self.focus.clone());
            window.focus(&back, cx);
        }
        self.about_open = open;
    }

    pub(super) fn about_sheet(&mut self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let close = self.handle("close-about", cx);
        let title = format!("Leftovers {THIS}");
        let link = |id, label, page: &'static str| {
            soft_button(id, label, theme)
                .on_click(cx.listener(move |_, _, _, cx| cx.open_url(page)))
        };
        let panel = div()
            .id("about-sheet")
            .role(Role::Dialog)
            .aria_label(title.clone())
            .key_context("Sheet")
            .track_focus(&self.sheet.focus)
            .occlude()
            .relative()
            .flex()
            .flex_col()
            .items_center()
            .w(px(340.))
            .px(px(24.))
            .pt(px(28.))
            .pb(px(24.))
            .rounded(RADIUS_CARD)
            .bg(theme.ground)
            .shadow(vec![
                BoxShadow::new(px(0.), px(12.), gpui::black().opacity(0.28)).blur_radius(px(36.)),
            ])
            // Keys that mean something in the list mean nothing here.
            .on_action(|_: &super::keys::Down, _, _| {})
            .on_action(|_: &super::keys::Find, _, _| {})
            .child(
                div().absolute().top(px(10.)).right(px(10.)).child(
                    icon_button("close-about", "Close", Icon::Close, theme, theme.ground)
                        .track_focus(&close)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.store.update(cx, Store::close_about);
                        })),
                ),
            )
            .child(img(LOGO).size(px(64.)))
            .child(
                div()
                    .mt(px(12.))
                    .text_size(px(20.))
                    .line_height(px(26.))
                    .font_weight(FontWeight::BOLD)
                    .child(title),
            )
            .child(
                div()
                    .mt(px(4.))
                    .text_center()
                    .text_color(theme.ink_soft)
                    .child(div().child("Shows what coding agents leave behind."))
                    .child(div().child("Free and open source.")),
            )
            .child(
                div()
                    .mt(px(18.))
                    .flex()
                    .gap(px(8.))
                    .child(link("changes", "What’s new", CHANGES))
                    .child(link("source", "GitHub", SOURCE)),
            );
        div()
            .id("beside")
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(theme.scrim)
            .on_click(cx.listener(|this, _, _, cx| {
                this.store.update(cx, Store::close_about);
            }))
            .child(panel)
            .into_any_element()
    }
}
