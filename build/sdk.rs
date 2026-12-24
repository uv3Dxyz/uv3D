//! Build the pinned standalone Cycles library. All SDK files and build
//! products stay in target. Cycles and its API binding use a C++ compiler.
use super::{Path, PathBuf, Result, env, fs, variable};
use std::{ffi::OsString, io::Write, process::Command};

const CYCLES: &str = "7c48cb71e997a022595910549ab6c5a8bb6c0e8d";
const OPTIX: &str = "fff65c2a7c592f1ea5f1661ad7d2381cf965f9bd";
const CUDA_ARCHS: &str = "sm_75;sm_80;sm_86;sm_89;sm_120;compute_75";
const HIP_ARCHS: &str = "gfx1010;gfx1011;gfx1012;gfx1030;gfx1031;gfx1032;gfx1034;gfx1035;gfx1036;gfx1100;gfx1101;gfx1102;gfx1103;gfx1150;gfx1151;gfx1152;gfx1153;gfx1200;gfx1201";
const DEPS: &str = "aom/**,embree/**,fmt/**,imath/**,jpeg/**,opencolorio/**,openexr/**,OpenImageIO/**,openjph/**,pthreads/**,pugixml/**,tbb/**,zlib/**,zstd/**,dpcpp/lib/sycl9.lib,dpcpp/bin/sycl9.dll,dpcpp/bin/ur_win_proxy_loader.dll,dpcpp/bin/ur_loader.dll";

fn run(cmd: &mut Command) -> Result<()> {
    let status = cmd.status().map_err(|e| format!("{cmd:?}: {e}"))?;
    if !status.success() {
        return Err(format!("Cycles build command failed ({status}): {cmd:?}").into());
    }
    Ok(())
}

fn git(dir: &Path) -> Command {
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(dir);
    cmd
}

fn revision(dir: &Path, rev: &str) -> Result<String> {
    let output = git(dir).args(["rev-parse", rev]).output()?;
    if !output.status.success() {
        return Err(format!("Cannot find {rev} under {}", dir.display()).into());
    }
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

fn checkout(path: &Path, url: &str, rev: &str) -> Result<()> {
    if !path.join(".git").exists() {
        run(Command::new("git").arg("init").arg(path))?;
        run(git(path).args(["remote", "add", "origin", url]))?;
        run(git(path).args(["fetch", "--depth", "1", "origin", rev]))?;
        run(git(path).args(["checkout", "--detach", rev]))?;
    }
    if revision(path, "HEAD")? != rev {
        return Err(format!("Expected {rev} in {}", path.display()).into());
    }
    Ok(())
}

fn dependencies(src: &Path, amd: bool) -> Result<PathBuf> {
    checkout(src, "https://github.com/blender/cycles.git", CYCLES)?;
    let libs = src.join("lib/windows_x64");
    if !libs.join(".git").exists() {
        run(git(src).env("GIT_LFS_SKIP_SMUDGE", "1").args([
            "submodule",
            "update",
            "--init",
            "--checkout",
            "--depth",
            "1",
            "lib/windows_x64",
        ]))?;
    }
    if revision(&libs, "HEAD")? != revision(src, "HEAD:lib/windows_x64")? {
        return Err("Cycles and its Windows dependencies are from different revisions".into());
    }
    let components = if amd {
        format!("{DEPS},hiprt/**")
    } else {
        DEPS.to_owned()
    };
    run(git(&libs).args([
        "lfs",
        "pull",
        &format!("--include={components}"),
        "--exclude=**/*_d.dll,**/*_d.lib,**/*_debug.dll,**/*_debug.lib,**/*.pdb,**/*.exe",
    ]))?;
    let host = src.join("src/app/CMakeLists.txt");
    let line = r#"include("${UV3D_CYCLES_HOST}/uv3d.cmake")"#;
    if !fs::read_to_string(&host)?.contains(line) {
        writeln!(fs::OpenOptions::new().append(true).open(host)?, "\n{line}")?;
    }
    Ok(libs)
}

fn cmake_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn toolchain(dir: &Path, hip: Option<&Path>) -> Result<Command> {
    let local = dir.join("cycles-tools/cmake/data/bin/cmake.exe");
    let mut cmd = Command::new(if local.exists() {
        local
    } else {
        "cmake".into()
    });
    let cl = find_msvc_tools::find("x86_64-pc-windows-msvc", "cl.exe")
        .ok_or("Install Visual Studio 2022 C++ tools")?;
    let mut path = env::var_os("PATH").unwrap_or_default();
    for (name, value) in cl.get_envs() {
        if let Some(value) = value {
            if name.eq_ignore_ascii_case("PATH") {
                path = value.to_owned();
            } else {
                cmd.env(name, value);
            }
        }
    }
    let mut paths = vec![dir.join("cycles-tools/bin")];
    paths.extend(env::split_paths(&path));
    if let Some(hip) = hip {
        let clang = if hip.join("lib/llvm/bin/clang++.exe").is_file() {
            hip.join("lib/llvm/bin")
        } else {
            hip.join("bin")
        };
        cmd.env("HIP_PLATFORM", "amd")
            .env("HIP_PATH", hip)
            .env("HIP_CLANG_PATH", &clang);
        paths.extend([hip.join("bin"), clang]);
    }
    let path: OsString = env::join_paths(paths)?;
    cmd.env("PATH", path);
    Ok(cmd)
}

fn root(var: &str) -> Result<Option<PathBuf>> {
    variable(var)
        .map(std::path::absolute)
        .transpose()
        .map_err(Into::into)
}

fn architectures(var: &str, default: &str, prefixes: &[&str]) -> Result<Vec<String>> {
    let list = variable(var).unwrap_or_else(|| default.into());
    let mut archs = vec![];
    for arch in list.split(';') {
        if !prefixes.iter().any(|p| {
            arch.strip_prefix(p)
                .is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_hexdigit()))
        }) {
            return Err(format!("Invalid GPU architecture in {var}: {arch}").into());
        }
        archs.push(arch.to_owned());
    }
    Ok(archs)
}

