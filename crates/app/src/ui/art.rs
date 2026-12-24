//! What the sheets and the empty screens are made of: cards, tiles, a burst of
//! confetti, and the drawings. The drawings are painted from shapes in the
//! colours of the theme, so they are sharp at every scale, light and dark.

use std::time::Duration;

use gpui::{
    Animation, AnimationExt, AnyElement, Background, Bounds, BoxShadow, Div, Hsla, IntoElement,
    PathBuilder, Pixels, Point, Window, canvas, div, fill, linear_color_stop, linear_gradient,
    point, prelude::*, px, rgb, size,
};

use super::{
    assets::Icon,
    controls::icon,
    motion,
    theme::{RADIUS, RADIUS_CARD, Theme},
};

pub fn dark(theme: &Theme) -> bool {
    theme.ink.l > 0.5
}

/// The soft shadow under a card.
pub fn lift(theme: &Theme) -> Vec<BoxShadow> {
    let ink: Hsla = if dark(theme) { gpui::black() } else { rgb(0x1a3542).into() };
    let [near, far] = if dark(theme) { [0.35, 0.12] } else { [0.10, 0.06] };
    let shadow =
        |y, blur, alpha| BoxShadow::new(px(0.), px(y), ink.opacity(alpha)).blur_radius(px(blur));
    vec![shadow(1., 2., near), shadow(6., 20., far)]
}

/// Around the card whose commands are running.
pub fn halo(theme: &Theme) -> Vec<BoxShadow> {
    let ring = BoxShadow::new(px(0.), px(0.), theme.done).spread_radius(px(2.5));
    lift(theme).into_iter().chain([ring]).collect()
}

pub fn card(theme: &Theme) -> Div {
    div().rounded(RADIUS_CARD).bg(theme.card).shadow(lift(theme))
}

/// The coloured square that says what something is.
pub fn tile(shape: Icon, [ground, ink]: [Hsla; 2]) -> Div {
    tile_around(icon(shape, ink).size(px(18.))).bg(ground)
}

pub fn tile_around(what: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(38.))
        .rounded(RADIUS)
        .child(what)
}

/// Ground and mark of what is ticked or switched on.
pub fn marked(theme: &Theme) -> [Hsla; 2] {
    if dark(theme) { [theme.done, theme.done_ink] } else { [theme.ink, theme.done] }
}

/// Behind the yellow that shows how far it is.
pub fn track(theme: &Theme) -> Hsla {
    if dark(theme) { gpui::black().opacity(0.45) } else { theme.ink }
}

/// A tile that says it is done, and pops as it appears.
pub fn tick(at: usize, theme: &Theme) -> AnyElement {
    let [ink, ground] = theme.worktree;
    let ink = if dark(theme) { ink } else { gpui::white() };
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(38.))
        .with_animation(
            ("tick", at),
            Animation::new(Duration::from_millis(320)).with_easing(motion::land),
            move |place, t| {
                place.child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .size(px(38. * t.max(0.)))
                        .rounded(RADIUS * t.max(0.))
                        .bg(ground)
                        .child(icon(Icon::Check, ink).size(px(20. * t.max(0.)))),
                )
            },
        )
        .into_any_element()
}

/// Draws in units of its own, placed and scaled into the window.
pub struct Pen<'a> {
    window: &'a mut Window,
    at: Point<Pixels>,
    scale: f32,
}

type Spot = (f32, f32);

impl<'a> Pen<'a> {
    pub fn new(bounds: Bounds<Pixels>, scale: f32, window: &'a mut Window) -> Self {
        Self { window, at: bounds.origin, scale }
    }

    fn spot(&self, (x, y): Spot) -> Point<Pixels> {
        self.at + point(px(x * self.scale), px(y * self.scale))
    }

    fn bounds(&self, (x, y): Spot, (width, height): Spot) -> Bounds<Pixels> {
        let extent = size(px(width * self.scale), px(height * self.scale));
        Bounds::new(self.spot((x, y)), extent)
    }

