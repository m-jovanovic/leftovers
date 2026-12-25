//! Opens, closes and brings back the one window.
//!
//! GPUI cannot hide a window, so closing it drops it and opening makes a new
//! one. Everything worth keeping is in the store, which stays.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use gpui::{
    AnyWindowHandle, App, Bounds, Entity, Global, Pixels, QuitMode, TitlebarOptions, Window,
    WindowBounds, WindowOptions, prelude::*, px, size,
};

use crate::{
    APP_ID,
    store::{Order, Store},
    titlebar::Frame,
    tray,
    ui::MainView,
};

/// A click on the tray icon takes the focus from the window just before it is
/// reported. A window that lost focus this recently was in front.
const JUST_NOW: Duration = Duration::from_millis(500);

/// The second half of a double click on the tray icon does not undo the first.
const DOUBLE_CLICK: Duration = Duration::from_millis(500);

struct Shell {
    store: Entity<Store>,
    window: Option<AnyWindowHandle>,
    /// Opening takes until the next turn of the event loop.
    opening: bool,
    /// Where the window was, for the next time it opens.
    bounds: Option<WindowBounds>,
    clicks: TrayClicks,
}

impl Global for Shell {}

pub fn init(store: &Entity<Store>, cx: &mut App) {
    cx.set_global(Shell {
        store: store.clone(),
        window: None,
        opening: false,
        bounds: None,
        clicks: TrayClicks::default(),
    });
    cx.on_window_closed(|cx, id| {
        let shell = cx.global_mut::<Shell>();
        if shell.window.is_none_or(|window| window.window_id() != id) {
            return;
        }
        shell.window = None;
        // Closing the window is no answer to the commands in it. They would be
        // old when it opens again, and all ticked. Running ones go on.
        let store = shell.store.clone();
        store.update(cx, |store, cx| {
            store.close_cleanup(cx);
            store.close_about(cx);
        });
        // Asked each time, because trays come and go on Linux. GPUI looks at
        // this right after.
        let can_reopen = tray::can_reopen(cx);
        cx.set_quit_mode(if can_reopen { QuitMode::Explicit } else { QuitMode::LastWindowClosed });
        if cfg!(target_os = "macos") && can_reopen {
            // Gives the keyboard back to the app that was in front before.
            cx.hide();
        }
    })
    .detach();
}

/// Brings the window to the front, opening it if needed, and looks again.
pub fn show(cx: &mut App) {
    let shell = cx.global::<Shell>();
    let store = shell.store.clone();
    if !shell.opening {
        let front =
            shell.window.map(|window| window.update(cx, |_, window, _| window.activate_window()));
        if !matches!(front, Some(Ok(()))) {
            open(cx);
        }
    }
    #[cfg(target_os = "macos")]
    cx.spawn(async |_| mac::come_to_front()).detach();
    store.update(cx, |store, cx| store.scan(Order::Sort, cx));
}

/// For a click on the tray icon: closes the window if it is in front.
pub fn toggle(cx: &mut App) {
    let shell = cx.global::<Shell>();
    if shell.opening {
        return;
    }
    let place = match shell.window {
        None => Place::Closed,
        Some(window) => match window.update(cx, |_, window, _| window.is_window_active()) {
            Ok(true) => Place::InFront,
            Ok(false) => Place::Behind,
            Err(_) => Place::Closed,
        },
    };
    let shell = cx.global_mut::<Shell>();
    let window = shell.window;
    match shell.clicks.click(place, Instant::now()) {
        Answer::Show => show(cx),
        Answer::Close => {
            if let Some(window) = window {
                let _ = window.update(cx, |_, window, _| {
                    if may_close(window) {
                        window.remove_window();
                    }
                });
            }
        }
        Answer::Nothing => {}
    }
}

fn open(cx: &mut App) {
    let displays: Vec<_> = cx.displays().iter().map(|display| display.bounds()).collect();
    let shell = cx.global_mut::<Shell>();
    shell.opening = true;
    let store = shell.store.clone();
    let bounds = shell.bounds.filter(|bounds| is_reachable(bounds.get_bounds(), &displays));
    let bounds = bounds.unwrap_or_else(|| {
        WindowBounds::Windowed(Bounds::centered(None, size(px(880.), px(640.)), cx))
    });

    let options = WindowOptions {
        window_bounds: Some(bounds),
        window_min_size: Some(size(px(420.), px(480.))),
        titlebar: Some(TitlebarOptions { title: Some("Leftovers".into()), ..Default::default() }),
        app_id: Some(APP_ID.into()),
        icon: cfg!(target_os = "linux").then(|| Arc::new(crate::tray::icon(WINDOW_ICON))),
        ..Default::default()
    };
    let opened = cx.open_window(options, move |window, cx| {
        cx.global_mut::<Shell>().window = Some(window.window_handle());
        window.on_window_should_close(cx, |window, _| may_close(window));
        let main = cx.new(|cx| MainView::new(store, window, cx));
        cx.new(|cx| {
            cx.observe_window_bounds(window, |_, window, cx| remember_bounds(window, cx)).detach();
            cx.observe_window_activation(window, |_, window, cx| {
                if !window.is_window_active() {
                    cx.global_mut::<Shell>().clicks.window_lost_focus(Instant::now());
                }
            })
            .detach();
            Frame::new(main)
        })
    });
    cx.spawn(async move |cx| {
        let opened = opened.await;
        cx.update(|cx| {
            cx.global_mut::<Shell>().opening = false;
            if let Err(error) = opened {
                eprintln!("Could not open the window: {error:#}");
                if !tray::can_reopen(cx) {
                    cx.quit();
                }
            }
        });
    })
    .detach();
}

