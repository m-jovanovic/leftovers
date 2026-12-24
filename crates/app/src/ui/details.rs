//! What is known about one thing, and what can be done with it.

use gpui::{
    AnyElement, Context, Div, FontWeight, Role, SharedString, Window, canvas, div, prelude::*, px,
};
use leftovers::model::{Agent, Container, Port, Process, PullRequest, Status, Volume, Worktree};

use super::{
    MainView,
    assets::Icon,
    controls::{
        CHECKING, bare_soft, code_path, code_words, icon, main_button, named, ring, soft_button,
    },
    text::visible,
    theme::{CODE, RADIUS, SIZE_SMALL, Theme},
};
use crate::{
    format::{amount, bytes, capital, full_date, plural, time_ago},
    items::{Item, Kind, agent_label},
};

struct Fact {
    term: &'static str,
    value: Value,
    /// Said after the value, softer.
    note: Option<String>,
    /// Takes the whole width.
    wide: bool,
}

enum Value {
    Text(String),
    /// Each on a line of its own.
    Lines(Vec<String>),
    Code(String),
    Command(String),
    Path(String),
}

impl Value {
    /// Paths, commands and names get a ground of their own and can be copied.
    fn in_a_block(&self) -> bool {
        matches!(self, Self::Code(_) | Self::Command(_) | Self::Path(_))
    }

    fn raw(&self) -> String {
        match self {
            Self::Text(text) | Self::Code(text) | Self::Command(text) | Self::Path(text) => {
                text.clone()
            }
            Self::Lines(lines) => lines.join("\n"),
        }
    }

    fn spoken(&self) -> String {
        match self {
            Self::Text(text) | Self::Code(text) | Self::Command(text) | Self::Path(text) => {
                visible(text)
            }
            Self::Lines(lines) => {
                lines.iter().map(|line| visible(line)).collect::<Vec<_>>().join("; ")
            }
        }
    }
}

fn fact(term: &'static str, value: Value) -> Fact {
    Fact { term, value, note: None, wide: false }
}

fn wide(term: &'static str, value: Value) -> Fact {
    Fact { wide: true, ..fact(term, value) }
}

fn text(text: impl Into<String>) -> Value {
    Value::Text(text.into())
}

/// A folder, and whether it still exists.
fn folder(path: &std::path::Path, missing: bool) -> Fact {
    Fact {
        note: missing.then(|| "(no longer there)".into()),
        ..wide("Folder", Value::Path(path.to_string_lossy().into_owned()))
    }
}

fn when(at: Option<i64>, now: i64) -> Value {
    text(at.map_or("Not known".into(), |at| format!("{} ({})", full_date(at), time_ago(at, now))))
}

fn agent(agent: Agent) -> Value {
    text(if agent == Agent::Unknown { "Not known" } else { agent_label(agent) })
}

fn about_worktree(w: &Worktree, now: i64) -> Vec<Fact> {
    let files = match (w.changed_files, w.untracked_files) {
        _ if w.folder_missing => "Gone with the folder".into(),
        (None, None) => "Could not be read".into(),
        (Some(0), Some(0)) => "No changes".into(),
        (changed, untracked) => {
            let number = |count: Option<u32>| {
                count.map_or("unknown number".into(), |count| count.to_string())
            };
            format!("{} changed, {} untracked", number(changed), number(untracked))
        }
    };
    let commits = match w.unpushed_commits {
        None if w.folder_missing => "Not checked".into(),
        None => "No remote, or could not be read".into(),
        Some(0) => "All on a remote branch".into(),
        // A squash merge leaves the commits themselves nowhere else.
        Some(_) if w.merged_pr.is_some() => "All in the merged pull request".into(),
        Some(count) => format!("{count} on no remote branch"),
    };
    let mut facts = vec![
        folder(&w.path, w.folder_missing),
        wide("Branch", w.branch.clone().map_or(text("None checked out"), Value::Code)),
    ];
    if let Some(PullRequest { number, title, merged_at, .. }) = &w.merged_pr {
        facts.push(Fact {
            note: Some(format!("(merged {})", time_ago(*merged_at, now))),
            ..wide("Pull request", text(format!("#{number} {title}")))
        });
    }
    if w.locked {
        facts.push(wide(
            "Locked",
            text(w.lock_reason.clone().unwrap_or("Yes, no reason given".into())),
        ));
    }
    facts.extend([
        fact("Files", text(files)),
        fact("Latest commit", w.head.clone().map_or(text("Could not be read"), Value::Code)),
        fact("Commits", text(commits)),
        fact("Made by", agent(w.agent)),
        fact("Last changed", when(w.last_activity_at, now)),
    ]);
    facts
}

