//! Turns command lines into short names, and hides secrets in them.

use super::RawProcess;

/// The last part of a path. Command lines from every system pass through
/// here, so both separators count everywhere.
pub fn base(path: &str) -> &str {
    path.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or(path)
}

/// A program's name without its folder, `.exe` or a login shell's dash.
pub fn program(path: &str) -> &str {
    let name = base(path);
    let name = name.strip_prefix('-').filter(|rest| !rest.is_empty()).unwrap_or(name);
    for extension in [".exe", ".cmd", ".bat", ".com"] {
        if let Some(cut) = name.len().checked_sub(extension.len())
            && cut > 0
            && name.is_char_boundary(cut)
            && name[cut..].eq_ignore_ascii_case(extension)
        {
            return &name[..cut];
        }
    }
    name
}

/// The command line as separate words. Programs that rewrite their title, as
/// npm does, end up with all of it in the first argument.
pub fn words(process: &RawProcess) -> Vec<&str> {
    let exe = process.exe.as_ref().map(|exe| exe.to_string_lossy());
    match process.args.as_slice() {
        [] => vec![process.name.as_str()],
        [title]
            if title.contains(' ')
                && !title.starts_with(['/', '\\'])
                && title.as_bytes().get(1) != Some(&b':')
                && exe.as_deref() != Some(title.as_str()) =>
        {
            title.split_whitespace().collect()
        }
        args => args.iter().map(String::as_str).collect(),
    }
}

/// Programs that run a script; the script says more than they do.
pub fn is_runtime(program: &str) -> bool {
    let program = program.to_ascii_lowercase();
    matches!(
        program.as_str(),
        "node" | "nodejs" | "bun" | "deno" | "tsx" | "ts-node" | "ruby" | "php" | "java" | "dotnet"
    ) || is_python(&program)
}

fn is_python(program: &str) -> bool {
    program.strip_prefix("python").or_else(|| program.strip_prefix("pypy")).is_some_and(|version| {
        version.trim_end_matches('w').chars().all(|c| c.is_ascii_digit() || c == '.')
    })
}

/// Programs whose first word says what they do, such as `cargo run`.
pub fn has_subcommands(program: &str) -> bool {
    matches!(
        program.to_ascii_lowercase().as_str(),
        "npm"
            | "npx"
            | "pnpm"
            | "pnpx"
            | "yarn"
            | "bun"
            | "bunx"
            | "deno"
            | "corepack"
            | "node-gyp"
            | "next"
            | "nuxt"
            | "nuxi"
            | "astro"
            | "vite"
            | "vitest"
            | "ng"
            | "nx"
            | "turbo"
            | "lerna"
            | "remix"
            | "react-router"
            | "react-scripts"
            | "vue-cli-service"
            | "webpack"
            | "gatsby"
            | "storybook"
            | "sb"
            | "expo"
            | "wrangler"
            | "prisma"
            | "firebase"
            | "docusaurus"
            | "svelte-kit"
            | "playwright"
            | "convex"
            | "supabase"
            | "tauri"
            | "cargo"
            | "go"
            | "dotnet"
            | "aspire"
            | "docker"
            | "docker-compose"
            | "podman"
            | "make"
            | "just"
            | "task"
            | "gradle"
            | "gradlew"
            | "mvn"
            | "mvnw"
            | "rails"
            | "rake"
            | "bundle"
            | "jekyll"
            | "flask"
            | "celery"
            | "jupyter"
            | "uv"
            | "uvx"
            | "poetry"
            | "pipenv"
            | "hatch"
            | "django-admin"
            | "mix"
            | "hugo"
            | "caddy"
            | "php"
            | "composer"
            | "temporal"
            | "stripe"
            | "ngrok"
            | "flutter"
            | "dart"
    )
}

/// Script names that say nothing without the package they belong to.
fn is_generic(stem: &str) -> bool {
    matches!(
        stem,
        "index"
            | "main"
            | "cli"
            | "bin"
            | "server"
            | "start"
            | "run"
            | "app"
            | "dist"
            | "cmd"
            | "mcp"
    )
}

