//! Cargo integration for the optional, self-contained Cycles build.
//! The runtime can be assembled from source or supplied by a binary build.
use std::{
    env, fs,
    hash::{DefaultHasher, Hasher},
    io::{self, Write},
    path::{Path, PathBuf},
};

#[path = "sdk.rs"]
mod source;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn variable(key: &str) -> Option<String> {
    println!("cargo:rerun-if-env-changed={key}");
    env::var(key).ok().filter(|v| !v.is_empty())
}

fn prebuilt(dir: &Path) -> Result<Vec<(String, PathBuf)>> {
    let mut files = vec![];
    for prefix in ["", "lib/"] {
        let path = dir.join(prefix);
        if !prefix.is_empty() && !path.exists() {
            continue;
        }
        println!("cargo:rerun-if-changed={}", path.display());
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            if !entry.file_type()?.is_file() {
                continue;
            }
            let name = entry
                .file_name()
                .into_string()
                .map_err(|_| "Non-UTF8 SDK filename")?;
            if prefix.is_empty()
                && (name.ends_with(".dll")
                    || name.contains("LICENSE")
                    || matches!(name.as_str(), "deps.md" | "AUTHORS"))
                || !prefix.is_empty() && name.starts_with("kernel_") && name.ends_with(".zst")
            {
                files.push((format!("{prefix}{name}"), entry.path()));
            }
        }
    }
    Ok(files)
}

pub fn bundle() -> Result<()> {
    if env::var("TARGET")? != "x86_64-pc-windows-msvc" {
        return Err("The packaged Cycles SDK build currently targets Windows x64 MSVC".into());
    }
    println!("cargo:rerun-if-changed=build");
    println!("cargo:rerun-if-changed=native/cycles");
    let mut files = match variable("UV3D_CYCLES_RUNTIME") {
        Some(dir) => prebuilt(Path::new(&dir))?,
        None => source::build()?,
    };
    files.sort();
    for file in ["uv3d_cycles.dll", "LICENSE", "AUTHORS"] {
        if !files.iter().any(|(name, _)| name == file) {
            return Err(format!("Missing {file} in the Cycles runtime").into());
        }
    }
    if files.windows(2).any(|p| p[0].0 == p[1].0) {
        return Err("Duplicate Cycles runtime filename".into());
    }
    // The fingerprint is just a directory name. The loader compares actual
    // file contents against this immutable manifest before loading any code.
    let mut hash = DefaultHasher::new();
    let path = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("cycles_bundle.rs");
    let mut out = io::BufWriter::new(fs::File::create(path)?);
    writeln!(out, "{{ let files: &[(&str, &[u8])] = &[")?;
    for (name, file) in files {
        let file = std::path::absolute(file)?;
        let bytes = fs::read(&file).map_err(|e| format!("Missing {} ({e})", file.display()))?;
        if bytes.is_empty() || bytes.starts_with(b"version https://git-lfs.") {
            return Err(format!("Incomplete Cycles dependency {name}").into());
        }
        hash.write(name.as_bytes());
        hash.write(&bytes);
        writeln!(out, "({name:?}, include_bytes!({file:?})),")?;
    }
    writeln!(out, "]; (\"cycles-{:016x}\", files) }}", hash.finish())?;
    out.flush()?;
    Ok(())
}
