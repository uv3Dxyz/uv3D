//! Device policy belongs to uv3D. The SDK binding reports capabilities and
//! checks the hardware actually activated by the chosen Cycles session.
use super::{Engine, c_char};
use crate::renderer::workbench::CyclesDevice;
use CyclesDevice::*;
use std::sync::atomic::{AtomicBool, Ordering};

const PREFERENCE: [CyclesDevice; 5] = [Optix, HipRt, Cuda, Hip, Cpu];

#[derive(Debug)]
pub(crate) struct Active {
    pub mode: CyclesDevice,
    pub name: String,
    pub(super) ordinal: i32,
    pub fallback: Option<String>,
}

#[repr(C)]
pub(super) struct Device {
    ordinal: i32,
    driver: u32,
    ray_tracing: u32,
    compute: i32,
    name: [u8; 128],
    arch: [u8; 32],
}

pub(super) type Probe = unsafe extern "C" fn(*const c_char, u32, usize, *mut Device) -> i32;

fn string(bytes: &[u8]) -> &str {
    let n = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    std::str::from_utf8(&bytes[..n]).unwrap_or_default()
}

fn candidates(
    mode: CyclesDevice,
    has: impl Fn(&str) -> bool,
    devices: impl Iterator<Item = Device>,
) -> Result<Device, String> {
    if mode == Optix {
        for program in [
            "kernel_optix",
            "kernel_optix_shader_raytrace",
            "kernel_optix_mnee",
        ] {
            if !has(&format!("{program}.ptx.zst")) {
                return Err(
                    "Missing OptiX programs. Use an OptiX build or select CUDA or CPU.".into(),
                );
            }
        }
    }
    let mut reason = format!(
        "{} unavailable. Check your driver or select CPU.",
        mode.label()
    );
    for candidate in devices {
        if candidate.driver == 0 {
            reason = format!(
                "Update the graphics driver for {}.",
                string(&candidate.name)
            );
            continue;
        }
        match mode {
            Auto => unreachable!("Auto must resolve before the SDK call"),
            Cpu => (),
            Optix | Cuda => {
                let cc = candidate.compute;
                if mode == Optix && (cc < 75 || string(&candidate.name).contains("GTX")) {
                    reason = "OptiX requires an RTX GPU. Select CUDA or CPU.".into();
                    continue;
                }
                // Follow Cycles' same-major CUBIN and forward-compatible PTX lookup.
                if cc < 50
                    || (!(cc / 10 * 10..=cc)
                        .rev()
                        .any(|n| has(&format!("kernel_sm_{n}.cubin.zst")))
                        && !(50..=cc)
                            .rev()
                            .any(|n| has(&format!("kernel_compute_{n}.ptx.zst"))))
                {
                    reason = format!(
                        "No matching NVIDIA kernel for {}. Select CPU.",
                        string(&candidate.name)
                    );
                    continue;
                }
            }
            Hip | HipRt => {
                if mode == HipRt && candidate.ray_tracing == 0 {
                    reason = "HIP RT requires a supported RDNA 2 or newer GPU. Select HIP.".into();
                    continue;
                }
                let arch = string(&candidate.arch)
                    .split(':')
                    .next()
                    .unwrap_or_default();
                if !arch.starts_with("gfx")
                    || !arch.bytes().all(|c| c.is_ascii_alphanumeric())
                    || !has(&format!("kernel_{arch}.fatbin.zst"))
                {
                    reason = format!(
                        "Missing HIP kernel for {}. Select CPU.",
                        string(&candidate.name)
                    );
                    continue;
                }
                if mode == HipRt && !has(&format!("kernel_rt_{arch}.hipfb.zst")) {
                    reason = format!("Missing HIP RT kernel for {arch}. Select HIP.");
                    continue;
                }
            }
        }
        return Ok(candidate);
    }
    Err(reason)
}