/// Not a number: on macOS and Windows the scanner only learns that there are some.
fn about_port(Port { port, connections, exposed, .. }: &Port) -> String {
    let connected = if *connections > 0 { "something is connected" } else { "no connections seen" };
    let reach =
        if *exposed { "open to other machines on your network" } else { "this computer only" };
    format!("{port}, {connected}, {reach}")
}

fn about_process(p: &Process, now: i64) -> Vec<Fact> {
    let memory = match p.children.len() {
        0 => bytes(p.memory_bytes),
        count => format!(
            "{} with {}",
            bytes(p.memory_bytes),
            plural(count, "child process", "child processes")
        ),
    };
    let mut facts = vec![folder(&p.cwd, p.folder_missing)];
    // Not known until the first scan is done: it is not kept on the disk.
    if !p.command.is_empty() {
        facts.insert(0, wide("Command", Value::Command(p.command.clone())));
    }
    if !p.ports.is_empty() {
        facts.push(wide(
            if p.ports.len() == 1 { "Port" } else { "Ports" },
            Value::Lines(p.ports.iter().map(about_port).collect()),
        ));
    }
    facts.extend([
        fact("Process ID", text(p.pid.to_string())),
        fact(
            "Started by",
            text(p.started_by.clone().unwrap_or("No longer running, or not known".into())),
        ),
        fact("Memory", text(memory)),
        fact("Agent", agent(p.agent)),
        fact("Started", when(p.started_at, now)),
    ]);
    facts
}

fn about_container(c: &Container, now: i64) -> Vec<Fact> {
    let mut facts = vec![wide("Image", Value::Code(c.image.clone()))];
    facts.push(match &c.folder {
        Some(path) => folder(path, c.folder_missing),
        None => wide("Folder", text("None that is known")),
    });
    if !c.ports.is_empty() {
        let ports: Vec<String> = c.ports.iter().map(ToString::to_string).collect();
        facts.push(fact(if ports.len() == 1 { "Port" } else { "Ports" }, text(ports.join(", "))));
    }
    facts.push(fact(
        "Compose",
        text(c.compose_project.clone().unwrap_or("Not from Compose".into())),
    ));
    if !c.volumes.is_empty() {
        facts.push(wide(
            if c.volumes.len() == 1 { "Volume" } else { "Volumes" },
            Value::Lines(c.volumes.clone()),
        ));
    }
    facts.push(fact("Agent", agent(c.agent)));
    facts.push(fact(if c.running { "Running since" } else { "Stopped" }, when(c.changed_at, now)));
    facts.push(fact("Created", when(c.created_at, now)));
    facts
}

fn about_volume(v: &Volume, now: i64) -> Vec<Fact> {
    vec![
        wide("Name", Value::Code(v.name.clone())),
        wide(
            "Used by",
            if v.used_by.is_empty() {
                text("No container")
            } else {
                Value::Lines(v.used_by.clone())
            },
        ),
        fact("Compose", text(v.compose_project.clone().unwrap_or("Not from Compose".into()))),
        fact("Agent", agent(v.agent)),
        fact("Created", when(v.created_at, now)),
    ]
}

