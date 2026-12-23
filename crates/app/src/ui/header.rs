//! The opening sentence, and what to do about it.

use gpui::{AnyElement, Context, FontWeight, Role, Stateful, div, prelude::*, px};

use super::{
    MainView,
    assets::Icon,
    controls::{busy_icon, button, icon, ring, strong_button, tip},
    text::visible,
    theme::{HEADING, LABEL, RADIUS, SIZE_SMALL, Theme},
};
use crate::format::{plural, time_ago};

impl MainView {
    pub(super) fn header(
        &mut self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let narrow = theme.size.narrow();
        let review = self.review_button(theme, cx);
        // Next to the search when there is no room here.
        let beside = review.filter(|_| !theme.size.stacked());
        let store = self.store.read(cx);
        let first_run = store.settings.as_ref().is_some_and(|settings| settings.roots.is_empty());

        let mut lead = String::new();
        let mut marked = false;
        let mut detail: Vec<String> = Vec::new();
        let mut next = None;
        if first_run {
            lead.push_str("Which folder holds your projects?");
            let mut line = String::from(
                "Leftovers looks through it for the worktrees, dev servers and open ports that coding agents leave behind.",
            );
            if self.summary.is_some() {
                line.push_str(" What is running right now is already listed below.");
            }
            detail.push(line);
            next = Some(
                strong_button("add-first-folder", "Add a folder", theme, theme.steel).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.store.update(cx, |store, cx| store.add_folder(cx))
                    }),
                ),
            );
        } else if let Some(summary) = &self.summary {
            lead.clone_from(&summary.lead);
            marked = true;
            detail.clone_from(&summary.detail);
        } else if store.groups.is_some() {
            if store.warnings.is_empty() {
                lead.push_str("Nothing left behind");
                detail.push(
                    "No linked worktrees, no running dev servers and no forgotten containers."
                        .into(),
                );
            } else {
                lead.push_str("Nothing found");
                detail.push("Not everything could be read, so there may be more.".into());
            }
        } else if let Some(error) = &store.scan_error {
            lead.push_str("The scan did not finish");
            detail.push(visible(error));
            next = Some(
                strong_button("scan-first", "Try again", theme, theme.steel)
                    .on_click(cx.listener(|this, _, _, cx| this.scan(cx))),
            );
        } else {
            lead.push_str("Looking through your projects");
            detail.push("This takes a few seconds the first time.".into());
        }
        let anything_done = store
            .groups
            .iter()
            .flatten()
            .flat_map(|group| &group.items)
            .any(|item| item.status == leftovers::model::Status::ProbablyDone);

        let size = theme.size;
        let spoken = format!("{lead}{}", if marked { " probably done" } else { "" });
        let sentence = div()
            .id("sentence")
            .role(Role::Heading)
            .aria_level(1)
            .aria_label(spoken)
            .flex()
            .flex_wrap()
            .gap_x(px(5.))
            .gap_y(px(2.))
            .font_family(HEADING)
            .font_weight(FontWeight::BOLD)
            .text_size(size.headline)
            .line_height(size.headline_line)
            .child(div().max_w_full().child(lead))
            .when(marked, |sentence| {
                sentence.child(
                    div()
                        .px(size.headline * 0.32)
                        .rounded(RADIUS)
                        .font_family(LABEL)
                        // Nothing to act on: the label stays blank.
                        .bg(if anything_done { theme.done } else { theme.stock })
                        .text_color(theme.done_ink)
                        .child("probably done"),
                )
            });

        let words = div()
            .flex()
            .flex_col()
            .items_start()
            .flex_1()
            .min_w_0()
            .child(sentence)
            .children((!detail.is_empty()).then(|| {
                div()
                    .id("summary")
                    .role(Role::Paragraph)
                    .aria_label(detail.join(" "))
                    .mt(px(5.))
                    .max_w(px(520.))
                    .text_color(theme.ink_soft)
                    .map(|text| {
                        // A line for each sentence, if there is room.
                        if narrow {
                            text.child(detail.join(" "))
                        } else {
                            text.children(detail.into_iter().map(|line| div().child(line)))
                        }
                    })
            }))
            .children(next.map(|next| div().mt(px(12.)).child(next)));

        let actions = div()
            .flex()
            .flex_none()
            .gap(px(4.))
            .mr(px(-8.))
            .h(size.headline_line)
            .items_center()
            .text_color(theme.ink_soft)
            .text_size(SIZE_SMALL)
            .child(self.scan_button(theme, cx))
            .child(
                action("settings", "Settings", theme)
                    .when(!self.sheet_open(cx), |button| button.tooltip(tip("Settings")))
                    .on_click(cx.listener(|this, _, window, cx| this.open_settings(window, cx)))
                    .child(icon(Icon::Settings, theme.ink_soft)),
            );

        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(px(12.))
            .pt(px(if narrow { 16. } else { 22. }))
            .pb(px(if narrow { 12. } else { 16. }))
            .px(size.gutter)
            .bg(theme.steel)
            .child(
                div()
                    .flex()
                    .justify_between()
                    .gap(px(if narrow { 10. } else { 24. }))
                    .child(words)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_none()
                            .items_end()
                            .justify_between()
                            .gap(px(8.))
                            .child(actions)
                            .children(beside),
                    ),
            )
    }

    fn scan_button(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let store = self.store.read(cx);
        let scanning = store.scanning;
        let when = match store.scanned_at {
            _ if scanning => "Scanning".to_owned(),
            Some(at) => format!("Scanned {}", time_ago(at, store.now.max(at))),
            None => "Scan again".to_owned(),
        };
        action("scan", if scanning { "Scanning" } else { "Scan again" }, theme)
            .aria_description(when.clone())
            .when(!scanning && !self.sheet_open(cx), |button| button.tooltip(tip("Scan again")))
            .on_click(cx.listener(|this, _, _, cx| this.scan(cx)))
            .child(if scanning {
                busy_icon(theme.ink_soft, cx)
            } else {
                icon(Icon::Refresh, theme.ink_soft)
            })
            .when(!theme.size.narrow(), |button| button.child(when))
    }

    /// Everything that is probably done, in one go. It only opens the commands.
    pub(super) fn review_button(
        &self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let count = self.store.read(cx).all_done_targets().len();
        (count > 0).then(|| {
            div()
                .flex()
                .child(
                    button("review-all", format!("Review {count}…"), theme, theme.steel)
                        .aria_description(format!(
                            "Shows the commands that clean up {}",
                            plural(count, "leftover", "leftovers")
                        ))
                        .on_click(cx.listener(|this, _, _, cx| {
                            if this.sheet_open(cx) {
                                return;
                            }
                            this.store.update(cx, |store, cx| {
                                let targets = store.all_done_targets();
                                store.review(&targets, cx);
                            });
                        })),
                )
                .into_any_element()
        })
    }
}

fn action(id: &'static str, label: &'static str, theme: &Theme) -> Stateful<gpui::Div> {
    let (ink, shelf) = (theme.ink, theme.shelf);
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(label)
        .tab_index(0)
        .flex()
        .items_center()
        .gap(px(7.))
        .h(px(32.))
        .px(px(8.))
        .rounded(RADIUS)
        .whitespace_nowrap()
        .hover(move |style| style.text_color(ink).bg(shelf))
        .focus_visible(ring(theme, theme.steel))
}
