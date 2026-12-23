use leftovers::{Options, scan};

fn main() {
    let report = scan(&Options::default());
    println!("{}", serde_json::to_string_pretty(&report).unwrap());
}