impl MainView {
    pub(super) fn details(
        &mut self,
        item: &Item,
        theme: &Theme,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let store = self.store.read(cx);
        let now = store.listed_at();
        let room = store.sizes.get(&item.target).copied();
        let mut facts = match &item.kind {
            Kind::Worktree(worktree) => about_worktree(worktree, now),
            Kind::Process { process, .. } => about_process(process, now),
            Kind::Container(container) => about_container(container, now),
            Kind::Volume(volume) => about_volume(volume, now),
        };
        facts.extend(room.map(|room| fact("Disk space", text(capital(&amount(room))))));
        let size = theme.size;
        let (blocks, mut short): (Vec<Fact>, Vec<Fact>) =
            facts.into_iter().partition(|fact| fact.wide && fact.value.in_a_block());
        // Those with a line to themselves first, so they leave no holes in the grid.
        short.sort_by_key(|fact| !fact.wide);
        let blocks: Vec<_> =
            blocks.into_iter().map(|fact| self.block(item, fact, theme, cx)).collect();
        let columns = match f32::from(size.width) {
            ..=640. => 2,
            ..=980. => 3,
            _ => 4,
        };
        div()
            .p(px(if size.narrow() { 14. } else { 18. }))
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(
                div()
                    .grid()
                    .grid_cols(if size.stacked() { 1 } else { 2 })
                    .gap(px(14.))
                    .children(blocks),
            )
            .child(
                div()
                    .grid()
                    .grid_cols(columns)
                    .gap_x(px(18.))
                    .gap_y(px(12.))
                    .children(short.into_iter().map(|fact| draw(fact, theme))),
            )
            .child(self.detail_buttons(item, theme, cx))
    }

    /// A path, a command or a name in full, on a ground of its own, to copy.
    fn block(
        &mut self,
        item: &Item,
        fact: Fact,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let spoken = spoken(&fact);
        let raw = fact.value.raw();
        let value = match &fact.value {
            Value::Path(path) => code_path(path),
            _ => code_words(&raw),
        };
        let name = SharedString::from(format!("{}:{}", item.id, fact.term));
        let copied = self.just_copied(&name);
        let focus = self.handle(name.clone(), cx);
        let press = theme.press;
        let copy = named(name.clone())
            .role(Role::Button)
            .aria_label(if copied {
                "Copied".into()
            } else {
                format!("Copy the {}", fact.term.to_lowercase())
            })
            .track_focus(&focus)
            .relative()
            .flex_none()
            .p(px(6.))
            .rounded(px(9.))
            .hover(move |style| style.bg(press))
            .focus_visible(ring(theme, ground(theme)))
            .on_click(cx.listener(move |this, _, _, cx| this.copy(name.clone(), raw.clone(), cx)))
            .child(
                icon(if copied { Icon::Check } else { Icon::Copy }, theme.ink_soft).size(px(14.)),
            )
            .child(in_view(&focus));
        div().child(term(fact.term, theme).mb(px(4.))).child(
            div()
                .flex()
                .items_start()
                .gap(px(8.))
                .rounded(RADIUS)
                .bg(ground(theme))
                .pl(px(12.))
                .pr(px(4.))
                .py(px(4.))
                .child(
                    div()
                        .id(fact.term)
                        .role(Role::Paragraph)
                        .aria_label(spoken)
                        .flex_1()
                        .min_w_0()
                        .py(px(4.))
                        .child(value)
                        .children(
                            fact.note
                                .map(|note| div().text_color(theme.ink_soft).child(visible(&note))),
                        ),
                )
                .child(copy),
        )
    }

