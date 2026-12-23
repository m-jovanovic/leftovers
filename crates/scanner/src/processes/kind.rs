//! Tells agents, editors, terminals and shells apart from the programs
//! people run with them.

use super::{RawProcess, name};
use crate::model::Agent;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    Agent(Agent),
    Editor(String),
    /// A terminal, a multiplexer or a remote login.
    Terminal(String),
    /// A shell someone types into.
    Shell(String),
    /// A shell running one command or script, such as `sh -c "vite"`.
    ShellCommand,
    /// `login`, which sits between a terminal and its shell.
    Login,
    /// Runs another program and waits for it, such as `sudo`.
    Wrapper,
    /// Adopts processes whose parent has exited.
    Init,
    /// Starts programs for the desktop. Being its child says nothing about
    /// what else has closed.
    Launcher,
    /// Keeps services running on purpose.
    Supervisor(String),
    /// Git, language servers and other helpers.
    Tool,
    /// Runs project scripts, such as npm. Never a reason on its own to think
    /// that somebody still has it open.
    Runner,
    Other,
}

impl Kind {
    /// Whether what runs below is a separate thing from what runs above.
    pub fn separates(&self) -> bool {
        matches!(
            self,
            Kind::Agent(_)
                | Kind::Editor(_)
                | Kind::Terminal(_)
                | Kind::Login
                | Kind::Init
                | Kind::Launcher
                | Kind::Supervisor(_)
        )
    }
}

pub fn agent_name(agent: Agent) -> &'static str {
    match agent {
        Agent::ClaudeCode => "Claude Code",
        Agent::Codex => "Codex",
        Agent::Cursor => "Cursor",
        Agent::Unknown => "An agent",
    }
}

pub fn classify(process: &RawProcess) -> Kind {
    let words = name::words(process);
    let slashed = |text: &str| text.replace('\\', "/").to_ascii_lowercase();
    let mut exe =
        process.exe.as_ref().map(|exe| slashed(&exe.to_string_lossy())).unwrap_or_default();
    // macOS gives the path as it was typed, such as `target/debug/api`.
    if !exe.is_empty() && !exe.starts_with('/') {
        exe.insert(0, '/');
    }
    let first = words.first().copied().unwrap_or_default();
    let title = name::program(first).to_ascii_lowercase();
    // The file is harder to fake than the title, but one file can go by many
    // names: busybox, or Claude Code's `versions/2.1.0`.
    let program = match name::program(&exe) {
        "" | "busybox" | "coreutils" => title.clone(),
        name => name.to_owned(),
    };
    let script = name::script(&words).map(slashed).unwrap_or_default();
    let process_name = process.name.to_ascii_lowercase();

    // What a project builds may have any name, also that of an agent or editor.
    let built_here =
        ["/target/debug/", "/target/release/", "/bin/debug/", "/bin/release/", "/go-build"]
            .iter()
            .any(|part| exe.contains(part));
    if built_here {
        return Kind::Other;
    }
    if let Some(kind) = agent(&words, &exe, &program, &title, &script) {
        return kind;
    }
    if script.contains("/@google/gemini-cli/") {
        return Kind::Editor("Gemini CLI".to_owned());
    }
    if process.name.starts_with("Relay(") {
        return Kind::Terminal("WSL".to_owned());
    }
    if let Some(kind) = known_program(process, &words, &exe, &program, &title, &process_name) {
        return kind;
    }
    if is_helper(&exe, &program, &script, &words) {
        return Kind::Tool;
    }
    if name::is_runtime(&program)
        || name::has_subcommands(&program)
        || name::has_subcommands(&title)
    {
        return Kind::Runner;
    }
    Kind::Other
}