    /// An upright box with round corners.
    pub fn block(&mut self, at: Spot, extent: Spot, round: f32, color: impl Into<Background>) {
        let quad = fill(self.bounds(at, extent), color).corner_radii(px(round * self.scale));
        self.window.paint_quad(quad);
    }

    pub fn dot(&mut self, (x, y): Spot, radius: f32, color: impl Into<Background>) {
        self.block((x - radius, y - radius), (radius * 2., radius * 2.), radius, color);
    }

    /// Any flat shape with its corners rounded off.
    pub fn shape(&mut self, corners: &[Spot], round: f32, color: impl Into<Background>) {
        let mut path = PathBuilder::fill();
        let count = corners.len();
        for (ix, corner) in corners.iter().enumerate() {
            let near = |other: Spot| {
                let (x, y) = (other.0 - corner.0, other.1 - corner.1);
                let length = x.hypot(y).max(0.001);
                let step = round.min(length / 2.) / length;
                self.spot((corner.0 + x * step, corner.1 + y * step))
            };
            let before = near(corners[(ix + count - 1) % count]);
            let after = near(corners[(ix + 1) % count]);
            if ix == 0 {
                path.move_to(before);
            } else {
                path.line_to(before);
            }
            path.curve_to(after, self.spot(*corner));
        }
        path.close();
        if let Ok(path) = path.build() {
            self.window.paint_path(path, color);
        }
    }

    /// A line through the spots, with soft ends.
    pub fn line(&mut self, spots: &[Spot], width: f32, color: Hsla) {
        let mut path = PathBuilder::stroke(px(width * self.scale));
        path.style = gpui::PathStyle::Stroke(gpui::StrokeOptions {
            line_width: width * self.scale,
            line_cap: gpui::LineCap::Round,
            line_join: gpui::LineJoin::Round,
            ..Default::default()
        });
        for (ix, spot) in spots.iter().enumerate() {
            if ix == 0 { path.move_to(self.spot(*spot)) } else { path.line_to(self.spot(*spot)) }
        }
        if let Ok(path) = path.build() {
            self.window.paint_path(path, color);
        }
    }

    fn ring(&mut self, center: Spot, radius: f32, width: f32, color: Hsla) {
        let spots: Vec<Spot> = (0..=48)
            .map(|step| {
                let angle = step as f32 / 48. * std::f32::consts::TAU;
                (center.0 + radius * angle.cos(), center.1 + radius * angle.sin())
            })
            .collect();
        self.line(&spots, width, color);
    }

    /// A star with four points that stands for "clean".
    pub fn sparkle(&mut self, (x, y): Spot, radius: f32, color: Hsla) {
        if radius < 0.3 {
            return;
        }
        let mut path = PathBuilder::fill();
        let tips = [(0., -1.), (1., 0.), (0., 1.), (-1., 0.)];
        path.move_to(self.spot((x, y - radius)));
        for (right, down) in [tips[1], tips[2], tips[3], tips[0]] {
            path.curve_to(self.spot((x + right * radius, y + down * radius)), self.spot((x, y)));
        }
        path.close();
        if let Ok(path) = path.build() {
            self.window.paint_path(path, color);
        }
        self.dot((x, y), radius * 0.24, color);
    }
}

/// The corners of a box turned by `angle` around its middle.
pub fn turned((x, y): Spot, (width, height): Spot, angle: f32) -> [Spot; 4] {
    let (sin, cos) = angle.sin_cos();
    [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)].map(|(right, down)| {
        let (right, down) = (right * width, down * height);
        (x + right * cos - down * sin, y + right * sin + down * cos)
    })
}