const WINDOW_ICON: &[u8] = include_bytes!("../icons/128x128.png");

/// Closing a full-screen window on macOS leaves an empty black space behind,
/// so the first try only leaves full screen.
pub fn may_close(window: &mut Window) -> bool {
    if cfg!(target_os = "macos") && window.is_fullscreen() {
        window.toggle_fullscreen();
        return false;
    }
    true
}

fn remember_bounds(window: &Window, cx: &mut App) {
    cx.global_mut::<Shell>().bounds = Some(match window.window_bounds() {
        // Comes back as the window it was before.
        WindowBounds::Fullscreen(bounds) => WindowBounds::Windowed(bounds),
        bounds => bounds,
    });
}

/// Whether enough of the title bar is on a screen to grab it. Screens get
/// unplugged.
fn is_reachable(window: Bounds<Pixels>, displays: &[Bounds<Pixels>]) -> bool {
    let bar = Bounds::new(window.origin, size(window.size.width, px(30.)));
    displays.iter().any(|display| {
        let visible = display.intersect(&bar);
        visible.size.width >= px(100.) && visible.size.height >= px(10.)
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    Closed,
    /// Open, but another app has the keyboard.
    Behind,
    InFront,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Answer {
    Show,
    Close,
    Nothing,
}

/// What a click on the tray icon means.
#[derive(Debug, Default)]
struct TrayClicks {
    lost_focus: Option<Instant>,
    last: Option<Instant>,
}

impl TrayClicks {
    fn window_lost_focus(&mut self, now: Instant) {
        self.lost_focus = Some(now);
    }

    fn click(&mut self, window: Place, now: Instant) -> Answer {
        let within = |at: Option<Instant>, limit| at.is_some_and(|at| now - at < limit);
        if within(self.last.replace(now), DOUBLE_CLICK) {
            return Answer::Nothing;
        }
        match window {
            Place::InFront => Answer::Close,
            Place::Behind if within(self.lost_focus, JUST_NOW) => Answer::Close,
            Place::Behind | Place::Closed => Answer::Show,
        }
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSApplication;

    /// Undoes hiding the whole app, which closing the window and Cmd+H do.
    /// Called outside of any GPUI update, because AppKit calls back into GPUI.
    pub fn come_to_front() {
        let Some(main) = MainThreadMarker::new() else { return };
        let app = NSApplication::sharedApplication(main);
        app.unhide(None);
        for window in app.windows().iter().filter(|window| window.isMiniaturized()) {
            window.deminiaturize(None);
        }
        #[allow(deprecated)] // The replacement needs macOS 14.
        app.activateIgnoringOtherApps(true);
    }
}

#[cfg(test)]
mod tests {
    use gpui::point;

    use super::*;

    const SECOND: Duration = Duration::from_secs(1);
    const MOMENT: Duration = Duration::from_millis(100);

    #[gpui::test]
    fn closing_the_window_forgets_commands_that_did_not_run(cx: &mut gpui::TestAppContext) {
        let store = cx.new(|cx| crate::sample::store("cleanup", cx));
        assert!(store.read_with(cx, |store, _| store.cleanup.is_some()));
        cx.update(|cx| {
            init(&store, cx);
            open(cx);
        });
        cx.run_until_parked();
        let window = cx.update(|cx| cx.global::<Shell>().window).expect("it is open");
        cx.update(|cx| window.update(cx, |_, window, _| window.remove_window()).unwrap());
        cx.run_until_parked();
        assert!(cx.update(|cx| cx.global::<Shell>().window).is_none());
        assert!(store.read_with(cx, |store, _| store.cleanup.is_none()));
    }

    #[gpui::test]
    fn the_tray_opens_the_window_and_puts_it_away(cx: &mut gpui::TestAppContext) {
        let store = cx.new(|cx| crate::sample::store("default", cx));
        cx.update(|cx| {
            crate::ui::init(cx);
            init(&store, cx);
        });
        let click = |cx: &mut gpui::TestAppContext| {
            // As if the last click was a while ago.
            cx.update(|cx| cx.global_mut::<Shell>().clicks.last = None);
            cx.update(toggle);
            cx.run_until_parked();
            cx.update(|cx| cx.global::<Shell>().window)
        };
        let window = click(cx).expect("it opens");
        // One that is still opening is left to it.
        cx.update(|cx| cx.global_mut::<Shell>().opening = true);
        assert_eq!(click(cx), Some(window));
        cx.update(show);
        assert_eq!(cx.windows().len(), 1);
        cx.update(|cx| cx.global_mut::<Shell>().opening = false);

        let bounds = |cx: &mut gpui::TestAppContext| {
            cx.update(|cx| cx.global::<Shell>().bounds.map(|bounds| bounds.get_bounds().size))
        };
        let visual = gpui::VisualTestContext::from_window(window, cx);
        visual.simulate_resize(size(px(700.), px(500.)));
        assert_eq!(bounds(cx), Some(size(px(700.), px(500.))));
        // A click brings it to the front, and the next one closes it.
        assert_eq!(click(cx), Some(window));
        assert!(click(cx).is_none(), "it was in front");

        cx.update(show);
        cx.run_until_parked();
        let window = cx.update(|cx| cx.global::<Shell>().window).expect("it is back");
        let now = cx.update(|cx| window.update(cx, |_, window, _| window.bounds().size).unwrap());
        assert_eq!(now, size(px(700.), px(500.)));

        // Another window closes without a trace.
        let other = cx.add_empty_window();
        other.update(|window, _| window.remove_window());
        assert_eq!(cx.update(|cx| cx.global::<Shell>().window), Some(window));

        // Behind something else for a while, so a click brings it to the front.
        gpui::VisualTestContext::from_window(window, cx).deactivate_window();
        cx.update(|cx| cx.global_mut::<Shell>().clicks.lost_focus = None);
        assert_eq!(click(cx), Some(window));
        // The click itself took the focus.
        gpui::VisualTestContext::from_window(window, cx).deactivate_window();
        assert!(click(cx).is_none());
    }

    #[test]
    fn a_click_opens_and_closes() {
        let start = Instant::now();
        let mut clicks = TrayClicks::default();
        assert_eq!(clicks.click(Place::Closed, start), Answer::Show);
        assert_eq!(clicks.click(Place::InFront, start + SECOND), Answer::Close);
        assert_eq!(clicks.click(Place::Closed, start + 2 * SECOND), Answer::Show);
        assert_eq!(clicks.click(Place::Behind, start + 3 * SECOND), Answer::Show);
    }

    #[test]
    fn the_click_that_took_the_focus_closes() {
        let start = Instant::now();
        let mut clicks = TrayClicks::default();
        clicks.window_lost_focus(start);
        assert_eq!(clicks.click(Place::Behind, start + MOMENT), Answer::Close);
        // The window is gone now, so the next click opens it, however soon.
        clicks.window_lost_focus(start + SECOND);
        assert_eq!(clicks.click(Place::Closed, start + SECOND + MOMENT), Answer::Show);
    }

    #[test]
    fn a_window_that_was_behind_for_longer_comes_to_the_front() {
        let start = Instant::now();
        let mut clicks = TrayClicks::default();
        clicks.window_lost_focus(start);
        assert_eq!(clicks.click(Place::Behind, start + SECOND), Answer::Show);
    }

    #[test]
    fn a_double_click_counts_once() {
        let start = Instant::now();
        let mut clicks = TrayClicks::default();
        assert_eq!(clicks.click(Place::Closed, start), Answer::Show);
        assert_eq!(clicks.click(Place::InFront, start + MOMENT), Answer::Nothing);
        assert_eq!(clicks.click(Place::InFront, start + SECOND), Answer::Close);
    }

    #[test]
    fn a_window_on_an_unplugged_screen_is_not_reachable() {
        let screen = |x: f32| Bounds::new(point(px(x), px(0.)), size(px(1920.), px(1080.)));
        let window = |x: f32, y: f32| Bounds::new(point(px(x), px(y)), size(px(880.), px(640.)));
        assert!(is_reachable(window(100., 100.), &[screen(0.)]));
        assert!(is_reachable(window(2000., 100.), &[screen(0.), screen(1920.)]));
        assert!(!is_reachable(window(2000., 100.), &[screen(0.)]));
        assert!(!is_reachable(window(100., 1079.), &[screen(0.)]));
        assert!(!is_reachable(window(1900., 100.), &[screen(0.)]));
        assert!(!is_reachable(window(100., 100.), &[]));
    }
}