fn agent(words: &[&str], exe: &str, program: &str, title: &str, script: &str) -> Option<Kind> {
    // Claude's desktop app is not Claude Code, though it can start it.
    let desktop = exe.contains("/claude.app/contents/") && !exe.contains("claude-code")
        || exe.contains("/anthropicclaude/")
        || exe.contains("/windowsapps/claude_");
    if desktop {
        return Some(Kind::Editor("Claude".to_owned()));
    }

    let runs_package = |package: &str| {
        let inside = format!("node_modules/{package}/");
        // `npx @openai/codex`, but not `npm install @openai/codex`.
        let launched = words.iter().take(5).any(|word| {
            word.strip_prefix(package).is_some_and(|rest| rest.is_empty() || rest.starts_with('@'))
        }) && words.iter().take(4).any(|word| {
            matches!(
                name::program(word),
                "npx" | "bunx" | "pnpx" | "npx-cli.js" | "exec" | "dlx" | "x"
            )
        });
        exe.contains(&inside) || script.contains(&inside) || launched
    };
    let is = |name: &str| program == name || title == name || name::base(script) == name;

    if is("claude")
        || exe.contains("/claude/versions/")
        || runs_package("@anthropic-ai/claude-code")
        || script.ends_with("/@anthropic-ai/claude-code/cli.js")
    {
        return Some(Kind::Agent(Agent::ClaudeCode));
    }
    let codex_binary = |name: &str| {
        name.starts_with("codex helper")
            || name.strip_prefix("codex-").is_some_and(|rest| {
                ["x86_64-", "aarch64-", "linux-sandbox", "app-server"]
                    .iter()
                    .any(|part| rest.starts_with(part))
            })
    };
    if is("codex") || codex_binary(program) || runs_package("@openai/codex") {
        return Some(Kind::Agent(Agent::Codex));
    }
    let cursor_folder = |path: &str| {
        [
            "/cursor.app/contents/",
            "/.cursor-server/",
            "/cursor-agent/versions/",
            "/appdata/local/programs/cursor/",
            "/program files/cursor/",
        ]
        .iter()
        .any(|part| path.contains(part))
    };
    let extension = exe.contains("/extensions/") || script.contains("/extensions/");
    if !extension
        && (is("cursor")
            || is("cursor-agent")
            || program.starts_with("cursor helper")
            || program.starts_with("cursor-") && program.ends_with(".appimage")
            || cursor_folder(exe)
            || cursor_folder(script))
    {
        return Some(Kind::Agent(Agent::Cursor));
    }
    None
}

/// Programs that detach themselves on purpose, so that a parent that has
/// exited says nothing about whether they are still needed.
pub fn detaches_itself(process: &RawProcess) -> bool {
    let words = name::words(process);
    let exe = process.exe.as_ref().map(|exe| exe.to_string_lossy()).unwrap_or_default();
    let title = words.first().copied().unwrap_or_default();
    let known = [exe.as_ref(), title].iter().any(|path| {
        let program = name::program(path).to_ascii_lowercase();
        matches!(
            program.trim_end_matches(':'),
            // Databases, queues and model servers.
            "postgres" | "postmaster" | "mysqld" | "mariadbd" | "mongod" | "redis-server"
                | "valkey-server" | "memcached" | "clickhouse" | "clickhouse-server"
                | "cockroach" | "etcd" | "influxd" | "minio" | "meilisearch" | "nats-server"
                | "sqlservr" | "ollama"
                // Container engines and the virtual machines under them. They
                // hold the ports that containers publish.
                | "docker desktop" | "dockerd" | "docker-proxy" | "containerd" | "limactl"
                | "colima" | "vfkit" | "krunkit" | "gvproxy" | "orbstack" | "orbstack helper"
                | "rootlesskit" | "rootlessport" | "slirp4netns" | "pasta"
                // Tunnels and shared connections.
                | "ssh" | "autossh"
                | "bazel" | "adb" | "sccache" | "eslint_d" | "prettierd"
        ) || program.starts_with("com.docker.")
            || program.starts_with("qemu-system-")
    });
    let script = name::script(&words).unwrap_or_default().replace('\\', "/");
    known
        // Build servers, kept for the next build.
        || script.contains("/nx/src/daemon/")
        || name::base(&script) == "VBCSCompiler.dll"
        || words.iter().any(|word| {
            let option = word.trim_start_matches(['/', '-']).to_ascii_lowercase();
            word.contains("GradleDaemon")
                || word.contains("KotlinCompileDaemon")
                || option.starts_with("nodemode:") && option.len() < word.len()
        })
}

/// The process that .NET Aspire's orchestrator works for. It detaches from
/// the app host, watches it, and exits after it.
pub fn works_for(process: &RawProcess) -> Option<u32> {
    let words = name::words(process);
    let program = name::program(words.first()?).to_ascii_lowercase();
    if !matches!(program.as_str(), "dcp" | "dcpctrl" | "dcpproc") {
        return None;
    }
    let at = words.iter().position(|word| *word == "--monitor")?;
    words.get(at + 1)?.parse().ok()
}