/// One burst over what the person got back, clear of what went wrong above
/// it, and nothing once it is over.
pub fn confetti(theme: &Theme) -> impl IntoElement + use<> {
    let colors = [
        theme.done,
        theme.worktree[1],
        theme.done,
        theme.process[1],
        theme.container[1],
        theme.volume[1],
    ];
    div().absolute().inset_0().with_animation(
        "confetti",
        Animation::new(Duration::from_millis(1600)),
        move |place, t| {
            if t >= 1. {
                return place;
            }
            place.child(
                canvas(
                    |_, _, _| {},
                    move |bounds, (), window, _| {
                        burst(
                            &mut Pen::new(bounds, 1., window),
                            f32::from(bounds.size.width),
                            t,
                            &colors,
                        )
                    },
                )
                .size_full(),
            )
        },
    )
}

fn burst(pen: &mut Pen, width: f32, t: f32, colors: &[Hsla]) {
    const PIECES: usize = 64;
    for ix in 0..PIECES {
        // The same for every burst, and spread well enough.
        let chance = |salt: f32| ((ix as f32 * 12.9898 + salt).sin() * 43758.547).fract().abs();
        let (side, up, turn, weight) = (chance(1.), chance(2.), chance(3.), chance(4.));
        let out = 1. - (1. - t).powi(3);
        let x = width * (0.5 + (side - 0.5) * (0.15 + 0.8 * out));
        // Not all as fast, or they would come down as one line.
        let y = 130. - (20. + 150. * up) * out + (190. + 230. * weight) * t * t;
        let seen = 1. - ((t - 0.65) / 0.35).clamp(0., 1.);
        let color = colors[ix % colors.len()].opacity(seen);
        let angle = turn * 6. + t * (4. + 8. * side);
        if ix % 3 == 0 {
            pen.dot((x, y), 3.5, color);
        } else {
            // Turning over in the air makes it look narrower.
            let flat = 0.35 + 0.65 * (angle * 1.7).cos().abs();
            pen.shape(&turned((x, y), (10., 6. * flat), angle), 1.5, color);
        }
    }
}

/// How the fridge stands there.
#[derive(Clone, Copy, PartialEq)]
pub enum Scene {
    /// Closed, with a question on a note.
    Asking,
    /// Its door opens a bit and closes again.
    Peeking,
    /// Open, lit and empty.
    Clean,
    /// Open a bit; not everything can be seen.
    Ajar,
    /// Closed, and its plug is out.
    Unplugged,
}

pub const FRIDGE: Spot = (260., 200.);

/// The fridge, `scale` times 260 by 200. `t` runs from 0 to 1 as it moves.
pub fn fridge(
    scene: Scene,
    t: f32,
    scale: f32,
    theme: &Theme,
) -> impl IntoElement + Styled + use<> {
    let theme = *theme;
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            draw_fridge(&mut Pen::new(bounds, scale, window), scene, t, &theme)
        },
    )
    .w(px(FRIDGE.0 * scale))
    .h(px(FRIDGE.1 * scale))
}

