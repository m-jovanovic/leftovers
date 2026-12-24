//! Selected rows, and the bar that says what can be done with them.

use std::{rc::Rc, time::Duration};

use gpui::{
    Anchor, AnyElement, App, ClipboardItem, Context, FontWeight, Role, SharedString, Window, div,
    prelude::*, px,
};

use super::{
    MainView,
    assets::Icon,
    controls::{CHECKING, icon, ring},
    list::Line,
    menu::{Choice, Which},
    motion::{land, progress},
    theme::{SIZE_SMALL, Theme},
};
use crate::{
    format::plural,
    handoff::{self, Assistant},
};

/// How long the bar takes to come up.
const SLIDE: Duration = Duration::from_millis(240);

impl MainView {
    /// Ticks a row, or takes the tick away. With Shift, everything between it
    /// and the last one becomes the same.
    pub(super) fn tick(&mut self, id: &str, through: bool, cx: &mut Context<Self>) {
        let on = !self.store.read(cx).selected.contains(id);
        let ids: Vec<String> = match self.last_ticked.as_deref().filter(|_| through) {
            Some(last) => between(self.shown_ids().map(String::as_str), last, id),
            None => vec![id.to_owned()],
        };
        self.last_ticked = Some(id.to_owned());
        self.store.update(cx, |store, cx| store.select(ids.iter().map(String::as_str), on, cx));
    }

    /// Ticks everything that is shown, or nothing if all of it was ticked.
    pub(super) fn tick_shown(&mut self, group: Option<usize>, cx: &mut Context<Self>) {
        let ids: Vec<String> = match group.map(|at| self.groups.get(at)) {
            Some(group) => {
                group.iter().flat_map(|group| &group.items).map(|item| item.id.clone()).collect()
            }
            None => self.shown_ids().cloned().collect(),
        };
        self.store.update(cx, |store, cx| {
            let on = !ids.iter().all(|id| store.selected.contains(id));
            store.select(ids.iter().map(String::as_str), on, cx);
        });
    }

    fn shown_ids(&self) -> impl Iterator<Item = &String> {
        self.lines.iter().filter_map(Line::id)
    }

    /// Opens the commands for what is ticked. Runs nothing.
    fn clean_up_ticked(&mut self, cx: &mut Context<Self>) {
        self.store.update(cx, |store, cx| {
            let targets: Vec<_> =
                store.selection().iter().map(|(_, item)| item.target.clone()).collect();
            store.review(&targets, cx);
        });
    }

    /// The agents on this computer, and the clipboard for any other.
    pub(super) fn hand_off_choices(&self, cx: &App) -> Vec<Choice> {
        let copy = Choice {
            label: "Copy prompt".into(),
            note: Some("Any agent".into()),
            chosen: None,
            act: Rc::new(|this, _, cx| {
                let (prompt, _) = this.prompt(cx);
                cx.write_to_clipboard(ClipboardItem::new_string(prompt));
                this.say("Copied. Paste it into any agent.", cx);
            }),
        };
        let assistants = self.store.read(cx).assistants.clone();
        assistants
            .into_iter()
            .map(|assistant| Choice {
                label: assistant.name().into(),
                note: None,
                chosen: None,
                act: Rc::new(move |this, _, cx| this.hand_off(assistant, cx)),
            })
            .chain([copy])
            .collect()
    }

    fn prompt(&self, cx: &App) -> (String, Option<std::path::PathBuf>) {
        let store = self.store.read(cx);
        let chosen = store.selection();
        let roots = store.settings.as_ref().map(|settings| settings.roots.as_slice());
        let folder = handoff::folder(&chosen, roots.unwrap_or_default());
        (handoff::prompt(&chosen, store.listed_at()), folder)
    }

    /// Opens the agent with the list in its input field. The list is on the
    /// clipboard too, because a link that nothing answers fails in silence.
    fn hand_off(&mut self, assistant: Assistant, cx: &mut Context<Self>) {
        let (prompt, folder) = self.prompt(cx);
        let link = handoff::link(assistant, &prompt, folder.as_deref());
        cx.write_to_clipboard(ClipboardItem::new_string(prompt));
        cx.open_url(&link.url);
        let name = assistant.name();
        self.say(
            if link.paste {
                format!("Opening {name}. Paste the list there, it is on your clipboard.")
            } else {
                format!("Opening {name}. If nothing happens, paste: the list is on your clipboard.")
            },
            cx,
        );
    }