    fn detail_buttons(&mut self, item: &Item, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let mut buttons: Vec<AnyElement> = Vec::new();
        // Anything less than probably done may still be somebody's work.
        if item.status == Status::ProbablyDone && self.store.read(cx).cleanable(item) {
            let target = item.target.clone();
            let focus = self.handle(format!("{}:clean", item.id), cx);
            let label = if self.store.read(cx).checking_first() { CHECKING } else { "Clean up…" };
            buttons.push(
                main_button("clean-up", label, theme)
                    .track_focus(&focus)
                    .aria_description("Shows the commands first")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.sheet_open(cx) {
                            this.store.update(cx, |store, cx| {
                                store.review(std::slice::from_ref(&target), cx)
                            });
                        }
                    }))
                    .child(in_view(&focus))
                    .into_any_element(),
            );
        }
        let mut copy =
            |what: &'static str, label: &'static str, done: &'static str, value: String| {
                buttons.push(self.copy_button(
                    format!("{}:{what}", item.id).into(),
                    label,
                    done,
                    value,
                    theme,
                    cx,
                ));
            };
        match &item.kind {
            Kind::Worktree(_) => {}
            Kind::Process { process, .. } => {
                copy("pid", "Copy process ID", "Process ID copied", process.pid.to_string());
            }
            Kind::Container(container) => {
                copy("container", "Copy container ID", "Container ID copied", container.id.clone());
            }
            Kind::Volume(_) => {}
        }
        if let Kind::Worktree(Worktree { merged_pr: Some(request), .. }) = &item.kind
            && request.url.starts_with("https://")
        {
            let url = request.url.clone();
            let focus = self.handle(format!("{}:github", item.id), cx);
            buttons.push(
                soft_button("open-github", "Open on GitHub", theme)
                    .track_focus(&focus)
                    .on_click(move |_, _, cx| cx.open_url(&url))
                    .child(in_view(&focus))
                    .into_any_element(),
            );
        }
        div().flex().flex_wrap().gap(px(8.)).mt(px(2.)).children(buttons)
    }

    /// A button that copies, and says so in place without changing its width.
    pub(super) fn copy_button(
        &mut self,
        name: SharedString,
        label: &'static str,
        done: &'static str,
        value: String,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let copied = self.just_copied(&name);
        let focus = self.handle(name.clone(), cx);
        let face = || div().flex().items_center().justify_center().gap(px(6.));
        let done_face = || face().child(icon(Icon::Check, theme.card)).child(done);
        bare_soft(name.clone(), if copied { done } else { label }, theme)
            .track_focus(&focus)
            .map(|button| {
                let (ink, press) = (theme.ink, theme.press);
                if copied {
                    button.bg(ink).border_color(ink).text_color(theme.card)
                } else {
                    button.hover(move |style| style.bg(press))
                }
            })
            .on_click(cx.listener(move |this, _, _, cx| this.copy(name.clone(), value.clone(), cx)))
            .child(
                // Both wordings take their room; one of them is seen.
                div()
                    .relative()
                    .child(div().invisible().h_0().child(face().child(label)))
                    .child(div().invisible().child(done_face()))
                    .child(
                        if copied { done_face() } else { face().child(label) }.absolute().inset_0(),
                    ),
            )
            .child(in_view(&focus))
            .into_any_element()
    }
}

/// Asks the list to scroll when the keyboard reaches something out of view.
pub(super) fn in_view(focus: &gpui::FocusHandle) -> AnyElement {
    let focus = focus.clone();
    canvas(
        move |bounds, window, _| {
            if focus.is_focused(window) && window.last_input_was_keyboard() {
                window.request_autoscroll(bounds);
            }
        },
        |_, (), _, _| {},
    )
    .absolute()
    .inset_0()
    .into_any_element()
}

/// Behind what a terminal would show.
fn ground(theme: &Theme) -> gpui::Hsla {
    theme.ground
}

fn term(term: &'static str, theme: &Theme) -> Div {
    div()
        .text_size(SIZE_SMALL)
        .line_height(px(16.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme.ink_soft)
        .child(term)
}

fn spoken(fact: &Fact) -> String {
    let value = [fact.value.spoken(), fact.note.clone().unwrap_or_default()].join(" ");
    format!("{}: {}", fact.term, value.trim())
}

fn draw(fact: Fact, theme: &Theme) -> impl IntoElement + use<> {
    let value = match &fact.value {
        Value::Lines(lines) => div().children(lines.iter().map(|line| div().child(visible(line)))),
        Value::Code(code) => div().font_family(CODE).text_size(SIZE_SMALL).child(visible(code)),
        Value::Command(command) => code_words(command),
        Value::Path(path) => code_path(path),
        Value::Text(text) => div().child(visible(text)),
    };
    div()
        .id(fact.term)
        .role(Role::Paragraph)
        .aria_label(spoken(&fact))
        .min_w_0()
        .when(fact.wide, Styled::col_span_full)
        .child(term(fact.term, theme))
        .child(
            div().flex().flex_wrap().gap_x(px(6.)).child(value.min_w_0().max_w_full()).children(
                fact.note.map(|note| div().text_color(theme.ink_soft).child(visible(&note))),
            ),
        )
}
