//! Small menus that hang from a button: the filters and the hand-off.

use std::{borrow::Cow, rc::Rc};

use gpui::{
    Anchor, AnyElement, Context, FocusHandle, FontWeight, Role, SharedString, Toggled, Window,
    anchored, deferred, div, point, prelude::*, px,
};

use super::{
    MainView,
    assets::Icon,
    controls::{icon, inner_ring},
    keys::{Dismiss, Down, First, FocusNext, FocusPrevious, Last, Up},
    text::visible,
    theme::{RADIUS, SIZE_SMALL, Theme},
};
use crate::{
    format::capital,
    items::{Narrow, agent_label},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Which {
    Sort,
    Agent,
    Project,
    HandOff,
}

impl Which {
    fn name(self) -> &'static str {
        match self {
            Self::Sort => "Type",
            Self::Agent => "Agent",
            Self::Project => "Project",
            Self::HandOff => "Hand off",
        }
    }
}

type Act = Rc<dyn Fn(&mut MainView, &mut Window, &mut Context<MainView>)>;

pub struct Choice {
    pub label: SharedString,
    /// Fewer words about it, on the right.
    pub note: Option<SharedString>,
    /// `None` for something to do instead of something to choose.
    pub chosen: Option<bool>,
    pub act: Act,
}

/// The menu that is open, and what had the focus before.
pub struct Open {
    pub which: Which,
    back: Option<FocusHandle>,
    /// The choice with the keyboard.
    at: usize,
}

impl MainView {
    pub(super) fn open_menu(&mut self, which: Which, window: &mut Window, cx: &mut Context<Self>) {
        // This very click has just closed it.
        if self.menu_put_away.take() == Some(which) {
            return;
        }
        if self.menu.as_ref().is_some_and(|menu| menu.which == which) {
            return self.close_menu(window, cx);
        }
        let back = match self.menu.take() {
            Some(menu) => menu.back,
            None => window.focused(cx),
        };
        let at = self.menu_choices(which, cx).iter().position(|choice| choice.chosen == Some(true));
        self.menu = Some(Open { which, back, at: at.unwrap_or(0) });
        window.focus(&self.menu_focus(cx), cx);
        cx.notify();
    }

