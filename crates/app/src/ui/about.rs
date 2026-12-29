//! Which version this is, and where it comes from.

use gpui::{AnyElement, Context, FontWeight, Role, Window, div, img, prelude::*, px};

use super::{
    MainView,
    assets::{Icon, LOGO},
    cleanup::beside,
    controls::{icon_button, soft_button},
    text::visible,
    theme::{
        LINE_TITLE, RADIUS_SHEET, SIZE_SMALL, SIZE_TITLE, SPACE_4, SPACE_8, SPACE_12, SPACE_16,
        SPACE_24, Theme,
    },
};
use crate::{
    store::{Check, Store},
    update::THIS,
};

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
        let store = self.store.read(cx);
        // Not with the switch off, which promises that nobody is asked.
        let may_check = store.settings.as_ref().is_some_and(|settings| settings.updates);
        let checked = store.check.as_ref().map(|check| match check {
            Check::Asking => "Checking for updates".to_owned(),
            Check::Latest => "You have the latest version.".to_owned(),
            Check::Failed(error) => visible(error).to_string(),
        });
        let link = |id, label, page: &'static str| {
            soft_button(id, label, theme)
                .on_click(cx.listener(move |_, _, _, cx| cx.open_url(page)))
        };
        let panel = self
            .dialog("about-sheet", title.clone(), div(), theme)
            .items_center()
            .w(px(340.))
            .px(SPACE_24)
            .pt(SPACE_24)
            .pb(SPACE_24)
            .rounded(RADIUS_SHEET)
            .child(
                div().absolute().top(SPACE_12).right(SPACE_12).child(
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
                    .mt(SPACE_12)
                    .text_size(SIZE_TITLE)
                    .line_height(LINE_TITLE)
                    .font_weight(FontWeight::BOLD)
                    .child(title),
            )
            .child(
                div()
                    .mt(SPACE_4)
                    .text_center()
                    .text_color(theme.ink_soft)
                    .child(div().child("Shows what coding agents leave behind."))
                    .child(div().child("Free and open source.")),
            )
            .child(
                div()
                    .mt(SPACE_16)
                    .flex()
                    .gap(SPACE_8)
                    .child(link("changes", "What’s new", CHANGES))
                    .child(link("source", "GitHub", SOURCE)),
            )
            .when(may_check, |panel| {
                panel.child(div().mt(SPACE_8).child(
                    soft_button("check-updates", "Check for updates", theme).on_click(
                        cx.listener(|this, _, _, cx| this.store.update(cx, Store::check_now)),
                    ),
                ))
            })
            .children(checked.map(|said| {
                div()
                    .id("checked")
                    .role(Role::Status)
                    .aria_label(said.clone())
                    .mt(SPACE_12)
                    .text_center()
                    .text_size(SIZE_SMALL)
                    .text_color(theme.ink_soft)
                    .child(said)
            }));
        beside(theme)
            .items_center()
            .justify_center()
            .on_click(cx.listener(|this, _, _, cx| {
                this.store.update(cx, Store::close_about);
            }))
            .child(panel)
            .into_any_element()
    }
}