/// Name of the file, and what to call it.
const EDITORS: &[(&str, &str)] = &[
    ("code", "VS Code"),
    ("code-insiders", "VS Code"),
    ("code - insiders", "VS Code"),
    ("code-tunnel", "VS Code"),
    ("code-server", "VS Code"),
    ("codium", "VSCodium"),
    ("vscodium", "VSCodium"),
    ("windsurf", "Windsurf"),
    ("zed", "Zed"),
    ("zed-editor", "Zed"),
    ("zed-remote-server", "Zed"),
    ("idea", "IntelliJ IDEA"),
    ("idea64", "IntelliJ IDEA"),
    ("webstorm", "WebStorm"),
    ("webstorm64", "WebStorm"),
    ("pycharm", "PyCharm"),
    ("pycharm64", "PyCharm"),
    ("goland", "GoLand"),
    ("goland64", "GoLand"),
    ("rider", "Rider"),
    ("rider64", "Rider"),
    ("rider.backend", "Rider"),
    ("clion", "CLion"),
    ("clion64", "CLion"),
    ("phpstorm", "PhpStorm"),
    ("phpstorm64", "PhpStorm"),
    ("rubymine", "RubyMine"),
    ("rubymine64", "RubyMine"),
    ("rustrover", "RustRover"),
    ("rustrover64", "RustRover"),
    ("studio", "Android Studio"),
    ("studio64", "Android Studio"),
    ("devenv", "Visual Studio"),
    ("xcode", "Xcode"),
    ("sublime_text", "Sublime Text"),
    ("vim", "Vim"),
    ("gvim", "Vim"),
    ("macvim", "Vim"),
    ("nvim", "Neovim"),
    ("neovide", "Neovim"),
    ("emacs", "Emacs"),
    ("hx", "Helix"),
    ("helix", "Helix"),
    ("nano", "nano"),
    // Agents without a label of their own.
    ("opencode", "opencode"),
    ("gemini", "Gemini CLI"),
    ("aider", "Aider"),
];

/// macOS apps and server folders, wherever inside them the program sits.
const EDITOR_FOLDERS: &[(&str, &str)] = &[
    ("/visual studio code.app/", "VS Code"),
    ("/visual studio code - insiders.app/", "VS Code"),
    ("/.vscode-server/", "VS Code"),
    ("/.vscode-server-insiders/", "VS Code"),
    ("/vscodium.app/", "VSCodium"),
    ("/windsurf.app/", "Windsurf"),
    ("/.windsurf-server/", "Windsurf"),
    ("/zed.app/", "Zed"),
    ("/intellij idea.app/", "IntelliJ IDEA"),
    ("/webstorm.app/", "WebStorm"),
    ("/pycharm.app/", "PyCharm"),
    ("/goland.app/", "GoLand"),
    ("/rider.app/", "Rider"),
    ("/android studio.app/", "Android Studio"),
    ("/sublime text.app/", "Sublime Text"),
];

const TERMINALS: &[(&str, &str)] = &[
    ("terminal", "Terminal"),
    ("iterm2", "iTerm"),
    ("ghostty", "Ghostty"),
    ("kitty", "kitty"),
    ("alacritty", "Alacritty"),
    ("wezterm", "WezTerm"),
    ("wezterm-gui", "WezTerm"),
    ("wezterm-mux-server", "WezTerm"),
    ("warp", "Warp"),
    ("warp-terminal", "Warp"),
    ("hyper", "Hyper"),
    ("tabby", "Tabby"),
    ("rio", "Rio"),
    ("gnome-terminal-server", "GNOME Terminal"),
    ("kgx", "GNOME Console"),
    ("ptyxis", "Ptyxis"),
    ("ptyxis-agent", "Ptyxis"),
    ("konsole", "Konsole"),
    ("yakuake", "Yakuake"),
    ("xfce4-terminal", "Xfce Terminal"),
    ("mate-terminal", "MATE Terminal"),
    ("lxterminal", "LXTerminal"),
    ("tilix", "Tilix"),
    ("terminator", "Terminator"),
    ("guake", "Guake"),
    ("foot", "foot"),
    ("footserver", "foot"),
    ("xterm", "xterm"),
    ("urxvt", "urxvt"),
    ("urxvtd", "urxvt"),
    ("st", "st"),
    ("windowsterminal", "Windows Terminal"),
    ("openconsole", "Windows Terminal"),
    ("conhost", "Windows Console"),
    ("mintty", "mintty"),
    ("conemu", "ConEmu"),
    ("conemu64", "ConEmu"),
    ("conemuc", "ConEmu"),
    ("conemuc64", "ConEmu"),
    ("tmux", "tmux"),
    ("tmux: server", "tmux"),
    ("screen", "screen"),
    ("zellij", "Zellij"),
    ("dtach", "dtach"),
    ("abduco", "abduco"),
    ("mosh-server", "Mosh"),
    ("sshd", "SSH"),
    ("sshd-session", "SSH"),
    ("sshd-auth", "SSH"),
    ("dropbear", "SSH"),
];