fn draw_fridge(pen: &mut Pen, scene: Scene, t: f32, theme: &Theme) {
    let dark = theme.ink.l > 0.5;
    let color = |light: u32, night: u32| -> Hsla { rgb(if dark { night } else { light }).into() };
    let (shell, side) = (color(0x9ccbf0, 0x5b93c2), color(0x6fabdd, 0x3f719b));
    let (inner, warm) = (color(0xffffff, 0xe9f1f4), color(0xffeeb0, 0xffe494));
    let (foot, shelf) = (color(0x2f4a5a, 0x2c4756), color(0xc6dcec, 0xb4cad9));
    let shadow = gpui::black().opacity(if dark { 0.25 } else { 0.07 });

    // How far the door is open, as an angle.
    let (angle, light): (f32, f32) = match scene {
        Scene::Asking | Scene::Unplugged => (0., 0.),
        Scene::Peeking => {
            let open = (t * std::f32::consts::PI).sin().powf(0.7);
            (0.95 * open, open)
        }
        Scene::Clean => (2.12 * t, ((t - 0.3) / 0.3).clamp(0., 1.)),
        Scene::Ajar => (0.75, 0.7),
    };

    let (left, right, top, bottom) = (76., 176., 14., 184.);
    pen.dot((126., 98.), 96., theme.card);
    pen.block((left - 34., bottom + 5.), (188., 9.), 4.5, shadow);
    if light > 0. {
        // Light on the floor in front of it.
        let near = warm.opacity(light * if dark { 0.30 } else { 0.85 });
        let spill = linear_gradient(
            180.,
            linear_color_stop(near, 0.),
            linear_color_stop(warm.opacity(0.), 1.),
        );
        let reach = 34. * (1. - angle.cos()).min(1.);
        pen.shape(
            &[
                (left + 8., bottom - 2.),
                (right - 4., bottom - 2.),
                (right + 6., bottom + 16.),
                (left - reach, bottom + 16.),
            ],
            2.,
            spill,
        );
    }
    pen.block((left + 12., bottom - 4.), (12., 12.), 3., foot);
    pen.block((right - 24., bottom - 4.), (12., 12.), 3., foot);
    pen.block((left, top), (right - left, bottom - top), 18., side);

    if angle > 0. {
        let glow = linear_gradient(
            180.,
            linear_color_stop(inner.blend(warm.opacity(light)), 0.),
            linear_color_stop(inner, 0.75),
        );
        let (x, y) = (left + 7., top + 7.);
        pen.block((x, y), (86., 156.), 12., glow);
        let beam = [(x + 34., y + 5.), (x + 52., y + 5.), (x + 70., y + 48.), (x + 16., y + 48.)];
        pen.shape(&beam, 3., color(0xffe680, 0xffd970).opacity(0.55 * light));
        pen.block((x + 32., y), (22., 7.), 3.5, color(0xffd02e, 0xffd02e).opacity(light.max(0.25)));
        for down in [48., 84.] {
            pen.block((x + 3., y + down), (80., 4.), 2., shelf);
        }
        // The drawer for vegetables.
        pen.block((x + 3., y + 118.), (80., 4.), 2., shelf);
        pen.block((x + 7., y + 125.), (72., 25.), 7., shelf.opacity(0.6));
        pen.block((x + 31., y + 131.), (24., 4.), 2., inner.opacity(0.9));
    }

    // The door turns on the right edge, towards whoever looks.
    let far = right - (right - left) * angle.cos();
    let grow = 11. * angle.sin();
    let door = [(far, top - grow), (right, top), (right, bottom), (far, bottom + grow)];
    let door = if far > right { [door[1], door[0], door[3], door[2]] } else { door };
    let along = |share: f32, down: f32| {
        // A spot on the door: from the hinge outwards, from its top down.
        let x = right + (far - right) * share;
        let grow = grow * share;
        (x, top - grow + (bottom - top + 2. * grow) * down)
    };
    let round = 16. * angle.cos().abs().clamp(0.25, 1.);
    if far <= right {
        pen.shape(&door, round, shell);
        if angle > 0.02 {
            // The thickness of the door catches the light.
            pen.line(&[along(1., 0.10), along(1., 0.90)], 3.5, inner.opacity(0.9));
        }
        pen.line(&[along(0.12, 0.30), along(0.90, 0.30)], 2., side);
        for (from, to) in [(0.15, 0.24), (0.37, 0.52)] {
            pen.line(&[along(0.87, from), along(0.87, to)], 5.5, theme.done);
        }
        // A shine along the top.
        pen.line(&[along(0.22, 0.055), along(0.62, 0.055)], 3., gpui::white().opacity(0.45));
    } else {
        pen.shape(&door, round, side);
        let lining = [along(0.08, 0.04), along(0.90, 0.04), along(0.90, 0.96), along(0.08, 0.96)];
        pen.shape(&lining, 6., inner);
        for down in [0.32, 0.58, 0.84] {
            let rack = [
                along(0.10, down - 0.075),
                along(0.88, down - 0.075),
                along(0.88, down),
                along(0.10, down),
            ];
            pen.shape(&rack, 3., shelf.opacity(0.7));
        }
    }

    match scene {
        Scene::Asking => {
            let (x, y) = (right - 40., top + 98.);
            pen.block((x - 22., y - 20.), (44., 44.), 13., shadow);
            pen.block((x - 22., y - 22.), (44., 44.), 13., theme.done);
            let mark: Vec<Spot> = (0..=16)
                .map(|step| {
                    let angle = std::f32::consts::PI * (1.0 + 1.42 * step as f32 / 16.);
                    (x + 6.6 * angle.cos(), y - 5. + 6.6 * angle.sin())
                })
                .chain([(x, y + 4.5)])
                .collect();
            pen.line(&mark, 3.8, theme.done_ink);
            pen.dot((x, y + 11.2), 2.4, theme.done_ink);
        }
        Scene::Clean => {
            let pop = |from: f32| {
                let t = ((t - from) / 0.25).clamp(0., 1.);
                t + (t * std::f32::consts::PI).sin() * 0.3
            };
            pen.sparkle((left + 26., top + 40.), 9. * pop(0.55), theme.done);
            pen.sparkle((left + 72., top + 76.), 6. * pop(0.65), theme.done);
            pen.sparkle((left - 22., top + 22.), 11. * pop(0.7), theme.done);
            pen.sparkle((left - 38., top + 58.), 5.5 * pop(0.75), theme.done);
            pen.sparkle((right + 72., top + 2.), 7. * pop(0.75), theme.done);
        }
        Scene::Unplugged => {
            let cord: Vec<Spot> = (0..=24)
                .map(|step| {
                    let t = step as f32 / 24.;
                    (right - 2. + 46. * t, bottom - 12. + 14. * (t * 5.2).sin().abs() * (1. - t))
                })
                .collect();
            pen.line(&cord, 3., theme.edge);
            let (x, y) = (right + 44., bottom - 18.);
            pen.block((x, y), (15., 13.), 4., theme.done);
            pen.line(&[(x + 15., y + 3.5), (x + 21., y + 3.5)], 2.2, theme.edge);
            pen.line(&[(x + 15., y + 9.5), (x + 21., y + 9.5)], 2.2, theme.edge);
        }
        Scene::Peeking | Scene::Ajar => {}
    }
}

