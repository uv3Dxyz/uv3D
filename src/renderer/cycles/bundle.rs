//! Load bundled DLLs and GPU programs by absolute path on first Cycles use.
//! Windows and Cycles both require real files. Build a complete private cache
//! before publishing it, and compare the bytes before reusing a previous copy.
use std::{
    fs, io,
    path::{Path, PathBuf},
};

type Files<'a> = &'a [(&'a str, &'a [u8])];

#[cfg(feature = "cycles")]
pub(super) fn runtime() -> io::Result<PathBuf> {
    let (version, files): (&str, Files<'_>) =
        include!(concat!(env!("OUT_DIR"), "/cycles_bundle.rs"));
    let parent = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(std::env::temp_dir)
        .join("uv3D")
        .join("runtime");
    install(&parent, version, files)
}

fn matches(dir: &Path, files: Files<'_>) -> bool {
    // Reject extra DLLs, symlinks, partial installations and modified files.
    let mut count = 0;
    for folder in [dir.to_owned(), dir.join("lib")] {
        if !fs::symlink_metadata(&folder).is_ok_and(|m| m.is_dir()) {
            return false;
        }
        let Ok(entries) = fs::read_dir(&folder) else {
            return false;
        };
        for entry in entries {
            let Ok(entry) = entry else {
                return false;
            };
            if entry.path() == dir.join("lib") {
                continue;
            }
            if !entry.file_type().is_ok_and(|t| t.is_file()) {
                return false;
            }
            count += 1;
        }
    }
    count == files.len()
        && files.iter().all(|&(name, data)| {
            let path = dir.join(name);
            fs::symlink_metadata(&path).is_ok_and(|m| m.is_file() && m.len() == data.len() as u64)
                && fs::read(path).is_ok_and(|b| b == data)
        })
}

fn install(parent: &Path, version: &str, files: Files<'_>) -> io::Result<PathBuf> {
    fs::create_dir_all(parent)?;
    // Keep an invalid installation untouched. Reuse the same repaired copy
    // across launches even when the original has extra or modified files.
    let mut dir = parent.join(version);
    for suffix in 1.. {
        if !dir.try_exists()? {
            break;
        }
        if matches(&dir, files) {
            return Ok(dir);
        }
        dir = parent.join(format!("{version}-{suffix}"));
    }
    let stage = tempfile::Builder::new()
        .prefix("cycles-")
        .tempdir_in(parent)?;
    fs::create_dir(stage.path().join("lib"))?;
    for &(name, data) in files {
        fs::write(stage.path().join(name), data)?;
    }
    match fs::rename(stage.path(), &dir) {
        Ok(()) => Ok(dir),
        // Another instance may have finished the identical installation.
        Err(_) if matches(&dir, files) => Ok(dir),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const TEST: Files<'_> = &[("engine.dll", b"v6"), ("lib/kernel.zst", b"kernel")];

    #[test]
    fn concurrent_first_run_and_modified_cache() {
        let root = tempfile::tempdir().unwrap();
        let paths = std::thread::scope(|s| {
            let a = s.spawn(|| install(root.path(), "a", TEST).unwrap());
            let b = install(root.path(), "a", TEST).unwrap();
            (a.join().unwrap(), b)
        });
        assert_eq!(paths.0, paths.1);
        assert!(matches(&paths.0, TEST));
        fs::write(paths.0.join("engine.dll"), b"v5").unwrap();
        let new = install(root.path(), "a", TEST).unwrap();
        assert_ne!(paths.0, new);
        assert!(matches(&new, TEST));
        assert_eq!(install(root.path(), "a", TEST).unwrap(), new);
        assert_eq!(fs::read(paths.0.join("engine.dll")).unwrap(), b"v5");
        fs::write(new.join("unknown.dll"), b"").unwrap();
        assert!(!matches(&new, TEST));
    }
}
