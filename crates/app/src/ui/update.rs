//! A strip above the last line, only there when a newer version is out.

use gpui::{Context, FontWeight, Role, div, prelude::*};

use super::{
    MainView, art,
    assets::Icon,
    controls::{busy_icon, icon_button, main_button, soft_button},
    text::visible,
    theme::{ICON_ROOM, SIZE_SMALL, SPACE_4, SPACE_8, SPACE_12, Theme},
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
        let below = match &update.error {
            _ if update.running => "It restarts by itself.".to_owned(),
            Some(error) => visible(error).to_string(),
            None => format!("You have {THIS}."),
        };
        let can_install = update.command.is_some() && !update.running;
        // Also after a failure, for when trying again does not help.
        let can_download = !update.running && (!can_install || update.error.is_some());
        let narrow = theme.size.narrow();
        let install = can_install.then(|| {
            let label = if update.error.is_some() { "Try again" } else { "Update and restart" };
            main_button("update", label, theme).on_click(cx.listener(|this, _, _, cx| {
                if !this.sheet_open(cx) {
                    this.store.update(cx, |store, cx| store.install_update(cx));
                }
            }))
        });
        let download = can_download.then(|| {
            soft_button("download-update", "Download", theme)
                .on_click(cx.listener(|_, _, _, cx| cx.open_url(PAGE)))
        });
        let words = div()
            .flex_1()
            .min_w_0()
            .child(div().font_weight(FontWeight::SEMIBOLD).child(title.clone()))
            .child(div().text_size(SIZE_SMALL).text_color(theme.ink_soft).child(below.clone()));
        let later = icon_button("skip-update", "Not now", Icon::Close, theme, theme.card)
            .mr(-ICON_ROOM)
            .on_click(cx.listener(|this, _, _, cx| {
                this.store.update(cx, |store, cx| store.skip_update(cx));
            }));
        Some(
            div().flex_none().px(theme.size.gutter).pt(SPACE_8).pb(SPACE_4).child(
                art::card(theme)
                    .id("update-strip")
                    .role(Role::Status)
                    .aria_label(format!("{title}. {below}"))
                    .flex()
                    .gap(if narrow { SPACE_8 } else { SPACE_12 })
                    .items_center()
                    .px(theme.size.pad)
                    .py(SPACE_12)
                    .when(update.running, |strip| strip.child(busy_icon(theme.ink_soft, cx)))
                    .child(words)
                    .children(download)
                    .children(install)
                    .when(!update.running, |strip| strip.child(later)),
            ),
        )
    }
}