const SHELLS: &[(&str, &str)] = &[
    ("sh", "sh"),
    ("bash", "bash"),
    ("zsh", "zsh"),
    ("fish", "fish"),
    ("dash", "dash"),
    ("ash", "ash"),
    ("ksh", "ksh"),
    ("mksh", "mksh"),
    ("tcsh", "tcsh"),
    ("csh", "csh"),
    ("nu", "Nushell"),
    ("elvish", "Elvish"),
    ("xonsh", "xonsh"),
    ("pwsh", "PowerShell"),
    ("powershell", "PowerShell"),
    ("cmd", "Command Prompt"),
];

fn lookup(table: &[(&str, &str)], name: &str) -> Option<String> {
    table.iter().find(|(file, _)| *file == name).map(|(_, friendly)| (*friendly).to_owned())
}

fn known_program(
    process: &RawProcess,
    words: &[&str],
    exe: &str,
    program: &str,
    title: &str,
    process_name: &str,
) -> Option<Kind> {
    let plugin = exe.contains("/extensions/");
    if !plugin {
        if let Some((_, name)) = EDITOR_FOLDERS.iter().find(|(folder, _)| exe.contains(folder)) {
            return Some(Kind::Editor((*name).to_owned()));
        }
        if let Some(name) = lookup(EDITORS, program).or_else(|| lookup(EDITORS, title)) {
            return Some(Kind::Editor(name));
        }
    }
    // Its program is called "stable".
    if exe.contains("/warp.app/") {
        return Some(Kind::Terminal("Warp".to_owned()));
    }
    // iTerm keeps its sessions in a server named after its version.
    if program.starts_with("itermserver") {
        return Some(Kind::Terminal("iTerm".to_owned()));
    }
    let terminal = lookup(TERMINALS, program)
        .or_else(|| lookup(TERMINALS, title))
        // `sshd: me@pts/0` and `tmux: server` replace their own name.
        .or_else(|| lookup(TERMINALS, title.split(':').next().unwrap_or_default()))
        .or_else(|| lookup(TERMINALS, process_name));
    if let Some(name) = terminal {
        return Some(Kind::Terminal(name));
    }
    if let Some(name) = lookup(SHELLS, program) {
        let rest = words.get(1..).unwrap_or_default();
        let command = match program {
            "cmd" => cmd_runs_command(rest),
            "pwsh" | "powershell" => powershell_runs_command(rest),
            _ => shell_runs_command(rest),
        };
        if process.pid == 1 {
            // A container that was started with a shell.
            return Some(Kind::Launcher);
        }
        return Some(if command { Kind::ShellCommand } else { Kind::Shell(name) });
    }

    let all = words.join(" ");
    if all.contains("God Daemon") || all.replace('\\', "/").contains("pm2/lib/Daemon.js") {
        return Some(Kind::Supervisor("pm2".to_owned()));
    }
    if program.starts_with("containerd-shim") {
        return Some(Kind::Supervisor("a container".to_owned()));
    }
    Some(match program {
        "login" => Kind::Login,
        "sudo" | "su" | "doas" | "env" | "timeout" | "time" | "nohup" | "setsid" | "nice"
        | "ionice" | "stdbuf" | "script" | "unbuffer" | "caffeinate" | "bwrap" | "sandbox-exec"
        | "direnv" | "winpty" | "winpty-agent" => Kind::Wrapper,
        "systemd" | "launchd" => Kind::Init,
        "init" if process.pid == 1 => Kind::Init,
        "conmon" | "docker-init" | "tini" | "dumb-init" | "catatonit" if process.pid != 1 => {
            Kind::Supervisor("a container".to_owned())
        }
        "supervisord" | "runsv" | "runsvdir" | "s6-supervise" | "s6-svscan" | "cron" | "crond"
        | "atd" => Kind::Supervisor(program.to_owned()),
        "services" => Kind::Supervisor("Windows Services".to_owned()),
        "init" | "explorer" | "svchost" | "winlogon" | "wininit" | "userinit" | "sihost"
        | "taskhostw" | "runtimebroker" | "finder" | "gnome-shell" | "plasmashell" => {
            Kind::Launcher
        }
        _ if process.name == "SessionLeader" => Kind::Launcher,
        _ => return None,
    })
}

