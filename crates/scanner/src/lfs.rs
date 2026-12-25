//! Tells whether a file of Git LFS is what git has, without running git-lfs.
//!
//! Git keeps a short text in place of such a file, the pointer, which holds the
//! SHA-256 of the contents. git-lfs would find that out too, but it also writes
//! into the repository and runs programs that the repository can name.

use std::{
    fs::{self, File},
    io::{self, Read},
    path::Path,
};

use sha2::{Digest, Sha256};

/// Whether the pointer to the file at `path` is the object `id`. `None` when
/// the file is larger than `limit`, which then stays as it is, or cannot be
/// read. Otherwise its size is taken off `limit`.
pub fn is_unchanged(path: &Path, id: &str, limit: &mut u64) -> Option<bool> {
    // Opening anything but a file could wait forever.
    let size = fs::symlink_metadata(path).ok().filter(|found| found.is_file())?.len();
    *limit = limit.checked_sub(size)?;
    let pointer = pointer(File::open(path).ok()?).ok()?;
    let object = [format!("blob {}\0", pointer.len()).as_bytes(), pointer.as_bytes()].concat();
    let found = match id.len() {
        40 => hex(&sha1_smol::Sha1::from(&object).digest().bytes()),
        _ => hex(&Sha256::digest(&object)),
    };
    Some(found == id)
}

/// What git-lfs would write for these contents.
fn pointer(mut contents: impl Read) -> io::Result<String> {
    let mut hash = Sha256::new();
    let mut size = 0;
    let mut part = vec![0; 128 * 1024];
    loop {
        match contents.read(&mut part) {
            Ok(0) => break,
            Ok(read) => {
                hash.update(&part[..read]);
                size += read;
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    let hash = hex(&hash.finalize());
    Ok(format!("version https://git-lfs.github.com/spec/v1\noid sha256:{hash}\nsize {size}\n"))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_the_pointer_of_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.bin");
        fs::write(&path, "hello\n").unwrap();
        // From `git lfs clean < a.bin | git hash-object --stdin`, and the same
        // in a repository with SHA-256.
        let ids = [
            "fa61e1ef71c9908c0926776a4aa3504b3a27f159",
            "1c5ac4e154105b910c1c5c26c4036981f067333b8e8a89497097534de08ddada",
        ];
        for id in ids {
            assert_eq!(is_unchanged(&path, id, &mut 6), Some(true));
            assert_eq!(is_unchanged(&path, id, &mut 5), None);
            let mut limit = 10;
            assert_eq!(is_unchanged(&path, &id.replace('a', "b"), &mut limit), Some(false));
            assert_eq!(limit, 4);
            assert_eq!(is_unchanged(dir.path(), id, &mut 1000), None);
        }
        fs::write(&path, "hellO\n").unwrap();
        assert_eq!(is_unchanged(&path, ids[0], &mut 6), Some(false));
    }
}
