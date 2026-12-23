//! Small pieces shared by the whole window.

use std::{cell::{Cell, RefCell}, rc::Rc, time::Duration};

use gpui::{
    AnyElement, AnyView, App, Bounds, BoxShadow, Context, Div, ElementId, FocusHandle, Hsla, ListState, Pixels,
    Role, ScrollHandle, SharedString, Stateful, StyleRefinement, Svg, TimedTransformation, Transformation, Window,
    canvas, div, fill, point, prelude::*, px, size, svg,
};

use super::{
    assets::Icon,
    text,
    theme::{CODE, RADIUS, SIZE_SMALL, TEXT, Theme},
};

pub fn icon(icon: Icon, color: Hsla) -> Svg {
    svg().path(icon.path()).size(px(16.)).flex_none().text_color(color)
}

/// Turns while something is going on, unless less motion was asked for.
pub fn busy_icon(color: Hsla, cx: &App) -> Svg {
    icon(Icon::Refresh, color).when(!cx.reduce_motion(), |icon| {
        icon.with_timed_transformation(TimedTransformation::rotation(
            Duration::from_millis(900),
            Transformation::default(),
        ))
    })
}

/// The keyboard focus: a dark line around the control, two pixels away from it.
pub fn ring(theme: &Theme, ground: Hsla) -> impl FnOnce(StyleRefinement) -> StyleRefinement + use<> {
    let shadow = |color, spread| BoxShadow::new(px(0.), px(0.), color).spread_radius(px(spread));
    let rings = vec![shadow(theme.ink, 4.), shadow(ground, 2.)];
    move |style| style.shadow(rings)
}

/// The same inside the edges, for rows that touch the window.
pub fn inner_ring(theme: &Theme) -> impl FnOnce(StyleRefinement) -> StyleRefinement + use<> {
    let line = BoxShadow::new(px(0.), px(0.), theme.ink).spread_radius(px(2.)).inset();
    move |style| style.shadow(vec![line])
}

/// A button without its text, on `ground`.
fn bare_button(id: impl Into<ElementId>, label: impl Into<SharedString>, theme: &Theme, ground: Hsla) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(label)
        .tab_index(0)
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .h(px(28.))
        .px(px(11.))
        .border_1()
        .rounded(RADIUS)
        .font_weight(gpui::FontWeight::MEDIUM)
        .whitespace_nowrap()
        .focus_visible(ring(theme, ground))
        .active(|style| style.top(px(1.)))
}

pub fn outlined(id: impl Into<ElementId>, label: impl Into<SharedString>, theme: &Theme, ground: Hsla) -> Stateful<Div> {
    let (press, ink) = (theme.press, theme.ink);
    bare_button(id, label, theme, ground)
        .border_color(theme.edge)
        .hover(move |style| style.bg(press).border_color(ink))
}

pub fn button(id: impl Into<ElementId>, label: impl Into<SharedString>, theme: &Theme, ground: Hsla) -> Stateful<Div> {
    let label = label.into();
    outlined(id, label.clone(), theme, ground).child(label)
}

/// The one thing to do next.
pub fn strong_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    theme: &Theme,
    ground: Hsla,
) -> Stateful<Div> {
    let label = label.into();
    let soft = theme.ink_soft;
    bare_button(id, label.clone(), theme, ground)
        .border_color(theme.ink)
        .bg(theme.ink)
        .text_color(theme.shelf)
        .hover(move |style| style.bg(soft).border_color(soft))
        .child(label)
}

/// Underlined words that do something small.
pub fn link(id: impl Into<ElementId>, label: impl Into<SharedString>, theme: &Theme, ground: Hsla) -> Stateful<Div> {
    let label = label.into();
    let ink = theme.ink;
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(label.clone())
        .tab_index(0)
        .flex_none()
        .text_color(theme.ink_soft)
        .border_b_1()
        .border_color(theme.edge)
        .hover(move |style| style.text_color(ink).border_color(ink))
        .focus_visible(ring(theme, ground))
        .child(label)
}

/// A square button with only an icon.
pub fn icon_button(id: impl Into<ElementId>, label: &'static str, shape: Icon, theme: &Theme, ground: Hsla) -> Stateful<Div> {
    let press = theme.press;
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(label)
        .tab_index(0)
        .flex_none()
        .p(px(6.))
        .rounded(RADIUS)
        .hover(move |style| style.bg(press))
        .focus_visible(ring(theme, ground))
        .child(icon(shape, theme.ink))
}

/// Monospaced words that wrap between words, not at the dashes of an option.
pub fn code_words(command: &str) -> Div {
    div()
        .flex()
        .flex_wrap()
        .font_family(CODE)
        .text_size(SIZE_SMALL)
        // The width of a space in Spline Sans Mono.
        .gap_x(SIZE_SMALL * 0.6)
        .children(text::visible(command).split(' ').map(|word| div().max_w_full().min_h(px(18.)).child(word.to_owned())))
}

/// A path that wraps between folders.
pub fn code_path(path: &str) -> Div {
    let path = text::visible(path);
    div()
        .flex()
        .flex_wrap()
        .font_family(CODE)
        .text_size(SIZE_SMALL)
        .children(text::path_parts(&path).into_iter().map(|part| div().max_w_full().child(part.to_owned())))
}

pub struct Tip(SharedString);

