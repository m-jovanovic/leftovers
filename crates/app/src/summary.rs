//! The sentence at the top of the window: what can go, and is it safe?

use crate::items::Group;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Summary {
    /// The headline up to the words "probably done", which are set as a label.
    pub lead: String,
    /// One sentence for each kind of thing.
    pub detail: Vec<String>,
}

pub fn summarise(_groups: &[Group]) -> Summary {
    Summary { lead: "Nothing is".into(), detail: Vec::new() }
}
