//! Stands in for the scanner in the tests of src/scanner.rs. The first
//! `--root` says how to behave.

use std::{
    fs::File,
    io::Write,
    process::{Command, exit},
    thread::sleep,
    time::Duration,
};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.get(2).map(String::as_str) {
        Some("echo") => {
            println!(r#"{{ "schemaVersion": 1, "somethingNew": null, "args": {args:?} }}"#);
        }
        Some("flood") => {
            let filler = "x".repeat(1_000_000);
            eprintln!("{filler}");
            println!(r#"{{ "schemaVersion": 1, "filler": "{filler}" }}"#);
        }
        Some("slow") => {
            sleep(Duration::from_millis(1500));
            println!(r#"{{ "schemaVersion": 1, "pid": {} }}"#, std::process::id());
        }
        Some("hang") => sleep(Duration::from_secs(45)),
        // Starts a second program, as the real one starts git, and waits for it.
        Some("family") => {
            let program = std::env::current_exe().unwrap();
            let mut child =
                Command::new(program).args(["", "", "grow", "", &args[4]]).spawn().unwrap();
            child.wait().unwrap();
        }
        Some("grow") => {
            let mut file = File::create(&args[4]).unwrap();
            for _ in 0..600 {
                file.write_all(b".").unwrap();
                sleep(Duration::from_millis(50));
            }
        }
        Some("garbage") => println!("Segmentation fault"),
        Some("future") => println!(r#"{{ "schemaVersion": 2 }}"#),
        Some("unversioned") => println!("{{}}"),
        Some("fail") => {
            eprintln!("no such luck");
            exit(3);
        }
        _ => {}
    }
}