impl Render for Tip {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(window);
        div().pt(px(18.)).pl(px(8.)).child(
            div()
                .px(px(8.))
                .py(px(4.))
                .rounded(RADIUS)
                .bg(theme.ink)
                .text_color(theme.shelf)
                .font_family(TEXT)
                .text_size(SIZE_SMALL)
                .line_height(px(16.))
                .child(self.0.clone()),
        )
    }
}

pub fn tip(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView {
    let text = text.into();
    move |_, cx| cx.new(|_| Tip(text.clone())).into()
}

/// Something that scrolls up and down.
#[derive(Clone)]
pub enum Scroll {
    List(ListState),
    Area(ScrollHandle),
}

impl Scroll {
    fn view(&self) -> Bounds<Pixels> {
        match self {
            Self::List(list) => list.viewport_bounds(),
            Self::Area(area) => area.bounds(),
        }
    }

    /// How far down it is, and how far it can go.
    fn position(&self) -> (Pixels, Pixels) {
        match self {
            Self::List(list) => (-list.scroll_px_offset_for_scrollbar().y, list.max_offset_for_scrollbar().y),
            Self::Area(area) => (-area.offset().y, area.max_offset().y),
        }
    }

    fn set(&self, down: Pixels) {
        match self {
            Self::List(list) => list.set_offset_from_scrollbar(point(px(0.), -down)),
            Self::Area(area) => area.set_offset(point(area.offset().x, -down)),
        }
    }

    fn drag(&self, on: bool) {
        if let Self::List(list) = self {
            if on { list.scrollbar_drag_started() } else { list.scrollbar_drag_ended() }
        }
    }
}

/// A thin scrollbar at the right edge of its parent, which has to be `relative`.
/// `grabbed` keeps where the thumb is held between frames.
pub fn scrollbar(scroll: Scroll, grabbed: Rc<Cell<Option<Pixels>>>, theme: &Theme) -> AnyElement {
    let color = theme.edge;
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, gpui::HitboxBehavior::BlockMouseExceptScroll),
        move |bounds, hitbox, window, _| {
            let (at, most) = scroll.position();
            if most <= px(1.) {
                return;
            }
            let track = bounds.size.height;
            let view = scroll.view().size.height;
            let height = (track * (view / (view + most))).max(px(28.)).min(track);
            let free = track - height;
            let top = bounds.top() + free * (at / most).clamp(0., 1.);
            let thumb = Bounds::new(point(bounds.right() - px(8.), top), size(px(6.), height));
            let hot = grabbed.get().is_some() || hitbox.is_hovered(window);
            window.paint_quad(fill(thumb, color.opacity(if hot { 0.9 } else { 0.5 })).corner_radii(px(3.)));

            window.on_mouse_event({
                let (scroll, grabbed) = (scroll.clone(), grabbed.clone());
                move |event: &gpui::MouseDownEvent, phase, window, cx| {
                    if !phase.bubble() || !hitbox.is_hovered(window) {
                        return;
                    }
                    let hold = event.position.y - thumb.top();
                    if hold < px(0.) || hold > height {
                        // Beside the thumb: bring it here.
                        let to = (event.position.y - height / 2. - bounds.top()) / free.max(px(1.));
                        scroll.set(most * to.clamp(0., 1.));
                        grabbed.set(Some(height / 2.));
                    } else {
                        grabbed.set(Some(hold));
                    }
                    scroll.drag(true);
                    window.refresh();
                    cx.stop_propagation();
                }
            });
            window.on_mouse_event({
                let (scroll, grabbed) = (scroll.clone(), grabbed.clone());
                move |event: &gpui::MouseMoveEvent, phase, window, _| {
                    if let Some(hold) = grabbed.get().filter(|_| phase.bubble()) {
                        let to = (event.position.y - hold - bounds.top()) / free.max(px(1.));
                        scroll.set(most * to.clamp(0., 1.));
                        window.refresh();
                    }
                }
            });
            window.on_mouse_event(move |_: &gpui::MouseUpEvent, _, window, _| {
                if grabbed.take().is_some() {
                    scroll.drag(false);
                    window.refresh();
                }
            });
        },
    )
    .absolute()
    .top_0()
    .bottom_0()
    .right_0()
    .w(px(10.))
    .into_any_element()
}

/// Laid over a control inside a scrolling part: when the control gets the
/// keyboard focus outside the visible part, scrolls it into view, once.
pub fn reveal(focus: &FocusHandle, scroll: Scroll, last: Rc<RefCell<Option<FocusHandle>>>) -> AnyElement {
    let focus = focus.clone();
    canvas(
        move |bounds, window, _| {
            if !focus.is_focused(window) || !window.last_input_was_keyboard() {
                return;
            }
            if last.replace(Some(focus.clone())).as_ref() == Some(&focus) {
                return;
            }
            let view = scroll.view();
            let margin = px(12.);
            let (above, below) = (view.top() + margin - bounds.top(), bounds.bottom() + margin - view.bottom());
            let (at, most) = scroll.position();
            if above > px(0.) {
                scroll.set((at - above).max(px(0.)));
            } else if below > px(0.) {
                scroll.set((at + below).min(most));
            } else {
                return;
            }
            window.on_next_frame(|window, _| window.refresh());
        },
        |_, (), _, _| {},
    )
    .absolute()
    .inset_0()
    .into_any_element()
}
