//! A title bar for desktops that leave it to the app, such as GNOME on
//! Wayland. Everywhere else this draws nothing.

use gpui::{
    Context, Decorations, Entity, IntoElement, MouseButton, Render, ResizeEdge, Window,
    WindowAppearance, WindowControlArea, div, prelude::*, px, rgb,
};

use crate::ui::MainView;

pub struct Frame {
    main: Entity<MainView>,
}

impl Frame {
    pub fn new(main: Entity<MainView>) -> Self {
        Self { main }
    }
}

impl Render for Frame {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let frame = div().size_full().flex().flex_col();
        let Decorations::Client { tiling } = window.window_decorations() else {
            return frame.child(self.main.clone());
        };
        frame
            .relative()
            .child(bar(window))
            .child(div().flex_1().min_h_0().child(self.main.clone()))
            .when(!tiling.is_tiled(), |frame| frame.children(EDGES.map(edge)))
    }
}

fn bar(window: &Window) -> impl IntoElement {
    let dark =
        matches!(window.appearance(), WindowAppearance::Dark | WindowAppearance::VibrantDark);
    let (ground, ink, pressed) =
        if dark { (0x2a3a44, 0xe9f0f3, 0x35474f) } else { (0xdbe4e9, 0x14242d, 0xc9d5db) };
    let controls = window.window_controls();
    let button = |id: &'static str, sign: &'static str| {
        div()
            .id(id)
            .w(px(36.))
            .h_full()
            .flex()
            .items_center()
            .justify_center()
            .hover(move |button| button.bg(rgb(pressed)))
            // Pressing a button does not move the window.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(sign)
    };

    div()
        .id("title-bar")
        .h(px(32.))
        .flex_none()
        .flex()
        .items_center()
        .pl(px(12.))
        .bg(rgb(ground))
        .text_color(rgb(ink))
        .text_size(px(13.))
        .window_control_area(WindowControlArea::Drag)
        .on_mouse_down(MouseButton::Left, |event, window, _| {
            if event.click_count == 2 {
                window.zoom_window();
            } else {
                window.start_window_move();
            }
        })
        .on_mouse_down(MouseButton::Right, |event, window, _| {
            window.show_window_menu(event.position);
        })
        .child(div().flex_1().child("Leftovers"))
        .when(controls.minimize, |bar| {
            bar.child(
                button("minimize", "\u{2013}").on_click(|_, window, _| window.minimize_window()),
            )
        })
        .child(button("close", "\u{00d7}").on_click(|_, window, _| window.remove_window()))
}

/// Corners last, so that they lie on top of the sides.
const EDGES: [ResizeEdge; 8] = [
    ResizeEdge::Top,
    ResizeEdge::Bottom,
    ResizeEdge::Left,
    ResizeEdge::Right,
    ResizeEdge::TopLeft,
    ResizeEdge::TopRight,
    ResizeEdge::BottomLeft,
    ResizeEdge::BottomRight,
];

/// A thin strip to resize the window with.
fn edge(edge: ResizeEdge) -> impl IntoElement {
    let (side, corner) = (px(4.), px(10.));
    let strip = div().absolute();
    let strip = match edge {
        ResizeEdge::Top => strip.top_0().left_0().right_0().h(side).cursor_ns_resize(),
        ResizeEdge::Bottom => strip.bottom_0().left_0().right_0().h(side).cursor_ns_resize(),
        ResizeEdge::Left => strip.left_0().top_0().bottom_0().w(side).cursor_ew_resize(),
        ResizeEdge::Right => strip.right_0().top_0().bottom_0().w(side).cursor_ew_resize(),
        ResizeEdge::TopLeft => strip.top_0().left_0().size(corner).cursor_nwse_resize(),
        ResizeEdge::TopRight => strip.top_0().right_0().size(corner).cursor_nesw_resize(),
        ResizeEdge::BottomLeft => strip.bottom_0().left_0().size(corner).cursor_nesw_resize(),
        ResizeEdge::BottomRight => strip.bottom_0().right_0().size(corner).cursor_nwse_resize(),
    };
    strip.occlude().on_mouse_down(MouseButton::Left, move |_, window, cx| {
        cx.stop_propagation();
        window.start_window_resize(edge);
    })
}

#[cfg(test)]
mod tests {
    use gpui::{Modifiers, TestAppContext, Tiling, point, size};

    use super::*;
    use crate::sample;

    #[gpui::test]
    fn draws_a_bar_only_where_the_desktop_does_not(cx: &mut TestAppContext) {
        cx.update(crate::ui::init);
        let store = cx.new(|cx| sample::store("default", cx));
        let (_, cx) = cx.add_window_view(|window, cx| {
            let main = cx.new(|cx| MainView::new(store, window, cx));
            Frame::new(main)
        });
        cx.simulate_resize(size(px(880.), px(640.)));
        cx.run_until_parked();
        let top = |cx: &mut gpui::VisualTestContext| {
            cx.run_until_parked();
            cx.debug_bounds("review-all").expect("it is on screen").top()
        };
        let before = top(cx);
        let window = cx.windows()[0];
        for tiling in [Tiling::tiled(), Tiling::default()] {
            cx.simulate_window_decorations_change(window, Decorations::Client { tiling });
            assert_eq!(top(cx), before + px(32.));
        }
        // The very corner resizes, right below it is the button.
        cx.simulate_click(point(px(862.), px(16.)), Modifiers::none());
        cx.run_until_parked();
        assert!(cx.windows().is_empty(), "it is closed");
    }
}