    /// Says something in the bar for a while.
    fn say(&mut self, words: impl Into<SharedString>, cx: &mut Context<Self>) {
        let timer = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(8)).await;
            // The window may have closed.
            let _ = this.update(cx, |this, cx| {
                this.said = None;
                cx.notify();
            });
        });
        self.said = Some((words.into(), timer));
        cx.notify();
    }

    /// Floats over the bottom of the list while something is ticked.
    pub(super) fn selection_bar(
        &mut self,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let store = self.store.read(cx);
        let count = store.selected.len();
        if count == 0 {
            self.bar_since = None;
            return None;
        }
        let checking = store.checking_first();
        let hidden = store.selected_out_of_sight();
        let mut words = format!("{count} selected");
        if hidden > 0 {
            words.push_str(&format!(", {hidden} not shown"));
        }
        let said = self.said.as_ref().map(|(words, _)| words.clone());
        let menu = self.menu(Which::HandOff, Anchor::BottomRight, theme, cx);
        let (bar, on_bar) = (theme.ink, theme.shelf);
        let quiet = on_bar.opacity(0.14);
        let part = |id: &'static str, label: SharedString| {
            div()
                .id(id)
                .debug_selector(move || id.into())
                .role(Role::Button)
                .aria_label(label)
                .tab_index(0)
                .relative()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(7.))
                .h(px(36.))
                .px(px(14.))
                .rounded(px(12.))
                .cursor_pointer()
                .active(|style| style.top(px(1.)))
                .focus_visible(ring(theme, bar))
        };
        let clean_up = part(
            "clean-up-selected",
            format!("Clean up {}", plural(count, "item", "items")).into(),
        )
        .aria_description("Shows the commands first")
        .bg(theme.done)
        .text_color(theme.done_ink)
        .hover(|style| style.opacity(0.9))
        .on_click(cx.listener(|this, _, _, cx| this.clean_up_ticked(cx)))
        .child(if checking { CHECKING } else { "Clean up…" });
        let hand_off = part("hand-off", "Hand off to an agent".into())
            .bg(quiet)
            .hover(move |style| style.bg(on_bar.opacity(0.24)))
            .on_click(cx.listener(|this, _, window, cx| this.open_menu(Which::HandOff, window, cx)))
            .child(icon(Icon::Send, on_bar))
            .child("Hand off")
            .child(icon(Icon::Down, on_bar))
            .children(menu);
        let clear = part("clear-selection", "Clear the selection".into())
            .px(px(9.))
            .hover(move |style| style.bg(quiet))
            .on_click(cx.listener(|this, _, _, cx| {
                this.store.update(cx, |store, cx| store.clear_selection(cx))
            }))
            .child(icon(Icon::Close, on_bar));
        let since = *self.bar_since.get_or_insert(cx.background_executor().now());
        let along = progress(Some(since), SLIDE, window, cx);
        Some(
            div()
                .absolute()
                .bottom(px(14. - 56. * (1. - land(along))))
                .opacity((along * 2.).min(1.))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(
                    div()
                        .id("selection")
                        .role(Role::Toolbar)
                        .aria_label(words.clone())
                        .occlude()
                        .max_w_full()
                        .mx(px(12.))
                        .p(px(8.))
                        .pl(px(18.))
                        .rounded(px(18.))
                        .bg(bar)
                        .text_color(on_bar)
                        .font_weight(FontWeight::SEMIBOLD)
                        .shadow_xl()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .whitespace_nowrap()
                                .child(div().pr(px(4.)).child(words))
                                .child(clean_up)
                                .child(hand_off)
                                .child(clear),
                        )
                        .children(said.map(|said| {
                            div()
                                .id("said")
                                .role(Role::Status)
                                .aria_label(said.clone())
                                .pt(px(5.))
                                .pb(px(3.))
                                .max_w(px(330.))
                                .text_size(SIZE_SMALL)
                                .font_weight(FontWeight::NORMAL)
                                .child(said)
                        })),
                )
                .into_any_element(),
        )
    }

    /// For the keyboard: the row that has the focus.
    pub(super) fn tick_chosen(&mut self, window: &Window, cx: &mut Context<Self>) {
        // Not a folded project: nobody would see what that ticks.
        let Some(id) = self.chosen.clone().filter(|id| self.shown_ids().any(|it| it == id)) else {
            return;
        };
        let focused = self.handles.get(id.as_str()).is_some_and(|focus| focus.is_focused(window));
        if focused && !self.sheet_open(cx) {
            self.tick(&id, false, cx);
        }
    }
}

/// From one to the other, whichever comes first, with both ends.
fn between<'a>(ids: impl Iterator<Item = &'a str>, one: &str, other: &str) -> Vec<String> {
    let ids: Vec<&str> = ids.collect();
    let place = |id: &str| ids.iter().position(|it| *it == id);
    match (place(one), place(other)) {
        (Some(a), Some(b)) => ids[a.min(b)..=a.max(b)].iter().map(|id| (*id).to_owned()).collect(),
        // The first one is hidden now.
        _ => vec![other.to_owned()],
    }
}