    pub(super) fn close_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(menu) = self.menu.take() {
            let back = menu.back.unwrap_or_else(|| self.focus.clone());
            window.focus(&back, cx);
            cx.notify();
        }
    }

    fn menu_focus(&mut self, cx: &mut Context<Self>) -> FocusHandle {
        let at = self.menu.as_ref().map_or(0, |menu| menu.at);
        self.handle(format!("menu-{at}"), cx)
    }

    fn move_in_menu(
        &mut self,
        to: impl FnOnce(usize, usize) -> usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(which) = self.menu.as_ref().map(|menu| menu.which) else { return };
        let count = self.menu_choices(which, cx).len();
        if let Some(menu) = &mut self.menu {
            menu.at = to(menu.at, count).min(count.saturating_sub(1));
        }
        window.focus(&self.menu_focus(cx), cx);
        cx.notify();
    }

    /// The menu, if it is open. Belongs inside the `relative` button it hangs from.
    pub(super) fn menu(
        &mut self,
        which: Which,
        corner: Anchor,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let at = self.menu.as_ref().filter(|menu| menu.which == which)?.at;
        let choices = self.menu_choices(which, cx);
        let up = matches!(corner, Anchor::BottomLeft | Anchor::BottomRight);
        let lines: Vec<_> = choices
            .into_iter()
            .enumerate()
            .map(|(index, choice)| self.choice(index, index == at, choice, theme, cx))
            .collect();
        let list = div()
            .id("menu")
            .role(Role::Menu)
            .aria_label(which.name())
            .occlude()
            .min_w(px(200.))
            .max_w(px(340.))
            .max_h(px(320.))
            .overflow_y_scroll()
            .p(px(5.))
            .rounded(RADIUS * 2.)
            .bg(theme.field)
            .border_1()
            .border_color(theme.line)
            .shadow_lg()
            .text_color(theme.ink)
            .font_weight(FontWeight::NORMAL)
            .on_mouse_down_out(cx.listener(move |this, _, window, cx| {
                this.close_menu(window, cx);
                this.menu_put_away = Some(which);
            }))
            .on_action(cx.listener(|this, _: &Dismiss, window, cx| this.close_menu(window, cx)))
            .on_action(cx.listener(|this, _: &FocusNext, window, cx| this.close_menu(window, cx)))
            .on_action(
                cx.listener(|this, _: &FocusPrevious, window, cx| this.close_menu(window, cx)),
            )
            .on_action(cx.listener(|this, _: &Down, window, cx| {
                this.move_in_menu(|at, count| if at + 1 < count { at + 1 } else { 0 }, window, cx)
            }))
            .on_action(cx.listener(|this, _: &Up, window, cx| {
                this.move_in_menu(|at, count| at.checked_sub(1).unwrap_or(count), window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &First, window, cx| this.move_in_menu(|_, _| 0, window, cx)),
            )
            .on_action(cx.listener(|this, _: &Last, window, cx| {
                this.move_in_menu(|_, count| count, window, cx)
            }))
            .children(lines);
        let gap = if up { px(-8.) } else { px(8.) };
        Some(
            div()
                .absolute()
                .map(|place| if up { place.top_0() } else { place.bottom_0() })
                .map(|place| match corner {
                    Anchor::TopRight | Anchor::BottomRight => place.right_0(),
                    _ => place.left_0(),
                })
                .child(
                    deferred(
                        anchored()
                            .anchor(corner)
                            .offset(point(px(0.), gap))
                            .snap_to_window_with_margin(px(8.))
                            .child(list),
                    )
                    .with_priority(1),
                )
                .into_any_element(),
        )
    }

    fn choice(
        &mut self,
        index: usize,
        current: bool,
        choice: Choice,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let Choice { label, note, chosen, act } = choice;
        let focus = self.handle(format!("menu-{index}"), cx).tab_stop(false);
        let press = theme.press;
        let spoken = match &note {
            Some(note) => format!("{label}, {note}"),
            None => label.to_string(),
        };
        div()
            .id(("choice", index))
            .debug_selector(move || format!("choice-{index}"))
            .role(if chosen.is_some() { Role::MenuItemRadio } else { Role::MenuItem })
            .aria_label(spoken)
            .when_some(chosen, |line, chosen| {
                line.aria_toggled(if chosen { Toggled::True } else { Toggled::False })
            })
            .track_focus(&focus)
            .flex()
            .items_center()
            .gap(px(8.))
            .min_h(px(30.))
            .px(px(9.))
            .rounded(RADIUS)
            .whitespace_nowrap()
            .when(current, |line| line.bg(press))
            .hover(move |style| style.bg(press))
            .focus_visible(inner_ring(theme))
            .on_click(cx.listener(move |this, _, window, cx| {
                // First, so that what it does may move the focus elsewhere.
                this.close_menu(window, cx);
                act(this, window, cx);
            }))
            .when_some(chosen, |line, chosen| {
                line.child(
                    div()
                        .size(px(16.))
                        .flex_none()
                        .when(chosen, |mark| mark.child(icon(Icon::Check, theme.ink))),
                )
            })
            .child(div().flex_1().min_w_0().truncate().child(label))
            .children(note.map(|note| {
                div()
                    .flex_none()
                    .pl(px(12.))
                    .text_size(SIZE_SMALL)
                    .text_color(theme.ink_soft)
                    .child(note)
            }))
    }

    fn menu_choices(&self, which: Which, cx: &Context<Self>) -> Vec<Choice> {
        let store = self.store.read(cx);
        let narrow = store.narrow.clone();
        let narrowed = |label: Cow<'static, str>, count: Option<usize>, to: Narrow| Choice {
            label: label.into_owned().into(),
            note: count.map(|count| count.to_string().into()),
            chosen: Some(narrow == to),
            act: Rc::new(move |this, _, cx| {
                this.store.update(cx, |store, cx| store.set_narrow(to.clone(), cx));
            }),
        };
        let found = store.choices();
        match which {
            Which::Sort => {
                let every =
                    narrowed("Every type".into(), None, Narrow { sort: None, ..narrow.clone() });
                let each = found.sorts.iter().map(|(sort, count)| {
                    let name = capital(sort.many());
                    narrowed(
                        name.into(),
                        Some(*count),
                        Narrow { sort: Some(*sort), ..narrow.clone() },
                    )
                });
                std::iter::once(every).chain(each).collect()
            }
            Which::Agent => {
                let every =
                    narrowed("Every agent".into(), None, Narrow { agent: None, ..narrow.clone() });
                let each = found.agents.iter().map(|(agent, count)| {
                    let name = match agent_label(*agent) {
                        "" => "No known agent",
                        name => name,
                    };
                    narrowed(
                        name.into(),
                        Some(*count),
                        Narrow { agent: Some(*agent), ..narrow.clone() },
                    )
                });
                std::iter::once(every).chain(each).collect()
            }
            Which::Project => {
                let every = narrowed(
                    "Every project".into(),
                    None,
                    Narrow { project: None, ..narrow.clone() },
                );
                let each = found.projects.iter().map(|(path, name, count)| {
                    let to = Narrow { project: Some(path.clone()), ..narrow.clone() };
                    narrowed(visible(name).into(), Some(*count), to)
                });
                std::iter::once(every).chain(each).collect()
            }
            Which::HandOff => self.hand_off_choices(cx),
        }
    }

    /// The words on a filter's button: what is chosen, or what can be.
    pub(super) fn narrowed_to(&self, which: Which, cx: &Context<Self>) -> (SharedString, bool) {
        let store = self.store.read(cx);
        let chosen: Option<String> = match which {
            Which::Sort => store.narrow.sort.map(|sort| capital(sort.many())),
            Which::Agent => store.narrow.agent.map(|agent| match agent_label(agent) {
                "" => "No known agent".into(),
                name => name.into(),
            }),
            Which::Project => store.narrow.project.as_ref().and_then(|project| {
                let mut projects = store.choices().projects.iter();
                projects.find(|(path, ..)| path == project).map(|(_, name, _)| visible(name))
            }),
            Which::HandOff => None,
        };
        let on = chosen.is_some();
        (chosen.unwrap_or_else(|| which.name().into()).into(), on)
    }
}
