//! Small pieces shared by the whole window.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

use gpui::{
    AnyElement, AnyView, App, Bounds, BoxShadow, Context, Div, ElementId, FocusHandle, FontWeight,
    Hsla, Pixels, Role, ScrollHandle, SharedString, Stateful, StyleRefinement, Svg,
    TimedTransformation, Transformation, Window, canvas, div, fill, point, prelude::*, px, size,
    svg,
};

use super::{
    art,
    assets::Icon,
    long_list::LongList,
    text,
    theme::{
        CODE, CONTROL, CONTROL_SMALL, ICON, ICON_ROOM, LINE_PROJECT, RADIUS, RADIUS_MARK,
        RADIUS_SMALL, SIZE_NAME, SIZE_PROJECT, SIZE_SMALL, SPACE_4, SPACE_8, SPACE_12, SPACE_16,
        SPACE_20, TEXT, Theme,
    },
};

pub fn icon(icon: Icon, color: Hsla) -> Svg {
    svg().path(icon.path()).size(ICON).flex_none().text_color(color)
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
pub fn ring(
    theme: &Theme,
    ground: Hsla,
) -> impl FnOnce(StyleRefinement) -> StyleRefinement + use<> {
    let shadow = |color, spread| BoxShadow::new(px(0.), px(0.), color).spread_radius(px(spread));
    let rings = vec![shadow(theme.ink, 4.), shadow(ground, 2.)];
    move |style| style.shadow(rings)
}

/// The same inside the edges, for rows that touch the window.
pub fn inner_ring(theme: &Theme) -> impl FnOnce(StyleRefinement) -> StyleRefinement + use<> {
    let line = BoxShadow::new(px(0.), px(0.), theme.ink).spread_radius(px(2.)).inset();
    move |style| style.shadow(vec![line])
}

/// Where every control starts. Tests find it by its id.
pub fn named(id: impl Into<ElementId>) -> Stateful<Div> {
    let id = id.into();
    div().id(id.clone()).debug_selector(move || id.to_string())
}

/// What everything that can be pressed has in common, on `ground`.
fn pressable(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    theme: &Theme,
    ground: Hsla,
) -> Stateful<Div> {
    named(id)
        .role(Role::Button)
        .aria_label(label)
        .tab_index(0)
        .flex_none()
        .cursor_pointer()
        .focus_visible(ring(theme, ground))
}

/// A button without its text, on `ground`.
fn bare_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    theme: &Theme,
    ground: Hsla,
) -> Stateful<Div> {
    pressable(id, label, theme, ground)
        .relative()
        .flex()
        .items_center()
        .justify_center()
        .gap(SPACE_8)
        .h(CONTROL)
        .px(SPACE_16)
        .border_1()
        .rounded(RADIUS)
        .font_weight(gpui::FontWeight::MEDIUM)
        .whitespace_nowrap()
        .active(|style| style.top(px(1.)))
}

/// A button with a `line` around it and nothing behind it, for what went wrong.
pub fn button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    line: Hsla,
    theme: &Theme,
    ground: Hsla,
) -> Stateful<Div> {
    let label = label.into();
    bare_button(id, label.clone(), theme, ground)
        .border_color(line)
        .hover(move |style| style.bg(line.opacity(0.1)))
        .child(label)
}

/// Underlined words that do something small.
pub fn link(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    theme: &Theme,
    ground: Hsla,
) -> Stateful<Div> {
    let label = label.into();
    let ink = theme.ink;
    pressable(id, label.clone(), theme, ground)
        .text_color(theme.ink_soft)
        .border_b_1()
        .border_color(theme.edge)
        .hover(move |style| style.text_color(ink).border_color(ink))
        .child(label)
}

/// A square button with only an icon.
pub fn icon_button(
    id: impl Into<ElementId>,
    label: &'static str,
    shape: Icon,
    theme: &Theme,
    ground: Hsla,
) -> Stateful<Div> {
    let press = theme.press;
    pressable(id, label, theme, ground)
        .relative()
        .p(ICON_ROOM)
        .rounded(RADIUS_SMALL)
        .hover(move |style| style.bg(press))
        .active(|style| style.top(px(1.)))
        .child(icon(shape, theme.ink))
}

