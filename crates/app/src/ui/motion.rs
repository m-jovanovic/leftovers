//! Short movements. Each one runs once, from a moment that the window
//! remembers, and asks for frames only until it is over.

use std::time::{Duration, Instant};

use gpui::{App, Window};

/// Rows come in one after another.
const SETTLE: Duration = Duration::from_millis(260);
const STAGGER: Duration = Duration::from_millis(24);
/// Whatever comes after these settles with the last of them.
const STAGGERED: usize = 10;

/// How far along something is that began at `start`: 0 at first, 1 when it is
/// over. Asks for the next frame in between.
pub fn progress(start: Option<Instant>, length: Duration, window: &Window, cx: &App) -> f32 {
    progress_after(start, Duration::ZERO, length, window, cx)
}

fn progress_after(
    start: Option<Instant>,
    delay: Duration,
    length: Duration,
    window: &Window,
    cx: &App,
) -> f32 {
    let Some(start) = start.filter(|_| !cx.reduce_motion()) else { return 1. };
    let gone = cx.background_executor().now().saturating_duration_since(start);
    if gone >= delay + length {
        return 1.;
    }
    window.request_animation_frame();
    gone.saturating_sub(delay).as_secs_f32() / length.as_secs_f32()
}

/// The same for the row at place `at`, counted from the top of the list.
pub fn settling(start: Option<Instant>, at: usize, window: &Window, cx: &App) -> f32 {
    progress_after(start, STAGGER * at.min(STAGGERED) as u32, SETTLE, window, cx)
}

/// Quick at first, then slower.
pub fn ease_out(t: f32) -> f32 {
    1. - (1. - t).powi(3)
}

/// Goes a little too far and comes back.
pub fn land(t: f32) -> f32 {
    let t = t - 1.;
    1. + 2.2 * t.powi(3) + 1.2 * t.powi(2)
}