fn shell_runs_command(args: &[&str]) -> bool {
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        if matches!(*arg, "--rcfile" | "--init-file" | "--init-command" | "-C" | "-o" | "-O" | "+O")
        {
            args.next();
        } else if let Some(flag) = arg.strip_prefix("--") {
            if flag == "command" || flag.starts_with("command=") {
                return true;
            }
        } else if let Some(flags) = arg.strip_prefix('-') {
            // `-c`, and joined forms such as `-lc`.
            if flags.contains('c') {
                return true;
            }
        } else if !arg.starts_with('+') {
            // A script file.
            return true;
        }
    }
    false
}

fn cmd_runs_command(args: &[&str]) -> bool {
    args.iter().find_map(|arg| match arg.get(..2)?.to_ascii_lowercase().as_str() {
        "/c" | "/r" => Some(true),
        "/k" => Some(false),
        _ => None,
    }) == Some(true)
}

fn powershell_runs_command(args: &[&str]) -> bool {
    let flags: Vec<String> = args
        .iter()
        .filter_map(|arg| arg.strip_prefix(['-', '/']))
        .map(|flag| flag.trim_start_matches('-').to_ascii_lowercase())
        .collect();
    // Parameters may be shortened, down to `-c`.
    let given = |full: &str, shortest: usize| {
        flags.iter().any(|flag| flag.len() >= shortest && full.starts_with(flag.as_str()))
    };
    if given("noexit", 3) {
        return false;
    }
    given("command", 1)
        || given("file", 1)
        || given("encodedcommand", 1)
        || flags.iter().any(|flag| flag == "ec")
        || args.first().is_some_and(|arg| !arg.starts_with(['-', '/']))
}

/// A browser window somebody opened, not one that a program controls.
fn is_plain_browser(program: &str, words: &[&str]) -> bool {
    let browser = matches!(
        program,
        "chrome"
            | "google chrome"
            | "google-chrome"
            | "chromium"
            | "chromium-browser"
            | "firefox"
            | "firefox-bin"
            | "msedge"
            | "microsoft edge"
            | "brave"
            | "brave browser"
            | "vivaldi"
            | "opera"
    );
    browser
        && !words.iter().any(|word| {
            let flag = word.trim_start_matches('-');
            flag.len() < word.len()
                && ["headless", "remote-debugging", "enable-automation", "marionette", "juggler"]
                    .iter()
                    .any(|start| flag.starts_with(start))
        })
}

fn is_helper(exe: &str, program: &str, script: &str, words: &[&str]) -> bool {
    if program == "git" || program.starts_with("git-") || is_plain_browser(program, words) {
        return true;
    }
    let editor_plugin = [exe, script].iter().any(|path| {
        ["/.vscode", "/.cursor", "/.windsurf"].iter().any(|folder| path.contains(folder))
            && path.contains("/extensions/")
    });
    if editor_plugin {
        return true;
    }
    let package = name::package(script).unwrap_or_default();
    let module = match words.iter().position(|word| *word == "-m") {
        Some(at) if name::is_runtime(program) => words.get(at + 1).copied().unwrap_or_default(),
        _ => "",
    };
    [program, name::base(script), package.as_str(), module].iter().any(|name| {
        let name = name.to_ascii_lowercase();
        matches!(
            name.as_str(),
            "ssh"
                | "ssh-agent"
                | "gpg-agent"
                | "watchman"
                // Leaves the program it reports crashes for on purpose.
                | "chrome_crashpad_handler"
                | "crashpad_handler"
                | "crashpad-handler"
                | "gopls"
                | "clangd"
                | "pylsp"
                | "jdtls"
                | "tsserver.js"
                | "typingsinstaller.js"
                | "omnisharp"
                | "omnisharp.dll"
        ) || ["language-server", "language_server", "languageserver", "langserver", "rust-analyzer"]
            .iter()
            .any(|part| name.contains(part))
            || name.starts_with("fsnotifier")
            || name.ends_with("-lsp")
    })
}
