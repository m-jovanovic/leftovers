//! What the person got back, once the commands have run. Only what is known to
//! be gone counts, and disk space only as far as it was measured.

use gpui::{FontWeight, Role, div, prelude::*, px};

use super::{
    art,
    assets::Icon,
    theme::{SIZE_SMALL, Theme},
};
use crate::{format::bytes, store::Frees};

/// One number and what it counts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Win {
    /// "4" or "1.2 GB".
    number: String,
    /// "worktrees gone".
    words: &'static str,
    /// Which ones, when that says something.
    which: Option<String>,
    sort: Sort,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sort {
    Worktree,
    Process,
    Container,
    Volume,
    Port,
    Memory,
    Disk,
}

impl Win {
    pub fn spoken(&self) -> String {
        let which = self.which.as_ref().map(|which| format!(": {which}")).unwrap_or_default();
        format!("{} {}{which}", self.number, self.words)
    }
}

/// Without zeros. Empty when nothing worked.
pub fn wins(freed: &Frees) -> Vec<Win> {
    let some = |sort, count: usize, one, many| {
        (count > 0).then(|| Win {
            number: count.to_string(),
            words: if count == 1 { one } else { many },
            which: None,
            sort,
        })
    };
    let ports = some(Sort::Port, freed.ports.len(), "port free again", "ports free again");
    // Less than a megabyte is not worth a word.
    let memory = (freed.memory >= 1 << 20).then(|| Win {
        number: bytes(freed.memory),
        words: "of memory back",
        which: None,
        sort: Sort::Memory,
    });
    let room = freed.disk.parts(cfg!(windows)).into_iter().map(|(size, place)| Win {
        number: bytes(size.bytes),
        words: if place == "inside Docker" { "free inside Docker" } else { "of disk space back" },
        which: size.at_least.then(|| "or more, not all was measured".into()),
        sort: Sort::Disk,
    });
    let rest = [
        some(Sort::Worktree, freed.worktrees, "worktree gone", "worktrees gone"),
        ports.map(|win| Win { which: Some(named(&freed.ports)), ..win }),
        memory,
        some(Sort::Process, freed.processes, "process stopped", "processes stopped"),
        some(Sort::Container, freed.containers, "container gone", "containers gone"),
        some(Sort::Volume, freed.volumes, "volume gone", "volumes gone"),
    ];
    room.chain(rest.into_iter().flatten()).collect()
}

/// Every port if they fit on a line, or the first two and how many more.
fn named(ports: &[u16]) -> String {
    let names: Vec<String> = ports.iter().map(u16::to_string).collect();
    let all = names.join(", ");
    if names.len() < 3 || all.len() <= 23 {
        return all;
    }
    format!("{} and {} more", names[..2].join(", "), names.len() - 2)
}

/// A card for each, with its number large.
pub fn cards(wins: &[Win], theme: &Theme) -> impl IntoElement + use<> {
    // Four look better in two rows of two.
    let most = if theme.size.narrow() || wins.len() == 4 { 2 } else { 3 };
    div()
        .id("got-back")
        .role(Role::List)
        .aria_label("What you got back")
        .grid()
        .grid_cols(most.min(wins.len().max(1)) as u16)
        .gap(px(10.))
        .children(wins.iter().enumerate().map(|(ix, win)| card(ix, win, theme)))
}

fn card(ix: usize, win: &Win, theme: &Theme) -> impl IntoElement + use<> {
    let (shape, colors) = match win.sort {
        Sort::Worktree => (Icon::Worktree, theme.worktree),
        Sort::Process | Sort::Port | Sort::Memory => (Icon::Process, theme.process),
        Sort::Container => (Icon::Container, theme.container),
        Sort::Volume | Sort::Disk => (Icon::Volume, theme.volume),
    };
    art::card(theme)
        .id(("win", ix))
        .role(Role::ListItem)
        .aria_label(win.spoken())
        .p(px(14.))
        .min_w_0()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .mb(px(8.))
                .font_weight(FontWeight::BOLD)
                .text_size(px(30.))
                .line_height(px(38.))
                .whitespace_nowrap()
                .child(win.number.clone())
                .child(art::tile(shape, colors)),
        )
        .child(div().font_weight(FontWeight::SEMIBOLD).child(win.words))
        .children(win.which.clone().map(|which| {
            div().text_size(SIZE_SMALL).text_color(theme.ink_soft).truncate().child(which)
        }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(freed: Frees) -> Vec<String> {
        wins(&freed).iter().map(Win::spoken).collect()
    }

    #[test]
    fn says_what_came_back_and_nothing_else() {
        assert_eq!(said(Frees::default()), Vec::<String>::new());
        assert_eq!(
            said(Frees {
                worktrees: 4,
                processes: 1,
                ports: vec![3001, 5173],
                memory: 1288490189,
                ..Frees::default()
            }),
            [
                "4 worktrees gone",
                "2 ports free again: 3001, 5173",
                "1.2 GB of memory back",
                "1 process stopped"
            ]
        );
        assert_eq!(
            said(Frees { volumes: 1, containers: 2, memory: 900, ..Frees::default() }),
            ["2 containers gone", "1 volume gone"]
        );
    }

    #[test]
    fn names_only_a_few_ports() {
        let ports = |count: u16| (1..=count).collect::<Vec<_>>();
        assert_eq!(named(&ports(1)), "1");
        assert_eq!(named(&ports(4)), "1, 2, 3, 4");
        assert_eq!(named(&[3001, 5174, 6380, 8000, 24678]), "3001, 5174 and 3 more");
    }
}
