//! Everything drawn in the window. `MainView` holds what only the window
//! knows, such as the focus; everything else is in the store. Each part of
//! the window draws itself in a file of its own.

mod about;
mod art;
mod assets;
mod body;
mod cleanup;
mod controls;
mod details;
mod empty;
mod footer;
mod header;
mod input;
mod keys;
mod list;
mod long_list;
mod menu;
mod motion;
mod result;
mod row;
mod selection;
mod settings;
mod shapes;
mod text;
pub mod theme;
mod toolbar;
mod update;

#[cfg(test)]
mod tests;

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    rc::Rc,
    time::{Duration, Instant},
};

use gpui::{
    App, ClipboardItem, Context, Entity, FocusHandle, Focusable, Pixels, Render, ScrollHandle,
    SharedString, Task, Window, div, prelude::*,
};

pub use assets::Assets;
use input::TextInput;
use keys::{
    About, CloseWindow, Dismiss, Down, Find, FocusNext, FocusPrevious, OpenSettings, Scan,
    SelectShown, Tick,
};
use list::{Leaving, Line};
use long_list::LongList;
pub use text::visible;
use theme::{LINE, SIZE_BODY, TEXT, Theme};

use crate::{
    appearance,
    items::{Counts, Filter, Group, Narrow},
    store::{Order, Store},
    summary::{Summary, summarise},
    window::may_close,
};

/// Loads fonts and key bindings. Called once, before the first window.
pub fn init(cx: &mut App) {
    if let Err(error) = cx.text_system().add_fonts(assets::fonts()) {
        // The window still works in the system's own font.
        eprintln!("The fonts could not be loaded: {error}");
    }
    keys::init(cx);
}

pub struct MainView {
    store: Entity<Store>,
    /// Holds the focus when nothing in the window does, so keys keep working.
    focus: FocusHandle,
    search: Entity<TextInput>,

    // What the store shows, worked out once for each change.
    groups: Rc<[Group]>,
    counts: Counts,
    /// `None` when nothing was found or nothing was scanned.
    summary: Option<Summary>,
    lines: Vec<Line>,
    /// The first line in view.
    top_line: usize,
    list: LongList,
    shown_for: (Filter, Narrow, String),
    /// The one row or folded project that Tab reaches; arrow keys move it.
    chosen: Option<String>,

    /// Focus of things that come and go, by a name of their own.
    handles: HashMap<SharedString, FocusHandle>,
    /// The control that was last scrolled into view.
    revealed: Rc<RefCell<Option<FocusHandle>>>,
    /// Where a scrollbar is held, by the name of what it scrolls.
    grabs: HashMap<&'static str, Rc<Cell<Option<Pixels>>>>,

    warnings_open: bool,
    warnings_scroll: ScrollHandle,
    settings_open: bool,
    about_open: bool,
    sheet: Sheet,
    menu: Option<menu::Open>,
    /// The menu that the mouse button closed on its way down.
    menu_put_away: Option<menu::Which>,
    /// Where a selection with Shift starts.
    last_ticked: Option<String>,
    /// What the bar at the bottom says for a while.
    said: Option<(SharedString, Task<()>)>,
    /// The copy button that was just pressed.
    copied: Option<(SharedString, Task<()>)>,

    /// The row under the mouse.
    hovered: Option<String>,
    over_banner: bool,
    // When something began to move.
    /// The first list.
    arrived: Option<Instant>,
    /// The details that were opened or closed last.
    unfolding: Option<(String, Instant)>,
    /// The project that was folded or unfolded last.
    turning: Option<(String, Instant)>,
    /// The bar at the bottom.
    bar_since: Option<Instant>,
    leaving: Option<Leaving>,
}

/// The panel that lies over the window: the settings or the commands.
struct Sheet {
    focus: FocusHandle,
    scroll: ScrollHandle,
    /// What had the focus before.
    back: Option<FocusHandle>,
    stage: cleanup::Stage,
    /// Plans the person does not want to run.
    left_out: HashSet<usize>,
    /// The commands, line by line.
    parts: Vec<cleanup::Part>,
    /// Scrolls them when there are many, and draws only those in view.
    list: LongList,
    /// Around the controls of each plan, while they can be chosen and only
    /// those in view are drawn.
    cards: Vec<FocusHandle>,
    /// When each plan that has run came to its end.
    ended: Vec<Option<Instant>>,
    /// When the last one did.
    finished: Option<Instant>,
}