/// A ground for something to copy, with room for a small button on the right.
/// What is in it gets `LINE_ROOM` above and below.
pub fn block(theme: &Theme) -> Div {
    div()
        .flex()
        .items_start()
        .gap(SPACE_8)
        .pl(SPACE_12)
        .pr(SPACE_4)
        .py(SPACE_4)
        .rounded(RADIUS)
        .bg(theme.ground)
}

/// Something to know first, or that went wrong, in its own colours.
pub fn notice([ground, ink]: [Hsla; 2]) -> Div {
    div().px(SPACE_12).py(SPACE_8).rounded(RADIUS).bg(ground).text_color(ink)
}

/// A box to tick, `line` around it while it is empty.
pub fn tick_box(on: bool, line: Hsla, theme: &Theme) -> Div {
    let [ground, ink] = art::marked(theme);
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(20.))
        .border_2()
        .rounded(RADIUS_MARK)
        .map(|tick| {
            if on {
                tick.bg(ground).border_color(ground).child(icon(Icon::Check, ink))
            } else {
                tick.bg(theme.field).border_color(line)
            }
        })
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
        .children(
            text::visible(command)
                .split(' ')
                .map(|word| div().max_w_full().min_h(px(18.)).child(word.to_owned())),
        )
}

/// A path that wraps between folders.
pub fn code_path(path: &str) -> Div {
    let path = text::visible(path);
    div().flex().flex_wrap().font_family(CODE).text_size(SIZE_SMALL).children(
        path.split_inclusive(['/', '\\']).map(|part| div().max_w_full().child(part.to_owned())),
    )
}

pub struct Tip(SharedString);

impl Render for Tip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(window, cx);
        let name = format!("tip: {}", self.0);
        div().debug_selector(|| name).pt(SPACE_16).pl(SPACE_8).child(
            div()
                .px(SPACE_8)
                .py(SPACE_4)
                .rounded(RADIUS_SMALL)
                .bg(theme.ink)
                .text_color(theme.card)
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
    List(LongList),
    Area(ScrollHandle),
}

impl Scroll {
    fn view(&self) -> Bounds<Pixels> {
        match self {
            Self::List(list) => list.state.viewport_bounds(),
            Self::Area(area) => area.bounds(),
        }
    }

    /// How far down it is, and how far it can go.
    fn position(&self) -> (Pixels, Pixels) {
        match self {
            Self::List(list) => list.position(),
            Self::Area(area) => (-area.offset().y, area.max_offset().y),
        }
    }

    fn set(&self, down: Pixels) {
        match self {
            Self::List(list) => list.scroll_to(down),
            Self::Area(area) => area.set_offset(point(area.offset().x, -down)),
        }
    }
}

