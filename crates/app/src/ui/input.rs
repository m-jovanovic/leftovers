//! A single line of editable text.
//!
//! Started from GPUI's `examples/input.rs` (Copyright Zed Industries, Inc.,
//! Apache License 2.0). Added here: undo, whole words, clicking twice or
//! three times, scrolling sideways, and what screen readers need.

use std::ops::Range;

use gpui::{
    AccessibleAction, App, Bounds, ClipboardItem, ContentMask, Context, CursorStyle, ElementId,
    ElementInputHandler, Entity, EntityInputHandler, EventEmitter, FocusHandle, Focusable,
    GlobalElementId, InspectorElementId, KeyBinding, LayoutId, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point, Role, ShapedLine, SharedString, Style,
    TextRun, UTF16Selection, UnderlineStyle, Window, actions, div, fill, point, prelude::*, px,
    relative, size,
};
use unicode_segmentation::UnicodeSegmentation;

use super::{keys::secondary, theme::Theme};

actions!(
    text_input,
    [
        Backspace,
        Delete,
        DeleteWordLeft,
        DeleteWordRight,
        DeleteToStart,
        Left,
        Right,
        WordLeft,
        WordRight,
        Home,
        End,
        SelectLeft,
        SelectRight,
        SelectWordLeft,
        SelectWordRight,
        SelectToStart,
        SelectToEnd,
        SelectAll,
        Cut,
        Copy,
        Paste,
        Undo,
        Redo,
        ShowCharacterPalette,
    ]
);

pub fn bind_keys(cx: &mut App) {
    let here = Some("TextInput");
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, here),
        KeyBinding::new("shift-backspace", Backspace, here),
        KeyBinding::new("delete", Delete, here),
        KeyBinding::new("left", Left, here),
        KeyBinding::new("right", Right, here),
        KeyBinding::new("home", Home, here),
        KeyBinding::new("end", End, here),
        KeyBinding::new("shift-left", SelectLeft, here),
        KeyBinding::new("shift-right", SelectRight, here),
        KeyBinding::new("shift-home", SelectToStart, here),
        KeyBinding::new("shift-end", SelectToEnd, here),
        KeyBinding::new(secondary!("a"), SelectAll, here),
        KeyBinding::new(secondary!("x"), Cut, here),
        KeyBinding::new(secondary!("c"), Copy, here),
        KeyBinding::new(secondary!("v"), Paste, here),
        KeyBinding::new(secondary!("z"), Undo, here),
        KeyBinding::new(secondary!("shift-z"), Redo, here),
    ]);
    if cfg!(target_os = "macos") {
        cx.bind_keys([
            KeyBinding::new("alt-left", WordLeft, here),
            KeyBinding::new("alt-right", WordRight, here),
            KeyBinding::new("alt-shift-left", SelectWordLeft, here),
            KeyBinding::new("alt-shift-right", SelectWordRight, here),
            KeyBinding::new("alt-backspace", DeleteWordLeft, here),
            KeyBinding::new("alt-delete", DeleteWordRight, here),
            KeyBinding::new("cmd-left", Home, here),
            KeyBinding::new("cmd-right", End, here),
            KeyBinding::new("cmd-shift-left", SelectToStart, here),
            KeyBinding::new("cmd-shift-right", SelectToEnd, here),
            KeyBinding::new("cmd-backspace", DeleteToStart, here),
            KeyBinding::new("ctrl-cmd-space", ShowCharacterPalette, here),
        ]);
    } else {
        cx.bind_keys([
            KeyBinding::new("ctrl-left", WordLeft, here),
            KeyBinding::new("ctrl-right", WordRight, here),
            KeyBinding::new("ctrl-shift-left", SelectWordLeft, here),
            KeyBinding::new("ctrl-shift-right", SelectWordRight, here),
            KeyBinding::new("ctrl-backspace", DeleteWordLeft, here),
            KeyBinding::new("ctrl-delete", DeleteWordRight, here),
            KeyBinding::new("ctrl-y", Redo, here),
            KeyBinding::new("shift-insert", Paste, here),
            KeyBinding::new("ctrl-insert", Copy, here),
        ]);
    }
}

