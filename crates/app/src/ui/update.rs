//! A strip above the last line, only there when a newer version is out.

use gpui::{Context, FontWeight, Role, div, prelude::*, px};

use super::{
    MainView, art,
    assets::Icon,
    controls::{busy_icon, code_words, icon_button, main_button, soft_button},
    text::visible,
    theme::{SIZE_SMALL, Theme},
};
use crate::update::THIS;

const PAGE: &str = "https://github.com/m-jovanovic/leftovers/releases/latest";

impl MainView {
    pub(super) fn update_strip(
        &mut self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let update = self.store.read(cx).update.clone()?;
        let title = if update.running {
            format!("Updating to Leftovers {}", update.version)
        } else if update.error.is_some() {
            format!("Leftovers {} was not installed", update.version)
        } else {
            format!("Leftovers {} is out", update.version)
        };
        let below = match (&update.error, &update.command) {
            _ if update.running => "It closes and opens again by itself.".to_owned(),
            (Some(error), _) => visible(error).to_string(),
            (None, Some(_)) => format!("You have {THIS}. The button runs this command:"),
            (None, None) => format!("You have {THIS}."),
        };
        let command = update.command.clone().filter(|_| !update.running);
        let narrow = theme.size.narrow();
        let button = if update.running {
            None
        } else if command.is_some() {
            let label = if update.error.is_some() { "Try again" } else { "Update and restart" };
            let button =
                main_button("update", label, theme).on_click(cx.listener(|this, _, _, cx| {
                    if !this.sheet_open(cx) {
                        this.store.update(cx, |store, cx| store.install_update(cx));
                    }
                }));
            Some(button)
        } else {
            let button = soft_button("update", "Download", theme)
                .on_click(cx.listener(|_, _, _, cx| cx.open_url(PAGE)));
            Some(button)
        };
        let words = div()
            .flex_1()
            .min_w_0()
            .child(div().font_weight(FontWeight::SEMIBOLD).child(title.clone()))
            .child(div().text_size(SIZE_SMALL).text_color(theme.ink_soft).child(below.clone()))
            .children(
                command
                    .iter()
                    .flat_map(|command| command.lines())
                    .map(|line| code_words(line).text_color(theme.ink_soft)),
            );
        let later = icon_button("skip-update", "Not now", Icon::Close, theme, theme.card).on_click(
            cx.listener(|this, _, _, cx| {
                this.store.update(cx, |store, cx| store.skip_update(cx));
            }),
        );
        Some(
            div().flex_none().px(theme.size.gutter).pt(px(8.)).pb(px(4.)).child(
                art::card(theme)
                    .id("update-strip")
                    .role(Role::Status)
                    .aria_label(format!("{title}. {below}"))
                    .flex()
                    .gap(px(if narrow { 8. } else { 14. }))
                    .items_center()
                    .pl(px(18.))
                    .pr(px(10.))
                    .py(px(10.))
                    .when(update.running, |strip| strip.child(busy_icon(theme.ink_soft, cx)))
                    .child(words)
                    .children(button)
                    .when(!update.running, |strip| strip.child(later)),
            ),
        )
    }
}
