//! Stands in for the `docker` command. See `stub_docker` in `cli.rs`.

use std::{env, fs, io::Write, path::PathBuf, process::exit};

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let answers = PathBuf::from(env::var_os("STUB_ANSWERS").unwrap());
    let mut asked =
        fs::OpenOptions::new().create(true).append(true).open(answers.join("asked")).unwrap();
    asked.write_all((args.join(" ") + "\n").as_bytes()).unwrap();

    let args = if args[0] == "--host" { &args[2..] } else { &args[..] };
    if args[0] == "--version" {
        println!("Docker version 29.1.0, build stub");
        return;
    }
    let name = if args[0] == "ps" { "ps".into() } else { args[..2].join("-") };
    print!("{}", fs::read_to_string(answers.join(&name)).unwrap());
    if let Ok(error) = fs::read_to_string(answers.join(name + ".err")) {
        eprintln!("{error}");
        exit(1);
    }
}