/// A thin scrollbar at the right edge of its parent, which has to be `relative`.
/// `grabbed` keeps where the thumb is held between frames.
pub fn scrollbar(scroll: Scroll, grabbed: Rc<Cell<Option<Pixels>>>, theme: &Theme) -> AnyElement {
    let color = theme.edge;
    canvas(
        |bounds, window, _| {
            window.insert_hitbox(bounds, gpui::HitboxBehavior::BlockMouseExceptScroll)
        },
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
            window.paint_quad(
                fill(thumb, color.opacity(if hot { 0.9 } else { 0.5 })).corner_radii(px(3.)),
            );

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
pub fn reveal(
    focus: &FocusHandle,
    scroll: Scroll,
    last: Rc<RefCell<Option<FocusHandle>>>,
) -> AnyElement {
    let focus = focus.clone();
    canvas(
        move |bounds, window, _| {
            if !focus.is_focused(window) || !window.last_input_was_keyboard() {
                return;
            }
            if last.replace(Some(focus.clone())).as_ref() == Some(&focus) {
                return;
            }
            let margin = px(12.);
            if let Scroll::List(_) = scroll {
                // It cannot be asked while it draws its lines, but does this itself.
                window.request_autoscroll(bounds.dilate(margin));
                return;
            }
            let view = scroll.view();
            let (above, below) =
                (view.top() + margin - bounds.top(), bounds.bottom() + margin - view.bottom());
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

/// Soft words that do something small, without a line under them.
pub fn quiet(id: impl Into<ElementId>, words: &'static str, theme: &Theme) -> Stateful<Div> {
    let (ink, chip) = (theme.ink, theme.chip);
    pressable(id, words, theme, theme.ground)
        .px(SPACE_8)
        .mr(-SPACE_8)
        .rounded_full()
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(theme.ink_soft)
        .hover(move |style| style.text_color(ink).bg(chip))
        .child(words)
}

/// A button on the ground, still without a colour.
pub fn bare_pill(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    theme: &Theme,
) -> Stateful<Div> {
    bare_button(id, label, theme, theme.ground).px(SPACE_12).border_0()
}

/// For the menus and what stands beside them. `on` when it holds something back.
pub fn chip(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on: bool,
    theme: &Theme,
) -> Stateful<Div> {
    let (ink, chip) = (theme.ink, theme.chip_hover);
    let pill = bare_pill(id, label, theme).shadow(theme.soft_shadow());
    if on {
        pill.bg(ink).text_color(theme.ground)
    } else {
        pill.bg(theme.chip)
            .text_color(theme.ink_soft)
            .hover(move |style| style.bg(chip).text_color(ink))
    }
}

/// One of a few choices side by side, on a ground they share.
pub fn segment(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on: bool,
    theme: &Theme,
) -> Stateful<Div> {
    let (ink, press) = (theme.ink, theme.press);
    let part = bare_pill(id, label, theme).h(CONTROL_SMALL).rounded(RADIUS_SMALL);
    if on {
        part.bg(ink).text_color(theme.ground)
    } else {
        part.text_color(theme.ink_soft).hover(move |style| style.bg(press).text_color(ink))
    }
}

/// A chip with only an icon.
pub fn icon_chip(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    shape: gpui::Svg,
    theme: &Theme,
) -> Stateful<Div> {
    chip(id, label, false, theme).w(CONTROL).px_0().child(shape)
}

/// On a button that shows the commands once the first scan is done.
pub const CHECKING: &str = "Checking first…";

/// The dark one on the banner. It only ever opens the commands.
pub fn clean_up_button(
    id: impl Into<ElementId>,
    words: impl Into<SharedString>,
    theme: &Theme,
) -> Stateful<Div> {
    let words = words.into();
    let ink = theme.done_ink;
    let lit = ink.blend(gpui::white().opacity(0.14));
    let rings = vec![
        BoxShadow::new(px(0.), px(0.), ink).spread_radius(px(4.)),
        BoxShadow::new(px(0.), px(0.), theme.hero[1]).spread_radius(px(2.)),
    ];
    bare_pill(id, words.clone(), theme)
        .h(px(44.))
        .px(SPACE_20)
        .bg(ink)
        .text_color(gpui::white())
        .text_size(SIZE_NAME)
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .hover(move |style| style.bg(lit))
        .focus_visible(move |style| style.shadow(rings))
        .child(words)
}

/// A soft button without a line around it, for sheets and empty screens.
pub fn soft_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    theme: &Theme,
) -> Stateful<Div> {
    let label = label.into();
    let press = theme.press;
    bare_soft(id, label.clone(), theme).hover(move |style| style.bg(press)).child(label)
}

/// The same without its text, and without an answer to the mouse.
pub fn bare_soft(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    theme: &Theme,
) -> Stateful<Div> {
    rounded_button(id, label.into(), theme).bg(theme.chip).border_color(theme.line)
}

/// The yellow one: what the screen is there for.
pub fn main_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    theme: &Theme,
) -> Stateful<Div> {
    let label = label.into();
    let lit = theme.done.blend(gpui::white().opacity(0.3));
    rounded_button(id, label.clone(), theme)
        .bg(theme.done)
        .border_color(theme.done)
        .text_color(theme.done_ink)
        .hover(move |style| style.bg(lit).border_color(lit))
        .child(label)
}

fn rounded_button(id: impl Into<ElementId>, label: SharedString, theme: &Theme) -> Stateful<Div> {
    bare_button(id, label, theme, theme.card).font_weight(gpui::FontWeight::SEMIBOLD)
}

/// The heading above one part of a sheet.
pub fn section_title(title: &'static str) -> Stateful<Div> {
    div()
        .id(title)
        .role(Role::Heading)
        .aria_level(3)
        .aria_label(title)
        .font_weight(FontWeight::BOLD)
        .text_size(SIZE_PROJECT)
        .line_height(LINE_PROJECT)
        .child(title)
}