/// The person changed the text.
pub struct Changed;

#[derive(Clone)]
struct Snapshot {
    content: String,
    selected: Range<usize>,
}

pub struct TextInput {
    focus: FocusHandle,
    label: SharedString,
    placeholder: SharedString,
    content: String,
    /// Bytes, always on the edge of a character.
    selected: Range<usize>,
    /// The caret is at the start of the selection.
    reversed: bool,
    /// Text an input method is still composing.
    marked: Option<Range<usize>>,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    /// The last change was one more typed character, so the next one joins it.
    typing: bool,
    selecting: bool,
    line: Option<ShapedLine>,
    bounds: Option<Bounds<Pixels>>,
    /// How far the text is pushed to the left to keep the caret in view.
    scroll: Pixels,
}

impl EventEmitter<Changed> for TextInput {}

impl Focusable for TextInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl TextInput {
    pub fn new(label: &'static str, placeholder: &'static str, cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle().tab_stop(true),
            label: label.into(),
            placeholder: placeholder.into(),
            content: String::new(),
            selected: 0..0,
            reversed: false,
            marked: None,
            undo: Vec::new(),
            redo: Vec::new(),
            typing: false,
            selecting: false,
            line: None,
            bounds: None,
            scroll: px(0.),
        }
    }

    pub fn text(&self) -> &str {
        &self.content
    }

    /// Replaces the text from outside; says nothing about it.
    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        if self.content == text {
            return;
        }
        self.remember(false);
        self.content = text.to_owned();
        self.selected = text.len()..text.len();
        self.reversed = false;
        self.marked = None;
        cx.notify();
    }

    pub fn select_everything(&mut self, cx: &mut Context<Self>) {
        self.selected = 0..self.content.len();
        self.reversed = false;
        self.typing = false;
        cx.notify();
    }

    fn caret(&self) -> usize {
        if self.reversed { self.selected.start } else { self.selected.end }
    }

    fn move_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        self.selected = offset..offset;
        self.reversed = false;
        self.typing = false;
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }

    fn select_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        if self.reversed {
            self.selected.start = offset;
        } else {
            self.selected.end = offset;
        }
        if self.selected.end < self.selected.start {
            self.reversed = !self.reversed;
            self.selected = self.selected.end..self.selected.start;
        }
        self.typing = false;
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }

    fn before(&self, offset: usize) -> usize {
        self.content
            .grapheme_indices(true)
            .rev()
            .map(|(at, _)| at)
            .find(|at| *at < offset)
            .unwrap_or(0)
    }

    fn after(&self, offset: usize) -> usize {
        self.content
            .grapheme_indices(true)
            .map(|(at, _)| at)
            .find(|at| *at > offset)
            .unwrap_or(self.content.len())
    }

    fn word_before(&self, offset: usize) -> usize {
        self.content
            .unicode_word_indices()
            .rev()
            .map(|(at, _)| at)
            .find(|at| *at < offset)
            .unwrap_or(0)
    }

    fn word_after(&self, offset: usize) -> usize {
        self.content
            .unicode_word_indices()
            .map(|(at, word)| at + word.len())
            .find(|end| *end > offset)
            .unwrap_or(self.content.len())
    }

    /// Keeps the text as it is now for undo.
    fn remember(&mut self, typing: bool) {
        if !(typing && self.typing) {
            self.undo
                .push(Snapshot { content: self.content.clone(), selected: self.selected.clone() });
            if self.undo.len() > 100 {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        self.typing = typing;
    }

    fn restore(&mut self, to: Snapshot, window: &Window, cx: &mut Context<Self>) -> Snapshot {
        let now = Snapshot {
            content: std::mem::take(&mut self.content),
            selected: self.selected.clone(),
        };
        self.content = to.content;
        self.selected = to.selected;
        self.reversed = false;
        self.marked = None;
        self.typing = false;
        window.notify_text_input_changed(&self.focus);
        cx.emit(Changed);
        cx.notify();
        now
    }

    fn splice(&mut self, range: Range<usize>, text: &str) {
        self.content.replace_range(range, text);
    }

    fn delete_to(&mut self, offset: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected.is_empty() {
            if offset == self.caret() {
                return;
            }
            self.select_to(offset, window, cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn selected_text(&self) -> Option<String> {
        (!self.selected.is_empty()).then(|| self.content[self.selected.clone()].to_owned())
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus, cx);
        let at = self.index_at(event.position);
        match event.click_count {
            1 if event.modifiers.shift => self.select_to(at, window, cx),
            1 => self.move_to(at, window, cx),
            2 => {
                let word = self
                    .content
                    .split_word_bound_indices()
                    .map(|(start, word)| start..start + word.len())
                    .find(|word| word.end > at)
                    .unwrap_or(self.content.len()..self.content.len());
                self.move_to(word.start, window, cx);
                self.select_to(word.end, window, cx);
            }
            _ => self.select_everything(cx),
        }
        self.selecting = event.click_count == 1;
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.selecting = false;
    }

    fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.selecting {
            let at = self.index_at(event.position);
            self.select_to(at, window, cx);
        }
    }

    fn index_at(&self, position: Point<Pixels>) -> usize {
        match (&self.bounds, &self.line) {
            // While it is empty, the line holds the placeholder.
            (Some(bounds), Some(line)) if !self.content.is_empty() => line
                .closest_index_for_x(position.x - bounds.left() + self.scroll)
                .min(self.content.len()),
            _ => 0,
        }
    }

    fn offset_in_bytes(&self, offset: usize) -> usize {
        let mut units = 0;
        for (at, c) in self.content.char_indices() {
            if units >= offset {
                return at;
            }
            units += c.len_utf16();
        }
        self.content.len()
    }

    fn to_utf16(&self, offset: usize) -> usize {
        self.content
            .char_indices()
            .take_while(|(at, _)| *at < offset)
            .map(|(_, c)| c.len_utf16())
            .sum()
    }

    fn range_in_bytes(&self, range: &Range<usize>) -> Range<usize> {
        let start = self.offset_in_bytes(range.start);
        start..self.offset_in_bytes(range.end).max(start)
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.to_utf16(range.start)..self.to_utf16(range.end)
    }

    /// What an edit replaces: the range asked for, else the text being
    /// composed, else the selection.
    fn target(&self, range: Option<Range<usize>>) -> Range<usize> {
        range
            .map(|range| self.range_in_bytes(&range))
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.selected.clone())
    }
}

/// Everything goes on one line.
fn one_line(text: &str) -> String {
    text.lines().collect::<Vec<_>>().join(" ")
}

impl EntityInputHandler for TextInput {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_in_bytes(&range);
        actual.replace(self.range_to_utf16(&range));
        self.content.get(range).map(str::to_owned)
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: self.range_to_utf16(&self.selected), reversed: self.reversed })
    }

    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected = self.range_in_bytes(&range);
        self.reversed = false;
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.content.encode_utf16().count())
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|range| self.range_to_utf16(range))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = self.target(range);
        let text = one_line(text);
        if self.marked.is_none() {
            let one_more = range.is_empty() && text.graphemes(true).count() == 1 && text != " ";
            self.remember(one_more);
        }
        self.splice(range.clone(), &text);
        let caret = range.start + text.len();
        self.selected = caret..caret;
        self.reversed = false;
        self.marked = None;
        window.notify_text_input_changed(&self.focus);
        cx.emit(Changed);
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = self.target(range);
        let text = one_line(text);
        if self.marked.is_none() {
            self.remember(false);
        }
        self.splice(range.clone(), &text);
        let end = range.start + text.len();
        self.marked = (!text.is_empty()).then_some(range.start..end);
        // The selection is counted from where the new text starts.
        let start = self.to_utf16(range.start);
        let length = text.encode_utf16().count();
        self.selected = match selected {
            Some(selected) => self.range_in_bytes(
                &(start + selected.start.min(length)..start + selected.end.min(length)),
            ),
            None => end..end,
        };
        self.reversed = false;
        window.notify_text_input_changed(&self.focus);
        cx.emit(Changed);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let line = self.line.as_ref()?;
        let range = self.range_in_bytes(&range);
        let x = |at| bounds.left() + line.x_for_index(at) - self.scroll;
        Some(Bounds::from_corners(
            point(x(range.start), bounds.top()),
            point(x(range.end), bounds.bottom()),
        ))
    }

    fn selection_bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        self.bounds_for_range(range, bounds, window, cx).into_iter().collect()
    }

    fn character_index_for_point(
        &mut self,
        at: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        self.bounds?.localize(&at)?;
        Some(self.to_utf16(self.index_at(at)))
    }
}