/// Options followed by a value, so that the value is not taken for a word.
fn takes_value(flag: &str) -> bool {
    matches!(
        flag,
        "-r" | "--require"
            | "--import"
            | "--loader"
            | "--experimental-loader"
            | "--conditions"
            | "-C"
            | "--dir"
            | "--cwd"
            | "--prefix"
            | "-w"
            | "--workspace"
            | "-F"
            | "--filter"
            | "--project"
            | "--manifest-path"
            | "--config"
            | "-c"
            | "-f"
            | "-A"
            | "--file"
            | "-I"
            | "-W"
            | "-X"
            | "-cp"
            | "-classpath"
            | "--class-path"
            | "--module-path"
            | "--depsfile"
            | "--runtimeconfig"
            | "--additionalprobingpath"
    )
}

fn without_options<'a>(words: &[&'a str]) -> Vec<&'a str> {
    let mut kept = Vec::new();
    let mut skip = false;
    for word in words {
        if std::mem::take(&mut skip) {
            continue;
        }
        if word.starts_with('-') {
            skip = takes_value(word);
        } else {
            kept.push(*word);
        }
    }
    kept
}

/// The file a runtime was asked to run. `None` for inline code, modules and
/// subcommands such as `bun run`.
pub fn script<'a>(words: &[&'a str]) -> Option<&'a str> {
    let (runtime, rest) = words.split_first()?;
    let runtime = program(runtime).to_ascii_lowercase();
    if !is_runtime(&runtime) {
        return None;
    }
    let inline: &[&str] = match runtime.as_str() {
        _ if is_python(&runtime) => &["-c", "-m"],
        "php" => &["-S", "-r"],
        "java" => return None,
        _ => &["-e", "--eval", "-p", "--print", "-pe"],
    };
    let mut rest = rest.iter();
    let mut first = loop {
        let word = rest.next()?;
        if inline.contains(word) {
            return None;
        }
        if !word.starts_with('-') {
            break *word;
        }
        if takes_value(word) {
            rest.next();
        }
    };
    if matches!(runtime.as_str(), "deno" | "bun") && first == "run"
        || runtime == "dotnet" && first == "exec"
    {
        first = without_options(rest.as_slice()).into_iter().next()?;
    }
    let is_file = first.contains(['.', '/', '\\'])
        || !matches!(runtime.as_str(), "deno" | "bun" | "dotnet" | "node" | "nodejs");
    // `node server` runs server.js; the others would treat it as a command.
    (is_file || runtime.starts_with("node")).then_some(first)
}

/// The npm package a script belongs to, such as `@openai/codex`.
pub fn package(script: &str) -> Option<String> {
    let script = script.replace('\\', "/");
    let (_, inside) = script.rsplit_once("node_modules/")?;
    let mut parts = inside.split('/').filter(|part| !part.is_empty());
    let first = parts.next()?;
    if first == ".bin" {
        return parts.next().map(|name| program(name).to_owned());
    }
    match (first.starts_with('@'), parts.next()) {
        (true, Some(second)) => Some(format!("{first}/{second}")),
        _ => Some(first.to_owned()),
    }
}

fn stem(file: &str) -> &str {
    let name = base(file);
    match name.rsplit_once('.') {
        Some((stem, "js" | "mjs" | "cjs" | "ts" | "mts" | "cts" | "tsx" | "jsx")) => stem,
        _ => name,
    }
}

/// What a script is called by the people who run it, if it is a known tool
/// and not one of the project's own files.
fn tool(script: &str) -> Option<String> {
    let stem = stem(script);
    let package_manager = match stem {
        "npm-cli" => Some("npm"),
        "npx-cli" => Some("npx"),
        "pnpm" | "npm" | "npx" | "corepack" => Some(stem),
        _ if stem == "yarn" || stem.starts_with("yarn-") => Some("yarn"),
        _ => None,
    };
    if let Some(name) = package_manager {
        return Some(name.to_owned());
    }
    let slashed = script.replace('\\', "/");
    let in_bin = slashed.rsplit('/').nth(1).is_some_and(|dir| dir == "bin" || dir == ".bin");
    let package = package(script);
    if in_bin && !is_generic(stem) && (package.is_some() || !stem.contains('.')) {
        return Some(program(stem).to_owned());
    }
    let package = package?;
    match package.rsplit('/').next() {
        Some(short) if !is_generic(short) => Some(short.to_owned()),
        _ => Some(package),
    }
}

