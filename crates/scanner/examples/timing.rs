use std::{sync::Mutex, time::Instant};
use leftovers::{Options, scan_showing};
fn main() {
    let roots: Vec<_> = std::env::args().skip(1).map(Into::into).collect();
    for run in 1..=3 {
        let at = Instant::now();
        let last = Mutex::new((0, 0));
        let options = Options { roots: roots.clone(), ..Options::default() };
        let report = scan_showing(&options, &|early| {
            let r = &early.report;
            let now = (r.projects.len(), r.projects.iter().map(|p| p.worktrees.len()).sum::<usize>());
            println!("run {run} {:>6} ms  early: {} projects, {} worktrees", at.elapsed().as_millis(), now.0, now.1);
            *last.lock().unwrap() = now;
        });
        println!("run {run} {:>6} ms  done: {} projects, {} worktrees", at.elapsed().as_millis(), report.projects.len(), report.projects.iter().map(|p| p.worktrees.len()).sum::<usize>());
    }
    let at = Instant::now();
    let n = leftovers::processes::snapshot().processes.len();
    println!("processes alone: {} ms for {n}", at.elapsed().as_millis());
    let at = Instant::now();
    leftovers::docker::snapshot();
    println!("docker alone: {} ms", at.elapsed().as_millis());
}