// Probe lazily, so a working OptiX card never initializes the Radeon
// runtime. A successful probe is only a candidate: creating the device,
// allocating the BVH or loading the driver's ray tracing code can still fail.
fn render_on<I: Iterator<Item = Device>>(
    requested: CyclesDevice,
    cancelled: &AtomicBool,
    has: impl Fn(&str) -> bool,
    devices: impl Fn(CyclesDevice) -> I,
    mut render: impl FnMut(Active) -> Result<(), String>,
) -> Result<(), String> {
    let order = if requested == Auto {
        &PREFERENCE[..]
    } else {
        std::slice::from_ref(&requested)
    };
    let mut failures = vec![];
    for &mode in order {
        if cancelled.load(Ordering::Relaxed) {
            return Ok(());
        }
        let mut available = devices(mode);
        loop {
            let device = match candidates(mode, &has, &mut available) {
                Ok(device) => device,
                Err(reason) if requested != Auto => return Err(reason),
                Err(reason) => {
                    if mode == Cpu && failures.is_empty() {
                        return Err(reason);
                    }
                    break;
                }
            };
            if cancelled.load(Ordering::Relaxed) {
                return Ok(());
            }
            let active = Active {
                mode,
                ordinal: device.ordinal,
                name: string(&device.name).trim().to_owned(),
                fallback: (!failures.is_empty()).then(|| failures.join("\n")),
            };
            match render(active) {
                Ok(()) => return Ok(()),
                Err(_) if cancelled.load(Ordering::Relaxed) => return Ok(()),
                Err(error) if requested != Auto => return Err(error),
                Err(error) => failures.push(format!("{} · {error}", mode.label())),
            }
        }
    }
    Err(format!(
        "No Cycles device could render this scene. {}",
        failures.join(" · ")
    ))
}