impl MainView {
    pub fn new(store: Entity<Store>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| TextInput::new("Search", cx));
        cx.subscribe(&search, |this, search, _: &input::Changed, cx| {
            let query = search.read(cx).text().to_owned();
            this.store.update(cx, |store, cx| store.set_query(query, cx));
        })
        .detach();
        cx.observe_in(&store, window, Self::store_changed).detach();
        cx.observe_window_appearance(window, |_, window, cx| {
            if cfg!(windows) {
                appearance::paint_title_bar(window, cx);
            }
            cx.notify();
        })
        .detach();
        cx.on_focus_lost(window, |this, window, cx| {
            let to = if this.sheet_open(cx) { &this.sheet.focus } else { &this.focus };
            window.focus(to, cx);
        })
        .detach();

        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let mut this = Self {
            focus,
            search,
            groups: Rc::default(),
            counts: Counts::default(),
            summary: None,
            lines: Vec::new(),
            top_line: 0,
            list: LongList::new(),
            shown_for: Default::default(),
            chosen: None,
            handles: HashMap::new(),
            revealed: Rc::default(),
            grabs: HashMap::new(),
            warnings_open: false,
            warnings_scroll: ScrollHandle::new(),
            settings_open: false,
            about_open: false,
            sheet: Sheet {
                focus: cx.focus_handle(),
                scroll: ScrollHandle::new(),
                back: None,
                stage: cleanup::Stage::Closed,
                left_out: HashSet::new(),
                parts: Vec::new(),
                list: LongList::new(),
                cards: Vec::new(),
                ended: Vec::new(),
                finished: None,
            },
            menu: None,
            menu_put_away: None,
            last_ticked: None,
            said: None,
            copied: None,
            hovered: None,
            over_banner: false,
            arrived: None,
            unfolding: None,
            turning: None,
            bar_since: None,
            leaving: None,
            store: store.clone(),
        };
        this.store_changed(store, window, cx);
        appearance::paint_title_bar(window, cx);
        this
    }

    fn store_changed(&mut self, _: Entity<Store>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(settings) = &self.store.read(cx).settings {
            appearance::choose(settings.appearance, window, cx);
        }
        let store = self.store.read(cx);
        self.counts = store.counts();
        self.summary = store
            .groups
            .as_deref()
            .filter(|groups| !groups.is_empty())
            .map(|groups| summarise(groups, &store.sizes));
        let query = store.query.clone();
        // While the commands are open, the list behind them stays as it was, so
        // that what they cleaned up can be seen to go afterwards.
        if store.cleanup.is_none() || self.lines.is_empty() {
            let groups = store.visible();
            if !self.lines.is_empty() && !Rc::ptr_eq(&groups, &self.groups) {
                self.note_leaving(cx);
            }
            self.groups = groups;
            self.update_lines(&Theme::of(window, cx), cx);
        }
        self.search.update(cx, |search, cx| search.set_text(&query, cx));
        self.about_changed(window, cx);
        self.cleanup_changed(window, cx);
        cx.notify();
    }

    fn sheet_open(&self, cx: &App) -> bool {
        self.settings_open || self.about_open || self.store.read(cx).cleanup.is_some()
    }

    /// The focus of something that is not always there.
    fn handle(&mut self, name: impl Into<SharedString>, cx: &mut Context<Self>) -> FocusHandle {
        self.handles.entry(name.into()).or_insert_with(|| cx.focus_handle().tab_stop(true)).clone()
    }

    fn grab(&mut self, name: &'static str) -> Rc<Cell<Option<Pixels>>> {
        self.grabs.entry(name).or_default().clone()
    }

    /// Copies, and lets the button say so for two seconds.
    fn copy(&mut self, button: SharedString, text: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        let timer = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(2)).await;
            // The window may have closed.
            let _ = this.update(cx, |this, cx| {
                this.copied = None;
                cx.notify();
            });
        });
        self.copied = Some((button, timer));
        cx.notify();
    }

    fn just_copied(&self, button: &str) -> bool {
        self.copied.as_ref().is_some_and(|(name, _)| name == button)
    }

    fn scan(&mut self, cx: &mut Context<Self>) {
        self.store.update(cx, |store, cx| store.scan(Order::Keep, cx));
    }

    fn find(&mut self, _: &Find, window: &mut Window, cx: &mut Context<Self>) {
        if self.sheet_open(cx) || !self.searchable(cx) {
            return;
        }
        window.focus(&self.search.focus_handle(cx), cx);
        self.search.update(cx, |search, cx| search.select_everything(cx));
    }

    /// Escape, once nothing smaller had a use for it.
    fn dismiss(&mut self, _: &Dismiss, window: &mut Window, cx: &mut Context<Self>) {
        let store = self.store.read(cx);
        if store.cleanup.is_some() {
            self.close_cleanup(cx);
        } else if self.about_open {
            self.store.update(cx, Store::close_about);
        } else if self.settings_open {
            self.close_settings(window, cx);
        } else if self.warnings_open {
            self.warnings_open = false;
            cx.notify();
        } else if !store.selected.is_empty() {
            self.store.update(cx, Store::clear_selection);
        } else if !store.query.is_empty() || store.filter != Filter::All || !store.narrow.is_empty()
        {
            self.store.update(cx, Store::show_everything);
        } else {
            window.focus(&self.focus, cx);
        }
    }

    /// Tab stays inside an open sheet.
    fn move_focus(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let inside = self.sheet_open(cx).then(|| self.sheet.focus.clone());
        // The window only knows the controls that are drawn.
        let plan = self.focused_plan(window, cx);
        if let Some(from) = plan
            && self.focus_plan(if forward { from + 1 } else { from.wrapping_sub(1) }, window, cx)
        {
            return;
        }
        // More steps than the window will ever have controls.
        for _ in 0..500 {
            if forward {
                window.focus_next(cx)
            } else {
                window.focus_prev(cx)
            }
            match &inside {
                Some(sheet) if !sheet.contains_focused(window, cx) => {}
                _ if plan.is_some() && self.focused_plan(window, cx).is_some() => {}
                _ => break,
            }
        }
        if self.focused_plan(window, cx).is_some() {
            let last = 2 * self.sheet.cards.len() - 1;
            self.focus_plan(if forward { 0 } else { last }, window, cx);
        }
        cx.notify();
    }
}