/// Like `without_options`, but gives up at the first option it does not know:
/// the word behind it may be its value, as in `vite --port 5173`.
fn subcommands<'a>(words: &[&'a str]) -> Vec<&'a str> {
    let known = |word: &str| {
        !word.starts_with('-')
            || takes_value(word)
            || word.contains('=')
            || matches!(word, "-y" | "--yes" | "-s" | "--silent" | "-q" | "--quiet" | "--bun")
    };
    let end = words.iter().position(|word| !known(word)).unwrap_or(words.len());
    without_options(&words[..end])
}

/// `cargo` + `run --release` = `cargo run`.
fn with_subcommand(tool: &str, rest: &[&str]) -> String {
    let mut name = tool.to_owned();
    if !has_subcommands(program(tool)) {
        return name;
    }
    // Stop at `--`: what follows belongs to the program being started.
    let own = rest.split(|word| *word == "--").next().unwrap_or_default();
    let words = subcommands(own);
    let plain = |word: &&&str| {
        word.len() <= 40
            && word.chars().all(|c| c.is_ascii_alphanumeric() || "@/:._-".contains(c))
            && !word.contains("://")
            && !word.chars().all(|c| c.is_ascii_digit())
    };
    let Some(first) = words.first().filter(plain) else { return name };
    if tool == "vite" && matches!(*first, "dev" | "serve") || tool == "vite" && first.contains('/')
    {
        return name;
    }
    name.push(' ');
    name.push_str(first);
    if matches!(*first, "run" | "run-script" | "exec" | "x" | "dlx" | "task" | "compose" | "tool")
        && let Some(second) = words.get(1).filter(plain)
        // The program's own arguments follow after the options.
        && own.iter().skip_while(|word| *word != first).nth(1) == Some(second)
    {
        name.push(' ');
        name.push_str(second);
    }
    name
}

/// What a person would call this process: `vite`, not `node`.
pub fn display_name(process: &RawProcess) -> String {
    let words = words(process);
    let name = describe(&words);
    if name.is_empty() { process.name.clone() } else { hide_secrets(&name) }
}

fn describe(words: &[&str]) -> String {
    let Some((first, rest)) = words.split_first() else { return String::new() };
    let original = program(first).trim_end_matches(':');
    let lower = original.to_ascii_lowercase();
    let runtime = if is_python(&lower) { "python" } else { lower.as_str() };

    if lower == "java" {
        return java(rest);
    }
    if !is_runtime(&lower) {
        return with_subcommand(original, rest);
    }
    if runtime == "python"
        && let Some(at) = rest.iter().position(|word| *word == "-m")
        && rest[..at].iter().all(|word| word.starts_with('-'))
        && let Some(module) = rest.get(at + 1)
    {
        return format!("python -m {module}");
    }
    let Some(script) = script(words) else {
        return match runtime {
            "php" if rest.contains(&"-S") => "php -S".to_owned(),
            "python" | "node" | "ruby" => runtime.to_owned(),
            _ => with_subcommand(runtime, rest),
        };
    };
    let at = rest.iter().position(|word| *word == script).unwrap_or(0);
    let after = &rest[at + 1..];
    let file = base(script);

    if runtime == "dotnet" {
        return match file {
            "dotnet-watch.dll" => "dotnet watch".to_owned(),
            _ => format!("dotnet {file}"),
        };
    }
    if matches!(runtime, "python" | "ruby" | "php") {
        let slashed = script.replace('\\', "/").to_ascii_lowercase();
        let installed = slashed.contains("bin/") || slashed.contains("/scripts/");
        if installed && !file.contains('.') {
            return with_subcommand(file, after);
        }
        if installed && file.to_ascii_lowercase().ends_with(".exe") {
            return with_subcommand(program(file), after);
        }
        return match (file, without_options(after).first()) {
            ("manage.py" | "artisan", Some(command)) => format!("{runtime} {file} {command}"),
            _ => format!("{runtime} {file}"),
        };
    }
    match tool(script) {
        Some(tool) => with_subcommand(&tool, after),
        None => format!("{runtime} {file}"),
    }
}