impl Engine {
    pub(super) fn render_on(
        &self,
        requested: CyclesDevice,
        cancelled: &AtomicBool,
        render: impl FnMut(Active) -> Result<(), String>,
    ) -> Result<(), String> {
        let lib = self.directory.join("lib");
        render_on(
            requested,
            cancelled,
            |file| lib.join(file).is_file(),
            |mode| {
                (0..).map_while(move |index| {
                    let mut info = std::mem::MaybeUninit::uninit();
                    // SAFETY: v6 populates the entire record on success. Root is a
                    // live NUL-terminated path, held by the same engine as the symbol.
                    unsafe {
                        ((self.probe)(self.root.as_ptr(), mode as u32, index, info.as_mut_ptr())
                            == 1)
                            .then(|| info.assume_init())
                    }
                })
            },
            render,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn gpu(ordinal: i32, compute: i32) -> Device {
        Device {
            ordinal,
            driver: 1,
            ray_tracing: 0,
            compute,
            name: [0; 128],
            arch: [0; 32],
        }
    }

    #[test]
    fn optix_requires_complete_programs_and_usable_device() {
        let missing = |p: &str| !p.contains("shader_raytrace");
        assert!(candidates(Optix, missing, [gpu(0, 89)].into_iter()).is_err());
        let installed = |p: &str| p.starts_with("kernel_optix") || p == "kernel_sm_86.cubin.zst";
        let mut gtx = gpu(1, 75);
        gtx.name[..3].copy_from_slice(b"GTX");
        let devices = [gpu(0, 61), gtx, gpu(2, 120), gpu(3, 89)];
        assert_eq!(
            candidates(Optix, installed, devices.into_iter())
                .unwrap()
                .ordinal,
            3
        );
        assert!(candidates(Optix, |_| true, [gpu(0, 61)].into_iter()).is_err());
        assert_eq!(
            candidates(
                Cuda,
                |p| p == "kernel_compute_86.ptx.zst",
                [gpu(2, 120)].into_iter()
            )
            .unwrap()
            .ordinal,
            2
        );
    }

    #[test]
    fn amd_rt_needs_driver_support_and_both_modules() {
        let amd = |rt| {
            let mut d = gpu(1, 0);
            d.arch[..9].copy_from_slice(b"gfx1036:x");
            d.ray_tracing = rt;
            [d].into_iter()
        };
        let standard = |p: &str| p == "kernel_gfx1036.fatbin.zst";
        assert!(candidates(Hip, standard, amd(0)).is_ok());
        assert!(candidates(HipRt, standard, amd(1)).is_err());
        assert!(candidates(HipRt, |_| true, amd(0)).is_err());
        assert!(
            candidates(
                HipRt,
                |p| standard(p) || p == "kernel_rt_gfx1036.hipfb.zst",
                amd(1)
            )
            .is_ok()
        );
    }

    fn available(mode: CyclesDevice) -> std::option::IntoIter<Device> {
        let mut d = gpu(0, 89);
        if matches!(mode, Hip | HipRt) {
            d.arch[..7].copy_from_slice(b"gfx1036");
            d.ray_tracing = 1;
        }
        assert_ne!(mode, Auto);
        Some(d).into_iter()
    }

    #[test]
    fn auto_probes_lazily_and_skips_missing_programs() {
        for (expected, programs) in [
            (
                Optix,
                &["kernel_optix", "kernel_sm_", "kernel_rt_", "kernel_gfx"][..],
            ),
            (HipRt, &["kernel_sm_", "kernel_rt_", "kernel_gfx"]),
            (Cuda, &["kernel_sm_", "kernel_gfx"]),
            (Hip, &["kernel_gfx"]),
            (Cpu, &[]),
        ] {
            let mut used = vec![];
            render_on(
                Auto,
                &AtomicBool::new(false),
                |name| programs.iter().any(|prefix| name.starts_with(prefix)),
                available,
                |active| {
                    assert!(active.fallback.is_none());
                    used.push(active.mode);
                    Ok(())
                },
            )
            .unwrap();
            assert_eq!(used, [expected]);
        }
        render_on(
            Auto,
            &AtomicBool::new(false),
            |_| true,
            |mode| {
                assert_eq!(mode, Optix);
                available(mode)
            },
            |_| Ok(()),
        )
        .unwrap();
    }

    #[test]
    fn auto_retries_devices_and_preserves_manual_requests() {
        for requested in [Auto, Optix] {
            let mut tried = vec![];
            let result = render_on(
                requested,
                &AtomicBool::new(false),
                |_| true,
                available,
                |active| {
                    assert_eq!(active.fallback.is_some(), !tried.is_empty());
                    tried.push(active.mode);
                    if active.mode == Cpu {
                        Ok(())
                    } else {
                        Err("Driver rejected device".to_owned())
                    }
                },
            );
            if requested == Auto {
                assert_eq!(tried, [Optix, HipRt, Cuda, Hip, Cpu]);
                assert!(result.is_ok());
            } else {
                assert_eq!(tried, [Optix]);
                assert_eq!(result.unwrap_err(), "Driver rejected device");
            }
        }
        let mut ordinals = vec![];
        render_on(
            Auto,
            &AtomicBool::new(false),
            |_| true,
            |mode| {
                assert_eq!(mode, Optix);
                let mut missing_driver = gpu(0, 89);
                missing_driver.driver = 0;
                [missing_driver, gpu(1, 89), gpu(2, 89)].into_iter()
            },
            |active| {
                ordinals.push(active.ordinal);
                if active.ordinal == 1 {
                    Err("No RT cores".into())
                } else {
                    Ok(())
                }
            },
        )
        .unwrap();
        assert_eq!(ordinals, [1, 2]);
    }

    #[test]
    fn auto_stops_on_cancel_and_reports_exhaustion() {
        let cancel = AtomicBool::new(false);
        let mut attempts = 0;
        render_on(
            Auto,
            &cancel,
            |_| true,
            available,
            |_| {
                attempts += 1;
                cancel.store(true, Ordering::Relaxed);
                Err("Cancelled".into())
            },
        )
        .unwrap();
        assert_eq!(attempts, 1);
        let err = render_on(
            Auto,
            &AtomicBool::new(false),
            |_| true,
            available,
            |_| Err("Failed".into()),
        )
        .unwrap_err();
        assert!(err.contains("OptiX") && err.contains("CPU"));
    }
}
