//! GPUI's list only knows the height of lines it has drawn. This keeps a
//! height for every line, guessed until it is seen, so the scrollbar has the
//! right size and the keyboard can go to a line that was never drawn.

use std::{cell::RefCell, rc::Rc};

use gpui::{ListAlignment, ListOffset, ListState, Pixels, px};

#[derive(Clone)]
pub struct LongList {
    pub state: ListState,
    heights: Rc<RefCell<Vec<Pixels>>>,
}

impl LongList {
    pub fn new() -> Self {
        Self { state: ListState::new(0, ListAlignment::Top, px(400.)), heights: Rc::default() }
    }

    /// Lines `from..from + old` became these, with a guess of their heights.
    pub fn splice(&self, from: usize, old: usize, new: Vec<Pixels>) {
        self.state.splice(from..from + old, new.len());
        self.heights.borrow_mut().splice(from..from + old, new);
    }

    pub fn reset(&self, heights: Vec<Pixels>) {
        self.state.reset(heights.len());
        self.heights.replace(heights);
    }

    /// Notes the real heights of the lines on screen.
    fn measure(&self) {
        let bottom = self.state.viewport_bounds().bottom();
        let mut heights = self.heights.borrow_mut();
        for (ix, height) in
            heights.iter_mut().enumerate().skip(self.state.logical_scroll_top().item_ix)
        {
            match self.state.bounds_for_item(ix) {
                Some(bounds) if bounds.top() < bottom => *height = bounds.size.height,
                _ => break,
            }
        }
    }

    /// How far down it is, and how far it can go.
    pub fn position(&self) -> (Pixels, Pixels) {
        self.measure();
        let heights = self.heights.borrow();
        let top = self.state.logical_scroll_top();
        let above = heights.iter().take(top.item_ix).copied().sum::<Pixels>() + top.offset_in_item;
        let total = heights.iter().copied().sum::<Pixels>();
        (above, (total - self.state.viewport_bounds().size.height).max(px(0.)))
    }

    pub fn scroll_to(&self, down: Pixels) {
        let mut offset_in_item = down.max(px(0.));
        let heights = self.heights.borrow();
        for (item_ix, height) in heights.iter().enumerate() {
            if offset_in_item < *height {
                self.state.scroll_to(ListOffset { item_ix, offset_in_item });
                return;
            }
            offset_in_item -= *height;
        }
        self.state.scroll_to(ListOffset { item_ix: heights.len(), offset_in_item: px(0.) });
    }

    /// Scrolls as little as needed to show a line, `below` from the top and
    /// `over` whatever floats at the bottom.
    pub fn show(&self, line: usize, below: Pixels, over: Pixels) {
        let (at, _) = self.position();
        let (top, height) = {
            let heights = self.heights.borrow();
            let Some(height) = heights.get(line).copied() else { return };
            (heights.iter().take(line).copied().sum::<Pixels>(), height)
        };
        let view = self.state.viewport_bounds().size.height - over;
        if top - below < at {
            self.scroll_to(top - below);
        } else if top + height > at + view {
            // A tall line shows its start.
            self.scroll_to((top + height - view).min(top - below));
        }
    }
}