fn java(rest: &[&str]) -> String {
    if rest.iter().any(|word| word.contains("GradleDaemon")) {
        return "gradle daemon".to_owned();
    }
    if let Some(at) = rest.iter().position(|word| *word == "-jar")
        && let Some(jar) = rest.get(at + 1)
    {
        return format!("java {}", base(jar));
    }
    match without_options(rest).first() {
        Some(class) => format!("java {}", class.rsplit(['.', '/']).next().unwrap_or(class)),
        None => "java".to_owned(),
    }
}

/// The full command line, as it could be typed, without the secrets.
pub fn command(process: &RawProcess) -> String {
    if process.args.is_empty() {
        return match &process.exe {
            Some(exe) => exe.display().to_string(),
            None => process.name.clone(),
        };
    }
    let quoted: Vec<String> = hide_in_args(&process.args)
        .into_iter()
        .map(|arg| {
            let plain = !arg.is_empty() && !arg.contains(char::is_whitespace);
            match (plain || process.args.len() == 1, arg.contains('"')) {
                (true, _) => arg,
                (false, true) => format!("'{arg}'"),
                (false, false) => format!("\"{arg}\""),
            }
        })
        .collect();
    quoted.join(" ").trim().to_owned()
}

const HIDDEN: &str = "***";

fn is_secret_name(name: &str) -> bool {
    let name = name.trim_start_matches('-').to_ascii_lowercase();
    // `--no-auth`, `--ssl-keyfile k.pem`, `--max-tokens 4096`.
    let harmless = name.starts_with("no-")
        || ["file", "path", "dir", "tokenizer"].iter().any(|end| name.ends_with(end))
        || name.contains("tokens") && ["max", "num"].iter().any(|part| name.contains(part));
    if harmless {
        return false;
    }
    ["token", "secret", "passw", "passphrase", "credential", "authorization", "key"]
        .iter()
        .any(|part| name.contains(part))
        || name
            .split(['-', '_', '.'])
            .any(|part| matches!(part, "pass" | "auth" | "pat" | "sig" | "jwt" | "bearer"))
        || name.ends_with("pwd") && name != "pwd"
        || name.ends_with("cookie")
}

/// Whether `name=value` holds a secret. `PWD` is a folder in an environment
/// and a password in a connection string.
fn is_secret_pair(name: &str, value: &str) -> bool {
    let folder = value.starts_with('/') || value.as_bytes().get(1) == Some(&b':');
    is_secret_name(name) || name.eq_ignore_ascii_case("pwd") && !folder
}

/// Whether `name:value` is a header or JSON: `X-Api-Key: ...`, `"token":"..."`.
/// `npm run token:refresh` is neither.
fn is_secret_field(name: &str, value: &str) -> bool {
    let name = name.to_ascii_lowercase();
    is_secret_name(&name)
        && (value.starts_with([' ', '"', '\''])
            || ["authorization", "api-key", "auth-token", "cookie"]
                .iter()
                .any(|header| name.ends_with(header)))
}

/// Keys that are recognisable by how they start, wherever they appear.
fn is_known_secret(word: &str) -> bool {
    word.len() >= 16
        && [
            "sk-",
            "sk_",
            "rk_",
            "ghp_",
            "gho_",
            "ghs_",
            "ghu_",
            "ghr_",
            "github_pat_",
            "glpat-",
            "xoxb-",
            "xoxp-",
            "xoxa-",
            "xoxs-",
            "xapp-",
            "AKIA",
            "AIza",
            "npm_",
            "pypi-",
            "dckr_pat_",
            "hf_",
            "gsk_",
            "whsec_",
            "ya29.",
            "eyJ",
        ]
        .iter()
        .any(|start| word.starts_with(start))
}