impl Render for TextInput {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        div()
            .id("text-input")
            .key_context("TextInput")
            .track_focus(&self.focus)
            .role(Role::SearchInput)
            .aria_label(self.label.clone())
            .aria_placeholder(self.placeholder.clone())
            .aria_value(self.content.clone())
            .aria_keyshortcuts("/")
            .on_a11y_action(AccessibleAction::SetValue, move |data, window, cx| {
                if let Some(gpui::accesskit::ActionData::Value(text)) = data {
                    this.update(cx, |input, cx| {
                        input.select_everything(cx);
                        input.replace_text_in_range(None, text, window, cx);
                    });
                }
            })
            .flex_1()
            .min_w_0()
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(|this, _: &Backspace, window, cx| {
                this.delete_to(this.before(this.caret()), window, cx)
            }))
            .on_action(cx.listener(|this, _: &Delete, window, cx| {
                this.delete_to(this.after(this.caret()), window, cx)
            }))
            .on_action(cx.listener(|this, _: &DeleteWordLeft, window, cx| {
                this.delete_to(this.word_before(this.caret()), window, cx);
            }))
            .on_action(cx.listener(|this, _: &DeleteWordRight, window, cx| {
                this.delete_to(this.word_after(this.caret()), window, cx);
            }))
            .on_action(
                cx.listener(|this, _: &DeleteToStart, window, cx| this.delete_to(0, window, cx)),
            )
            .on_action(cx.listener(|this, _: &Left, window, cx| {
                let to = if this.selected.is_empty() {
                    this.before(this.caret())
                } else {
                    this.selected.start
                };
                this.move_to(to, window, cx);
            }))
            .on_action(cx.listener(|this, _: &Right, window, cx| {
                let to = if this.selected.is_empty() {
                    this.after(this.caret())
                } else {
                    this.selected.end
                };
                this.move_to(to, window, cx);
            }))
            .on_action(cx.listener(|this, _: &WordLeft, window, cx| {
                this.move_to(this.word_before(this.caret()), window, cx)
            }))
            .on_action(cx.listener(|this, _: &WordRight, window, cx| {
                this.move_to(this.word_after(this.caret()), window, cx)
            }))
            .on_action(cx.listener(|this, _: &Home, window, cx| this.move_to(0, window, cx)))
            .on_action(
                cx.listener(|this, _: &End, window, cx| {
                    this.move_to(this.content.len(), window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &SelectLeft, window, cx| {
                this.select_to(this.before(this.caret()), window, cx)
            }))
            .on_action(cx.listener(|this, _: &SelectRight, window, cx| {
                this.select_to(this.after(this.caret()), window, cx)
            }))
            .on_action(cx.listener(|this, _: &SelectWordLeft, window, cx| {
                this.select_to(this.word_before(this.caret()), window, cx);
            }))
            .on_action(cx.listener(|this, _: &SelectWordRight, window, cx| {
                this.select_to(this.word_after(this.caret()), window, cx);
            }))
            .on_action(
                cx.listener(|this, _: &SelectToStart, window, cx| this.select_to(0, window, cx)),
            )
            .on_action(cx.listener(|this, _: &SelectToEnd, window, cx| {
                this.select_to(this.content.len(), window, cx)
            }))
            .on_action(cx.listener(|this, _: &SelectAll, _, cx| this.select_everything(cx)))
            .on_action(cx.listener(|this, _: &Copy, _, cx| {
                if let Some(text) = this.selected_text() {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                }
            }))
            .on_action(cx.listener(|this, _: &Cut, window, cx| {
                if let Some(text) = this.selected_text() {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                    this.replace_text_in_range(None, "", window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Paste, window, cx| {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    this.typing = false;
                    this.replace_text_in_range(None, &text, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Undo, window, cx| {
                if let Some(to) = this.undo.pop() {
                    let now = this.restore(to, window, cx);
                    this.redo.push(now);
                }
            }))
            .on_action(cx.listener(|this, _: &Redo, window, cx| {
                if let Some(to) = this.redo.pop() {
                    let now = this.restore(to, window, cx);
                    this.undo.push(now);
                }
            }))
            .on_action(
                cx.listener(|_, _: &ShowCharacterPalette, window, _| {
                    window.show_character_palette()
                }),
            )
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .child(TextLine { input: cx.entity() })
    }
}

/// Draws the text, the selection and the caret.
struct TextLine {
    input: Entity<TextInput>,
}

struct Prepared {
    line: ShapedLine,
    scroll: Pixels,
    caret: Option<PaintQuad>,
    selection: Option<PaintQuad>,
}

impl Element for TextLine {
    type RequestLayoutState = ();
    type PrepaintState = Prepared;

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
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = window.line_height().into();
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
    ) -> Prepared {
        let theme = Theme::of(window);
        let input = self.input.read(cx);
        let style = window.text_style();
        let empty = input.content.is_empty();
        let text: SharedString =
            if empty { input.placeholder.clone() } else { input.content.clone().into() };
        let run = TextRun {
            len: text.len(),
            font: style.font(),
            color: if empty { theme.ink_soft } else { theme.ink },
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let runs: Vec<TextRun> = match &input.marked {
            Some(marked) if !empty => [
                TextRun { len: marked.start, ..run.clone() },
                TextRun {
                    len: marked.len(),
                    underline: Some(UnderlineStyle {
                        color: Some(run.color),
                        thickness: px(1.),
                        wavy: false,
                    }),
                    ..run.clone()
                },
                TextRun { len: text.len().saturating_sub(marked.end), ..run },
            ]
            .into_iter()
            .filter(|run| run.len > 0)
            .collect(),
            _ => vec![run],
        };
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line = window.text_system().shape_line(text, font_size, &runs, None);

        let x = |at: usize| if empty { px(0.) } else { line.x_for_index(at) };
        let caret = x(input.caret());
        let room = bounds.size.width - px(2.);
        let end = if empty { px(0.) } else { line.width() };
        let scroll = input.scroll.min(caret).max(caret - room).min(end - room).max(px(0.));
        let left = bounds.left() - scroll;
        let quad = |from, to, color| {
            fill(
                Bounds::from_corners(
                    point(left + from, bounds.top()),
                    point(left + to, bounds.bottom()),
                ),
                color,
            )
        };
        let selection = (!input.selected.is_empty())
            .then(|| quad(x(input.selected.start), x(input.selected.end), theme.selection));
        let caret = (input.selected.is_empty() && input.focus.is_focused(window)).then(|| {
            fill(
                Bounds::new(point(left + caret, bounds.top()), size(px(1.5), bounds.size.height)),
                theme.ink,
            )
        });
        Prepared { line, scroll, caret, selection }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        prepared: &mut Prepared,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus = self.input.read(cx).focus.clone();
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.input.clone()), cx);
        let line = prepared.line.clone();
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            if let Some(selection) = prepared.selection.take() {
                window.paint_quad(selection);
            }
            let origin = point(bounds.left() - prepared.scroll, bounds.top());
            // A glyph that cannot be drawn is not worth stopping for.
            let _ =
                line.paint(origin, window.line_height(), gpui::TextAlign::Left, None, window, cx);
            if let Some(caret) = prepared.caret.take() {
                window.paint_quad(caret);
            }
        });
        let scroll = prepared.scroll;
        self.input.update(cx, |input, _| {
            input.line = Some(line);
            input.bounds = Some(bounds);
            input.scroll = scroll;
        });
    }
}

#[cfg(test)]
mod tests {
    use gpui::{TestAppContext, VisualTestContext};

    use super::*;

    fn input(cx: &mut TestAppContext) -> (Entity<TextInput>, &mut VisualTestContext) {
        cx.update(bind_keys);
        let (input, cx) = cx.add_window_view(|_, cx| TextInput::new("Search", "Search", cx));
        cx.update(|window, cx| window.focus(&input.read(cx).focus.clone(), cx));
        cx.run_until_parked();
        (input, cx)
    }

    fn text(input: &Entity<TextInput>, cx: &mut VisualTestContext) -> String {
        cx.update(|_, cx| input.read(cx).content.clone())
    }

    #[gpui::test]
    fn types_moves_and_deletes_whole_characters(cx: &mut TestAppContext) {
        let (input, cx) = input(cx);
        cx.simulate_input("ab👩‍🍳ć");
        cx.simulate_keystrokes("left backspace");
        assert_eq!(text(&input, cx), "abć");
        cx.simulate_keystrokes("home delete");
        assert_eq!(text(&input, cx), "bć");
        cx.simulate_keystrokes("backspace");
        assert_eq!(text(&input, cx), "bć");
        cx.simulate_keystrokes("end shift-left shift-left");
        cx.simulate_input("x");
        assert_eq!(text(&input, cx), "x");
    }

    #[gpui::test]
    fn cuts_pastes_on_one_line_and_undoes(cx: &mut TestAppContext) {
        let (input, cx) = input(cx);
        cx.simulate_input("fix login");
        cx.simulate_keystrokes(secondary!("a"));
        cx.simulate_keystrokes(secondary!("x"));
        assert_eq!(text(&input, cx), "");
        assert_eq!(
            cx.read_from_clipboard().and_then(|item| item.text()).as_deref(),
            Some("fix login")
        );
        cx.write_to_clipboard(ClipboardItem::new_string("two\nlines".into()));
        cx.simulate_keystrokes(secondary!("v"));
        assert_eq!(text(&input, cx), "two lines");
        cx.simulate_keystrokes(secondary!("z"));
        assert_eq!(text(&input, cx), "");
        cx.simulate_keystrokes(secondary!("z"));
        assert_eq!(text(&input, cx), "fix login");
        cx.simulate_keystrokes(secondary!("shift-z"));
        cx.simulate_keystrokes(secondary!("shift-z"));
        assert_eq!(text(&input, cx), "two lines");
    }

    #[gpui::test]
    fn an_input_method_composes_in_place(cx: &mut TestAppContext) {
        let (input, cx) = input(cx);
        cx.simulate_input("A🙂Z");
        cx.update(|window, cx| {
            input.update(cx, |input, cx| {
                input.replace_and_mark_text_in_range(Some(1..3), "é🙂", Some(1..3), window, cx);
                assert_eq!(input.content, "Aé🙂Z");
                assert_eq!(input.marked, Some(1..7));
                assert_eq!(input.selected, 3..7);
                input.replace_and_mark_text_in_range(None, "漢", Some(1..1), window, cx);
                assert_eq!(input.marked_text_range(window, cx), Some(1..2));
                input.replace_text_in_range(None, "字", window, cx);
                assert_eq!(input.content, "A字Z");
                assert_eq!(input.marked, None);
                // Out of range is held to the text.
                input.set_selected_text_range(2..99, window, cx);
                assert_eq!(input.selected, 4..5);
            });
        });
    }

    fn selection(input: &Entity<TextInput>, cx: &mut VisualTestContext) -> Range<usize> {
        cx.update(|_, cx| input.read(cx).selected.clone())
    }

    /// Asks like the system does for an input method. It counts in UTF-16.
    fn ask<R>(
        input: &Entity<TextInput>,
        cx: &mut VisualTestContext,
        ask: impl FnOnce(&mut TextInput, &mut Window, &mut Context<TextInput>) -> R,
    ) -> R {
        let answer = cx.update(|window, cx| input.update(cx, |input, cx| ask(input, window, cx)));
        cx.run_until_parked();
        answer
    }

    /// The same key with Option on macOS and Ctrl elsewhere.
    fn by_word(key: &str) -> String {
        format!("{}-{key}", if cfg!(target_os = "macos") { "alt" } else { "ctrl" })
    }

    #[gpui::test]
    fn moves_and_selects_by_letter_word_and_line(cx: &mut TestAppContext) {
        let (input, cx) = input(cx);
        cx.simulate_input("fix the login");
        for (keys, start, end) in [
            (by_word("left"), 8, 8),
            (by_word("left"), 4, 4),
            (by_word("right"), 7, 7),
            ("right".into(), 8, 8),
            ("left".into(), 7, 7),
            (by_word("shift-right"), 7, 13),
            ("left".into(), 7, 7),
            (by_word("shift-left"), 4, 7),
            ("right".into(), 7, 7),
            ("shift-right".into(), 7, 8),
            ("shift-left shift-left".into(), 6, 7),
            ("shift-home".into(), 0, 7),
            ("shift-end".into(), 7, 13),
            ("end".into(), 13, 13),
            (by_word("right"), 13, 13),
        ] {
            cx.simulate_keystrokes(&keys);
            assert_eq!(selection(&input, cx), start..end, "{keys}");
        }
        cx.simulate_keystrokes(&by_word("backspace"));
        assert_eq!(text(&input, cx), "fix the ");
        cx.simulate_keystrokes("home");
        cx.simulate_keystrokes(&by_word("delete"));
        assert_eq!(text(&input, cx), " the ");
        cx.simulate_keystrokes("end");
        cx.dispatch_action(DeleteToStart);
        assert_eq!(text(&input, cx), "");
    }

    #[gpui::test]
    fn copies_without_a_change(cx: &mut TestAppContext) {
        let (input, cx) = input(cx);
        cx.simulate_input("fix login");
        cx.simulate_keystrokes("shift-home");
        cx.simulate_keystrokes(secondary!("c"));
        let copied = cx.read_from_clipboard().and_then(|item| item.text());
        assert_eq!(copied.as_deref(), Some("fix login"));
        assert_eq!(text(&input, cx), "fix login");
        // Nothing left to take back or to do again.
        cx.simulate_keystrokes(secondary!("shift-z"));
        assert_eq!(text(&input, cx), "fix login");
    }

    #[gpui::test]
    fn remembers_only_so_much(cx: &mut TestAppContext) {
        let (input, cx) = input(cx);
        ask(&input, cx, |input, _, cx| {
            (0..150).for_each(|at| input.set_text(&at.to_string(), cx));
            assert_eq!(input.undo.len(), 100);
        });
    }

    #[gpui::test]
    fn the_mouse_places_and_selects(cx: &mut TestAppContext) {
        let (input, cx) = input(cx);
        cx.simulate_input("fix the login");
        cx.run_until_parked();
        let at = |byte: usize, cx: &mut VisualTestContext| {
            cx.update(|_, cx| {
                let input = input.read(cx);
                let (bounds, line) = (input.bounds.unwrap(), input.line.as_ref().unwrap());
                point(bounds.left() + line.x_for_index(byte) + px(0.5), bounds.center().y)
            })
        };
        let down = |byte, count, shift, cx: &mut VisualTestContext| {
            let position = at(byte, cx);
            cx.simulate_event(MouseDownEvent {
                position,
                button: MouseButton::Left,
                modifiers: gpui::Modifiers { shift, ..Default::default() },
                click_count: count,
                first_mouse: false,
            });
        };
        let up = |cx: &mut VisualTestContext| {
            let position = at(0, cx);
            cx.simulate_mouse_up(position, MouseButton::Left, Default::default());
        };
        down(4, 1, false, cx);
        assert_eq!(selection(&input, cx), 4..4);
        let to = at(7, cx);
        cx.simulate_mouse_move(to, MouseButton::Left, Default::default());
        assert_eq!(selection(&input, cx), 4..7);
        up(cx);
        let to = at(13, cx);
        cx.simulate_mouse_move(to, None, Default::default());
        assert_eq!(selection(&input, cx), 4..7, "let go");
        down(10, 1, true, cx);
        up(cx);
        assert_eq!(selection(&input, cx), 4..10);
        down(5, 2, false, cx);
        up(cx);
        assert_eq!(selection(&input, cx), 4..7, "a word");
        down(5, 3, false, cx);
        up(cx);
        assert_eq!(selection(&input, cx), 0..13);

        cx.simulate_keystrokes("backspace");
        let place = cx.update(|_, cx| input.read(cx).bounds.unwrap().center());
        cx.simulate_click(place, Default::default());
        assert_eq!(selection(&input, cx), 0..0, "the placeholder is not text");
    }

    #[gpui::test]
    fn composes_with_an_input_method(cx: &mut TestAppContext) {
        let (input, cx) = input(cx);
        cx.simulate_input("👩 ");
        // The first letters of a word, still underlined.
        ask(&input, cx, |input, window, cx| {
            input.replace_and_mark_text_in_range(None, "に", Some(1..1), window, cx);
        });
        assert_eq!(text(&input, cx), "👩 に");
        let (marked, length, selected) = ask(&input, cx, |input, window, cx| {
            (
                input.marked_text_range(window, cx),
                input.text_length_utf16(window, cx),
                input.selected_text_range(false, window, cx).unwrap(),
            )
        });
        assert_eq!((marked, length), (Some(3..4), Some(4)));
        assert_eq!((selected.range, selected.reversed), (4..4, false));
        // The next one takes the place of what is underlined.
        ask(&input, cx, |input, window, cx| {
            input.replace_and_mark_text_in_range(None, "日本", None, window, cx);
        });
        assert_eq!(text(&input, cx), "👩 日本");
        ask(&input, cx, |input, window, cx| {
            input.unmark_text(window, cx);
            assert_eq!(input.marked_text_range(window, cx), None);
            let mut actual = None;
            assert_eq!(
                input.text_for_range(3..5, &mut actual, window, cx).as_deref(),
                Some("日本")
            );
            assert_eq!(actual, Some(3..5));
            input.set_selected_text_range(0..2, window, cx);
            input.replace_text_in_range(None, "", window, cx);
        });
        assert_eq!(text(&input, cx), " 日本");
        cx.simulate_keystrokes(secondary!("z"));
        assert_eq!(text(&input, cx), "👩 日本");
    }

    #[gpui::test]
    fn tells_the_system_where_the_text_is(cx: &mut TestAppContext) {
        let (input, cx) = input(cx);
        cx.simulate_input("fix login");
        cx.run_until_parked();
        ask(&input, cx, |input, window, cx| {
            let bounds = input.bounds.unwrap();
            let word = input.selection_bounds_for_range(4..9, bounds, window, cx);
            assert_eq!(word.len(), 1);
            assert!(word[0].left() > bounds.left() && word[0].size.width > px(0.));
            let start = point(word[0].left() + px(0.5), word[0].center().y);
            assert_eq!(input.character_index_for_point(start, window, cx), Some(4));
            let outside = point(bounds.right() + px(50.), bounds.bottom() + px(50.));
            assert_eq!(input.character_index_for_point(outside, window, cx), None);
        });
    }
}
