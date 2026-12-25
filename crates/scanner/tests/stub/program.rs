//! Stands in for `docker`, `gh` and `systemctl`, and hands on what `git` is
//! asked. See `mod.rs`.

use std::{
    env, fs,
    io::Write,
    path::PathBuf,
    process::{Command, exit},
    thread::sleep,
    time::Duration,
};

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let answers = PathBuf::from(env::var_os("STUB_ANSWERS").unwrap());
    let mut asked =
        fs::OpenOptions::new().create(true).append(true).open(answers.join("asked")).unwrap();
    asked.write_all((args.join(" ") + "\n").as_bytes()).unwrap();
    if let Some(git) = env::var_os("STUB_GIT") {
        exit(Command::new(git).args(&args).status().unwrap().code().unwrap());
    }

    let args = match args[0].as_str() {
        "--host" => &args[2..],
        "--remote=false" => &args[1..],
        _ => &args[..],
    };
    let name = match args[0].as_str() {
        "--version" => "version".into(),
        "ps" => "ps".into(),
        // Each repository on GitHub has its own answer.
        "api" => args.iter().find(|arg| arg.starts_with("owner=")).unwrap().clone(),
        _ => args[..2].join("-"),
    };
    // Does not answer while this file is there.
    while answers.join(format!("{name}.wait")).exists() {
        sleep(Duration::from_millis(5));
    }
    let answer = fs::read_to_string(answers.join(&name));
    print!("{}", match &answer {
        Err(_) if name == "version" => "Docker version 29.1.0, build stub\n",
        answer => answer.as_deref().unwrap(),
    });
    if let Ok(error) = fs::read_to_string(answers.join(name + ".err")) {
        eprintln!("{error}");
        exit(1);
    }
}