pub(super) fn build() -> Result<Vec<(String, PathBuf)>> {
    let project = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let target = project.join("target");
    let src = target.join("cycles-src");
    let build = target.join("cycles-native");
    let cuda = root("UV3D_CUDA_ROOT")?;
    let hip = root("UV3D_HIP_ROOT")?;
    let mut optix = root("UV3D_OPTIX_ROOT")?;
    if cuda.is_none() && optix.is_some() {
        return Err("UV3D_OPTIX_ROOT requires UV3D_CUDA_ROOT".into());
    }
    let mut configure = toolchain(&target, hip.as_deref())?;
    let mut compile = toolchain(&target, hip.as_deref())?;
    let mut targets = vec!["uv3d_cycles"];
    let mut kernels = vec![];
    let binaries = build.join("src/kernel/device");
    configure
        .arg("-S")
        .arg(&src)
        .arg("-B")
        .arg(&build)
        .args(["-G", "Ninja", "-DCMAKE_BUILD_TYPE=Release"])
        .arg(format!(
            "-DUV3D_CYCLES_HOST={}",
            cmake_path(&project.join("native/cycles"))
        ))
        .arg("-DWITH_CYCLES_DEVICE_CUDA=ON");
    if !build.join("CMakeCache.txt").exists() {
        configure.args(["-DCMAKE_C_COMPILER=cl.exe", "-DCMAKE_CXX_COMPILER=cl.exe"]);
    }
    for feature in [
        "ALEMBIC",
        "OPENIMAGEDENOISE",
        "OPENSUBDIV",
        "NANOVDB",
        "OPENVDB",
        "OSL",
        "USD",
        "HYDRA_RENDER_DELEGATE",
        "DEVICE_ONEAPI",
    ] {
        configure.arg(format!("-DWITH_CYCLES_{feature}=OFF"));
    }
    if let Some(cuda) = cuda {
        if !cuda.join("bin/nvcc.exe").is_file() {
            return Err("UV3D_CUDA_ROOT must contain bin/nvcc.exe".into());
        }
        let archs = architectures("UV3D_CUDA_ARCHS", CUDA_ARCHS, &["sm_", "compute_"])?;
        configure
            .arg("-DWITH_CYCLES_CUDA_BINARIES=ON")
            .arg(format!("-DCUDA_TOOLKIT_ROOT_DIR={}", cmake_path(&cuda)))
            .arg(format!("-DCYCLES_CUDA_BINARIES_ARCH={}", archs.join(";")));
        targets.push("cycles_kernel_cuda");
        for arch in archs {
            let suffix = if arch.starts_with("sm_") {
                "cubin"
            } else {
                "ptx"
            };
            kernels.push(binaries.join(format!("cuda/kernel_{arch}.{suffix}.zst")));
        }
        if optix.is_none() && variable("UV3D_OPTIX").as_deref() != Some("0") {
            let headers = target.join("optix-dev");
            checkout(&headers, "https://github.com/NVIDIA/optix-dev.git", OPTIX)?;
            optix = Some(headers);
        }
    } else {
        configure.arg("-DWITH_CYCLES_CUDA_BINARIES=OFF");
    }
    if let Some(headers) = &optix {
        if !headers.join("include/optix.h").is_file() {
            return Err("UV3D_OPTIX_ROOT must contain include/optix.h".into());
        }
        configure
            .arg("-DWITH_CYCLES_DEVICE_OPTIX=ON")
            .arg(format!("-DOPTIX_ROOT_DIR:PATH={}", cmake_path(headers)))
            .arg(format!(
                "-DOPTIX_INCLUDE_DIR:PATH={}/include",
                cmake_path(headers)
            ));
        targets.push("cycles_kernel_optix");
        for k in [
            "kernel_optix",
            "kernel_optix_mnee",
            "kernel_optix_shader_raytrace",
        ] {
            kernels.push(binaries.join(format!("optix/{k}.ptx.zst")));
        }
    } else {
        configure.arg("-DWITH_CYCLES_DEVICE_OPTIX=OFF");
    }
    let libs = dependencies(&src, hip.is_some())?;
    let hiprt = libs.join("hiprt");
    if let Some(hip) = &hip {
        if !hip.join("bin/hipcc.exe").is_file() || !hip.join("include/hip/hip_version.h").is_file()
        {
            return Err("UV3D_HIP_ROOT must contain bin/hipcc.exe and include/hip".into());
        }
        let archs = architectures("UV3D_HIP_ARCHS", HIP_ARCHS, &["gfx"])?;
        configure
            .args([
                "-DWITH_CYCLES_DEVICE_HIP=ON",
                "-DWITH_CYCLES_DEVICE_HIPRT=ON",
                "-DWITH_CYCLES_HIP_BINARIES=ON",
            ])
            .arg(format!("-DCYCLES_HIP_BINARIES_ARCH={}", archs.join(";")))
            .arg(format!("-DHIP_ROOT_DIR={}", cmake_path(hip)))
            .arg(format!(
                "-DHIP_HIPCC_EXECUTABLE:FILEPATH={}/bin/hipcc.exe",
                cmake_path(hip)
            ))
            .arg(format!(
                "-DHIPRT_INCLUDE_DIR:PATH={}/include",
                cmake_path(&hiprt)
            ))
            .arg(format!(
                "-DHIPRT_LIBRARY:FILEPATH={}/bin/hiprt0200564.lib",
                cmake_path(&hiprt)
            ));
        targets.extend(["cycles_kernel_hip", "cycles_kernel_hiprt"]);
        for arch in archs {
            kernels.push(binaries.join(format!("hip/kernel_{arch}.fatbin.zst")));
            if !arch.starts_with("gfx101") {
                kernels.push(binaries.join(format!("hiprt/kernel_rt_{arch}.hipfb.zst")));
            }
        }
    } else {
        configure.args([
            "-DWITH_CYCLES_DEVICE_HIP=OFF",
            "-DWITH_CYCLES_DEVICE_HIPRT=OFF",
            "-DWITH_CYCLES_HIP_BINARIES=OFF",
            "-UHIPRT_INCLUDE_DIR",
            "-UHIPRT_LIBRARY",
        ]);
    }
    run(&mut configure)?;
    let jobs = env::var("NUM_JOBS")?.parse::<usize>()?.clamp(1, 14);
    run(compile
        .arg("--build")
        .arg(&build)
        .arg("-j")
        .arg(jobs.to_string())
        .arg("--target")
        .args(targets))?;

    let mut files = vec![
        (
            "uv3d_cycles.dll".to_owned(),
            build.join("bin/uv3d_cycles.dll"),
        ),
        ("LICENSE".into(), src.join("LICENSE")),
        ("AUTHORS".into(), src.join("AUTHORS")),
        ("deps.md".into(), libs.join("deps.md")),
        (
            "Embree-LICENSE.txt".into(),
            libs.join("embree/share/doc/embree4/LICENSE.txt"),
        ),
    ];
    for name in ["sycl9.dll", "ur_win_proxy_loader.dll", "ur_loader.dll"] {
        files.push((name.into(), libs.join("dpcpp/bin").join(name)));
    }
    for component in [
        "aom",
        "embree",
        "imath",
        "opencolorio",
        "openexr",
        "OpenImageIO",
        "openjph",
        "tbb",
    ] {
        for entry in fs::read_dir(libs.join(component).join("bin"))? {
            let path = entry?.path();
            let name = path.file_name().unwrap().to_string_lossy();
            if name.ends_with(".dll")
                && !name.contains("_d.")
                && !name.contains("_d_")
                && !name.contains("_debug.")
                && !name
                    .strip_suffix("d.dll")
                    .is_some_and(|s| s.ends_with(|c: char| c.is_ascii_digit()))
                && path.metadata()?.len() > 1024
            {
                files.push((name.into_owned(), path));
            }
        }
    }
    if hip.is_some() {
        files.push((
            "hiprt0200564.dll".into(),
            hiprt.join("bin/hiprt0200564.dll"),
        ));
        let license = build.join("HIPRT-LICENSE.txt");
        let text = fs::read_to_string(hiprt.join("include/hiprt/hiprt.h"))?;
        fs::write(
            &license,
            text.lines().take(24).collect::<Vec<_>>().join("\n"),
        )?;
        files.push(("HIPRT-LICENSE.txt".into(), license));
    }
    if let Some(root) = optix {
        let license = root.join("LICENSE.txt");
        if license.is_file() {
            files.push(("OptiX-LICENSE.txt".into(), license));
        }
    }
    for path in kernels {
        files.push((
            format!("lib/{}", path.file_name().unwrap().to_string_lossy()),
            path,
        ));
    }
    Ok(files)
}