/// Finds the values of short options that take a password in some programs
/// and mean something harmless in others: `mysql -psecret`, `psql -p 5432`.
#[derive(Default)]
struct PasswordOptions {
    /// The option, and whether its value may be attached or follow.
    options: &'static [(&'static str, bool, bool)],
    value_is_next: bool,
}

impl PasswordOptions {
    /// Where the secret starts in this word, if there is one.
    fn feed(&mut self, word: &str) -> Option<usize> {
        if std::mem::take(&mut self.value_is_next) {
            return Some(0);
        }
        if let Some(&(option, _, follows)) =
            self.options.iter().find(|(option, ..)| word.starts_with(option))
            && word.len() == option.len()
        {
            self.value_is_next = follows;
            return None;
        }
        if let Some((option, ..)) =
            self.options.iter().find(|(option, attached, _)| *attached && word.starts_with(option))
        {
            return Some(option.len());
        }
        match program(word).to_ascii_lowercase().as_str() {
            // `-p app` asks for the password and opens the database `app`.
            "mysql" | "mysqldump" | "mysqladmin" | "mysqlimport" | "mysqlsh" | "mariadb"
            | "mariadb-dump" | "mariadb-admin" => self.options = &[("-p", true, false)],
            "mongo" | "mongosh" | "mongodump" | "mongorestore" | "mongoexport" | "mongoimport"
            | "login" => self.options = &[("-p", false, true)],
            "sshpass" => self.options = &[("-p", true, true)],
            "redis-cli" | "valkey-cli" => self.options = &[("-a", false, true)],
            "sqlcmd" | "bcp" => self.options = &[("-P", true, true)],
            "curl" => {
                self.options =
                    &[("-u", true, true), ("--user", false, true), ("--proxy-user", false, true)];
            }
            "&&" | "||" | "|" | ";" => self.options = &[],
            _ if word.ends_with(';') => self.options = &[],
            _ => {}
        }
        None
    }
}

fn hide_in_args(args: &[String]) -> Vec<String> {
    let mut hide_next = false;
    let mut passwords = PasswordOptions::default();
    let mut previous = "";
    args.iter()
        .map(|arg| {
            // Several words that a shell will take apart, or a rewritten title.
            let flag = previous.trim_start_matches(['-', '/']).to_ascii_lowercase();
            let is_text = args.len() == 1
                || previous.len() > flag.len()
                    && (flag.len() <= 4 && flag.ends_with('c') || flag == "command");
            previous = arg;

            if std::mem::take(&mut hide_next) && !arg.starts_with('-') {
                return HIDDEN.to_owned();
            }
            if is_text {
                return hide_secrets(arg);
            }
            if let Some(start) = passwords.feed(arg) {
                return format!("{}{HIDDEN}", &arg[..start]);
            }
            hide_next =
                arg.starts_with('-') && !arg.contains(['=', ' ', ':']) && is_secret_name(arg);
            // All of `API_KEY=...` or `Authorization: ...`, whatever is in it.
            let end = arg
                .find(|c: char| !c.is_ascii_alphanumeric() && !"-_.".contains(c))
                .unwrap_or(arg.len());
            let (name, value) = (&arg[..end], arg.get(end + 1..).unwrap_or_default());
            let secret = arg[end..].starts_with('=') && is_secret_name(name)
                || arg[end..].starts_with(':') && is_secret_field(name, value);
            if secret && !value.is_empty() {
                let secret = value.trim_start();
                let start = arg.len() - secret.len() + split_scheme(secret).0.len();
                return format!("{}{HIDDEN}", &arg[..start]);
            }
            hide(arg, false)
        })
        .collect()
}

