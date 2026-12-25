//! Builds `program.rs`, since a script would not run on every system. It
//! answers from files in the folder `STUB_ANSWERS` names, and writes down in
//! `asked` what it was asked.

use std::{
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

/// Makes a folder `bin` in `home` with a stand-in for each of `names`.
pub fn programs(home: &Path, names: &[&str]) -> PathBuf {
    let folder = home.join("bin");
    fs::create_dir_all(&folder).unwrap();
    let file = |name: &str| folder.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    let source =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("stub").join("program.rs");
    let first = file(names[0]);
    let built = Command::new("rustc").arg(source).arg("-o").arg(&first).current_dir(home).output();
    let built = built.unwrap();
    assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));
    for name in &names[1..] {
        fs::hard_link(&first, file(name)).unwrap();
    }
    folder
}

/// The search path with `bin` in front.
pub fn path_with(bin: &Path) -> OsString {
    let path = std::env::var_os("PATH").unwrap();
    let folders = std::iter::once(bin.to_path_buf()).chain(std::env::split_paths(&path));
    std::env::join_paths(folders).unwrap()
}

/// An engine on this machine that is not there, unless a test makes the file.
pub fn docker_host(home: &Path) -> String {
    match cfg!(windows) {
        true => "npipe:////./pipe/leftovers-no-such-engine".into(),
        false => format!("unix://{}", home.join("docker.sock").display()),
    }
}