/// Rows with nothing in them, and the glass that looks at them.
pub fn looked_for(theme: &Theme) -> impl IntoElement + Styled + use<> {
    let theme = *theme;
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            let mut pen = Pen::new(bounds, 1., window);
            let shadow = gpui::black().opacity(if dark(&theme) { 0.25 } else { 0.06 });
            let rows =
                [(34., 6., theme.worktree), (20., 50., theme.process), (34., 94., theme.volume)];
            for (x, y, [ground, ink]) in rows {
                let quiet = theme.pill_unknown[0];
                pen.block((x, y + 3.), (188., 38.), 12., shadow);
                pen.block((x, y), (188., 38.), 12., theme.card);
                pen.block((x + 8., y + 8.), (22., 22.), 7., ground);
                pen.dot((x + 19., y + 19.), 3.6, ink);
                pen.block((x + 40., y + 10.), (66., 7.), 3.5, quiet);
                pen.block((x + 40., y + 22.), (42., 6.), 3., quiet);
            }
            let (glass, lens) = (theme.container[0], (166., 70.));
            pen.line(&[(188., 92.), (212., 116.)], 12., theme.done);
            pen.line(&[(186., 90.), (190., 94.)], 6., theme.ink);
            pen.dot(lens, 29., glass);
            pen.ring(lens, 29., 5.5, theme.ink);
            let glint: Vec<Spot> = (0..=8)
                .map(|step| {
                    let angle = 3.4 + 0.12 * step as f32;
                    (lens.0 + 19. * angle.cos(), lens.1 + 19. * angle.sin())
                })
                .collect();
            pen.line(&glint, 3.5, theme.card);
        },
    )
    .w(px(240.))
    .h(px(140.))
}