/// Hides secrets inside one piece of text, which may be a whole command, as
/// in `sh -c "API_KEY=... vite"`.
pub fn hide_secrets(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut passwords = PasswordOptions::default();
    let mut rest = text;
    while !rest.is_empty() {
        let space = rest.find(|c: char| !c.is_whitespace()).unwrap_or(rest.len());
        out.push_str(&rest[..space]);
        rest = &rest[space..];
        let word = rest.split(char::is_whitespace).next().unwrap_or_default();
        let shown = passwords.feed(word).unwrap_or(word.len());
        out.push_str(&rest[..shown]);
        rest = &rest[shown..];
        if shown < word.len() {
            rest = skip_value(rest, true, &mut out);
        }
    }
    hide(&out, true)
}

/// `spaces_end_values`: this is a command, not one argument that may have
/// spaces in it.
fn hide(text: &str, spaces_end_values: bool) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    // The name in front of the current position, such as `API_KEY`.
    let mut name = String::new();
    let mut hide_word = false;

    while let Some(c) = rest.chars().next() {
        let starts_word = name.is_empty();
        if c.is_whitespace() {
            if name.starts_with('-') && is_secret_name(&name) {
                hide_word = true;
            }
            name.clear();
        } else if hide_word {
            hide_word = false;
            if c != '-' {
                rest = skip_value(rest, spaces_end_values, &mut out);
                continue;
            }
            name.push(c);
        } else if c == '=' && is_secret_pair(&name, &rest[1..]) {
            name.clear();
            out.push(c);
            rest = skip_value(&rest[1..], spaces_end_values, &mut out);
            continue;
        } else if c == ':' && is_secret_field(&name, &rest[1..]) {
            name.clear();
            let value = rest[1..].trim_start();
            out.push_str(&rest[..rest.len() - value.len()]);
            // An unquoted value can have several words, up to the quote that
            // the whole header is in.
            rest = match value.find(['"', '\'']) {
                Some(end) if end > 0 => {
                    out.push_str(split_scheme(value).0);
                    out.push_str(HIDDEN);
                    &value[end..]
                }
                _ => skip_value(value, spaces_end_values, &mut out),
            };
            continue;
        } else if rest.starts_with("://") {
            out.push_str("://");
            rest = &rest[3..];
            let end = rest
                .find(|c: char| c.is_whitespace() || "/?#\"'".contains(c))
                .unwrap_or(rest.len());
            if let Some(at) = rest[..end].rfind('@') {
                out.push_str(HIDDEN);
                rest = &rest[at..];
            }
            name.clear();
            continue;
        } else if starts_word && c.is_ascii_alphanumeric() && {
            let end = rest
                .find(|c: char| !c.is_ascii_alphanumeric() && !"-_.".contains(c))
                .unwrap_or(rest.len());
            is_known_secret(&rest[..end])
        } {
            rest = skip_value(rest, spaces_end_values, &mut out);
            continue;
        } else if c.is_alphanumeric() || "-_.".contains(c) {
            name.push(c);
        } else if !"\"'".contains(c) {
            // Quotes are kept out so that `"token":` still counts as a name.
            name.clear();
        }
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    out
}

/// `Bearer abc` is a kind of secret, which may be shown, and the secret.
fn split_scheme(value: &str) -> (&str, &str) {
    let scheme = value.split_inclusive(' ').next().unwrap_or_default();
    let known = ["bearer ", "basic ", "token "].contains(&scheme.to_ascii_lowercase().as_str());
    value.split_at(if known { scheme.len() } else { 0 })
}

/// Replaces the value at the start of `text` and returns what follows it.
fn skip_value<'a>(text: &'a str, spaces_end_values: bool, out: &mut String) -> &'a str {
    let (scheme, text) = split_scheme(text);
    out.push_str(scheme);
    if let Some(quote) = text.chars().next().filter(|c| matches!(c, '"' | '\'')) {
        out.push(quote);
        out.push_str(HIDDEN);
        let inside = &text[1..];
        return inside.find(quote).map_or("", |end| &inside[end..]);
    }
    let end = text
        .find(|c: char| spaces_end_values && c.is_whitespace() || "&;\"'".contains(c))
        .unwrap_or(text.len());
    if end > 0 {
        out.push_str(HIDDEN);
    }
    &text[end..]
}
