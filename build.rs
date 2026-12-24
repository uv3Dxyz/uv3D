use image::{
    ExtendedColorType,
    codecs::ico::{IcoEncoder, IcoFrame},
};
use std::{env, fs, path::PathBuf, process::Command};

#[path = "src/ui/brand.rs"]
mod brand;
#[cfg(feature = "cycles")]
#[path = "build/cycles.rs"]
mod cycles;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/ui/brand.rs");
    #[cfg(feature = "cycles")]
    cycles::bundle()?;
    if env::var("CARGO_CFG_TARGET_OS")? != "windows" {
        return Ok(());
    }

    // Render each size directly so the shell gets crisp edges at every DPI.
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let mut frames = Vec::new();
    for size in [16, 20, 24, 32, 40, 48, 64, 96, 128, 256] {
        let rgba = brand::cube_rgba(size as usize);
        frames.push(IcoFrame::as_png(
            &rgba,
            size,
            size,
            ExtendedColorType::Rgba8,
        )?);
    }
    IcoEncoder::new(fs::File::create(out.join("uv3d.ico"))?).encode_images(&frames)?;
    fs::write(out.join("uv3d.rc"), "1 ICON \"uv3d.ico\"\n")?;

    let (mut compiler, resource) = if env::var("CARGO_CFG_TARGET_ENV")? == "msvc" {
        let rc = find_msvc_tools::find_windows_sdk(env::consts::ARCH)
            .and_then(|sdk| sdk.path().map(|p| p.join("rc.exe")).find(|p| p.is_file()))
            .unwrap_or_else(|| PathBuf::from("rc.exe"));
        let mut cmd = Command::new(rc);
        cmd.args(["/nologo", "/fo", "uv3d.res", "uv3d.rc"]);
        (cmd, "uv3d.res")
    } else {
        println!("cargo:rerun-if-env-changed=WINDRES");
        let mut cmd = Command::new(env::var_os("WINDRES").unwrap_or_else(|| "windres".into()));
        cmd.args(["-O", "coff", "uv3d.rc", "uv3d.o"]);
        (cmd, "uv3d.o")
    };
    if !compiler.current_dir(&out).status()?.success() {
        return Err("Failed to compile the uv3D Windows icon".into());
    }
    println!(
        "cargo:rustc-link-arg-bin=uv3d={}",
        out.join(resource).display()
    );
    Ok(())
}