impl Render for MainView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(window, cx);
        self.finish_leaving(&theme, window, cx);
        if !self.lines.is_empty() {
            self.arrived.get_or_insert(cx.background_executor().now());
        }
        let header = self.header(&theme, window, cx);
        let toolbar = self.toolbar(&theme, window, cx);
        let body = self.body(&theme, window, cx);
        let update = self.update_strip(&theme, cx);
        let footer = self.footer(&theme, cx);
        let sheet = if self.store.read(cx).cleanup.is_some() {
            self.cleanup_sheet(&theme, window, cx)
        } else if self.about_open {
            Some(self.about_sheet(&theme, cx))
        } else if self.settings_open {
            Some(self.settings_sheet(&theme, cx))
        } else {
            None
        };
        div()
            .id("window")
            .key_context("Leftovers")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &Scan, _, cx| {
                if !this.sheet_open(cx) {
                    this.scan(cx);
                }
            }))
            .capture_any_mouse_down(cx.listener(|this, _, _, _| this.menu_put_away = None))
            .on_action(cx.listener(|this, _: &Tick, window, cx| this.tick_chosen(window, cx)))
            .on_action(cx.listener(|this, _: &SelectShown, _, cx| {
                if !this.sheet_open(cx) {
                    this.tick_shown(None, cx);
                }
            }))
            .on_action(cx.listener(Self::find))
            .on_action(
                cx.listener(|this, _: &OpenSettings, window, cx| this.open_settings(window, cx)),
            )
            .on_action(cx.listener(|this, _: &About, _, cx| {
                this.store.update(cx, Store::show_about);
            }))
            .on_action(|_: &CloseWindow, window, _| {
                if may_close(window) {
                    window.remove_window();
                }
            })
            .on_action(cx.listener(Self::dismiss))
            .on_action(
                cx.listener(|this, _: &FocusNext, window, cx| this.move_focus(true, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &FocusPrevious, window, cx| {
                    this.move_focus(false, window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &Down, window, cx| this.enter_list(window, cx)))
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .overflow_hidden()
            .bg(theme.ground)
            .text_color(theme.ink)
            .font_family(TEXT)
            .text_size(SIZE_BODY)
            .line_height(LINE)
            .cursor_default()
            .child(header)
            .child(toolbar)
            .child(body)
            .children(update)
            .child(footer)
            .children(sheet)
    }
}
