//! Stands in for the scanner in the tests of src/scanner.rs. The first
//! `--root` says how to behave.

use std::{process::exit, thread::sleep, time::Duration};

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
