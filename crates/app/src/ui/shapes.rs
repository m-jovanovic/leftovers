//! What GPUI has no element for: circles cut off by round corners, and a part
//! that unfolds to its full height.

use gpui::{
    AnyElement, App, AvailableSpace, Bounds, Canvas, ContentMask, Element, ElementId,
    GlobalElementId, Hsla, InspectorElementId, LayoutId, PathBuilder, Pixels, Point, Style, Window,
    canvas, point, px, relative, size,
};

/// A soft circle in a card with round corners. `middle` counts from the top
/// right corner of the card, leftwards and down.
pub fn circle(middle: Point<Pixels>, radius: Pixels, corner: Pixels, color: Hsla) -> Canvas<()> {
    canvas(
        |_, _, _| (),
        move |card, (), window, _| {
            let middle = point(card.right() - middle.x, card.top() + middle.y);
            if let Some(outline) = cut_circle(middle, radius, corner, card) {
                let mut path = PathBuilder::fill();
                path.add_polygon(&outline, true);
                if let Ok(path) = path.build() {
                    window.paint_path(path, color);
                }
            }
        },
    )
}

/// The part of a circle inside a card, as seen from a point in both.
fn cut_circle(
    middle: Point<Pixels>,
    radius: Pixels,
    corner: Pixels,
    card: Bounds<Pixels>,
) -> Option<Vec<Point<Pixels>>> {
    let (radius, corner) = (f32::from(radius), f32::from(corner));
    let half = (f32::from(card.size.width) / 2., f32::from(card.size.height) / 2.);
    let inside = |x: f32, y: f32| {
        let from = card.center();
        let x = ((x - f32::from(from.x)).abs() - half.0 + corner).max(0.);
        let y = ((y - f32::from(from.y)).abs() - half.1 + corner).max(0.);
        x.hypot(y) <= corner
    };
    let (x, y) = (f32::from(middle.x), f32::from(middle.y));
    // The nearest point well inside the card.
    let eye = (
        x.clamp(f32::from(card.left()) + corner, f32::from(card.right()) - corner),
        y.clamp(f32::from(card.top()) + corner, f32::from(card.bottom()) - corner),
    );
    if (eye.0 - x).hypot(eye.1 - y) >= radius {
        return None;
    }
    let outline = (0..180).map(|step| {
        let (sin, cos) = (step as f32 / 180. * std::f32::consts::TAU).sin_cos();
        let (mut near, mut far) = (0., radius * 2.);
        for _ in 0..14 {
            let mid = (near + far) / 2.;
            let at = (eye.0 + cos * mid, eye.1 + sin * mid);
            if (at.0 - x).hypot(at.1 - y) <= radius && inside(at.0, at.1) {
                near = mid;
            } else {
                far = mid;
            }
        }
        point(px(eye.0 + cos * near), px(eye.1 + sin * near))
    });
    Some(outline.collect())
}

/// Shows the top part of its child, `share` of the height.
pub struct Unfold {
    pub child: AnyElement,
    pub width: Pixels,
    pub share: f32,
}

impl Element for Unfold {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let room = size(AvailableSpace::Definite(self.width), AvailableSpace::MinContent);
        let whole = self.child.layout_as_root(room, window, cx).height;
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = (whole * self.share).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            self.child.prepaint_at(bounds.origin, window, cx);
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            self.child.paint(window, cx);
        });
    }
}
