//! Solid viewport settings. All display colors stay separate from the graph.
use super::{Mat4, MatCap, NodeId, Vec3};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Engine {
    #[default]
    Workbench,
    Eevee,
    Cycles,
}

// Only 0..=4 cross the SDK boundary. Auto is a Rust selection policy.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u32)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CyclesDevice {
    Cpu = 0,
    Cuda = 1,
    Hip = 2,
    HipRt = 3,
    #[serde(rename = "OPTIX")]
    Optix = 4,
    #[default]
    Auto = 5,
}

impl CyclesDevice {
    pub const ALL: [Self; 6] = [
        Self::Auto,
        Self::Cpu,
        Self::Cuda,
        Self::Optix,
        Self::Hip,
        Self::HipRt,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Cpu => "CPU",
            Self::Cuda => "CUDA",
            Self::Optix => "OptiX",
            Self::Hip => "HIP",
            Self::HipRt => "HIP RT",
        }
    }

    // Older projects stored one bool named cycles_cuda per viewport.
    fn read<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Saved {
            Device(CyclesDevice),
            Legacy(bool),
        }
        Ok(match Saved::deserialize(d)? {
            Saved::Device(device) => device,
            Saved::Legacy(true) => Self::Cuda,
            Saved::Legacy(false) => Self::Cpu,
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Lighting {
    #[default]
    Studio,
    MatCap,
    Flat,
    Wireframe,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Studio {
    #[default]
    Soft,
    Contrast,
    Rim,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Colors {
    #[default]
    Material,
    Single,
    Random,
    Vertex,
    Texture,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Workbench {
    pub engine: Engine,
    pub cycles_samples: u32,
    pub cycles_bounces: u32,
    #[serde(alias = "cycles_cuda", deserialize_with = "CyclesDevice::read")]
    pub cycles_device: CyclesDevice,
    pub cycles_scale: u32,
    pub nodes: bool,
    pub exposure: f32,
    pub sunlight: f32,
    pub environment: f32,
    pub occlusion: f32,
    pub eevee_shadows: bool,
    pub lighting: Lighting,
    pub studio: Studio,
    pub world: bool,
    pub rotation: f32,
    pub highlights: bool,
    pub matcap: MatCap,
    pub flip: bool,
    pub colors: Colors,
    pub single: [u8; 3],
    pub custom_background: bool,
    pub background: [u8; 3],
    pub cull: bool,
    pub xray_opacity: f32,
    pub shadows: bool,
    pub shadow_strength: f32,
    pub azimuth: f32,
    pub elevation: f32,
    pub cavity: bool,
    pub ridge: f32,
    pub valley: f32,
    pub outline: bool,
    pub outline_color: [u8; 3],
}

impl Default for Workbench {
    fn default() -> Self {
        Self {
            engine: Engine::Workbench,
            cycles_samples: 16,
            cycles_bounces: 6,
            cycles_device: CyclesDevice::Auto,
            cycles_scale: 75,
            nodes: true,
            exposure: 0.,
            sunlight: 3.2,
            environment: 0.8,
            occlusion: 0.7,
            eevee_shadows: true,
            lighting: Lighting::Studio,
            studio: Studio::Soft,
            world: false,
            rotation: 0.,
            highlights: true,
            matcap: MatCap::Porcelain,
            flip: false,
            colors: Colors::Material,
            single: [205, 209, 218],
            custom_background: false,
            background: [49, 51, 57],
            cull: false,
            xray_opacity: 0.42,
            shadows: false,
            shadow_strength: 0.42,
            azimuth: -125.,
            elevation: 52.,
            cavity: false,
            ridge: 1.,
            valley: 1.,
            outline: false,
            outline_color: [22, 23, 29],
        }
    }
}

fn rgb(color: [u8; 3]) -> Vec3 {
    Vec3::from_array(color.map(|c| c as f32 / 255.))
}

// A permanent graph ID, independent of render order and material slot.
fn random_color(id: NodeId) -> Vec3 {
    let n = (id as u32 ^ (id >> 32) as u32).wrapping_mul(0x9e3779b9);
    let hue = n as f32 * (6. / 4294967296.);
    Vec3::from_array([0., 4., 2.].map(|offset| {
        let c = ((hue + offset) % 6. - 3.).abs() - 1.;
        0.43 + 0.48 * c.clamp(0., 1.)
    }))
}

impl Workbench {
    pub(crate) fn sun_direction(self) -> [f32; 3] {
        let (s, c) = self.azimuth.to_radians().sin_cos();
        let (z, r) = self.elevation.to_radians().sin_cos();
        [r * c, r * s, z]
    }

    pub fn valid(self) -> bool {
        (1..=4096).contains(&self.cycles_samples)
            && self.cycles_bounces <= 32
            && (25..=100).contains(&self.cycles_scale)
            && (-180.0..=180.).contains(&self.rotation)
            && (-6.0..=6.).contains(&self.exposure)
            && (0.0..=16.).contains(&self.sunlight)
            && (0.0..=4.).contains(&self.environment)
            && (0.0..=1.).contains(&self.occlusion)
            && (-180.0..=180.).contains(&self.azimuth)
            && (1.0..=89.).contains(&self.elevation)
            && (0.0..=1.).contains(&self.shadow_strength)
            && (0.05..=0.95).contains(&self.xray_opacity)
            && (0.0..=2.5).contains(&self.ridge)
            && (0.0..=2.5).contains(&self.valley)
            && self.matcap != MatCap::Material
    }

    pub(super) fn color(self, id: NodeId, mat: crate::graph::Material) -> [f32; 4] {
        let base = match self.colors {
            Colors::Material | Colors::Texture => rgb(mat.color),
            Colors::Single => rgb(self.single),
            Colors::Random => random_color(id),
            Colors::Vertex => Vec3::ONE,
        };
        base.extend(
            if matches!(self.colors, Colors::Material | Colors::Texture) {
                mat.metallic
            } else {
                0.
            },
        )
        .to_array()
    }

    pub(super) fn uniforms(self, vp: Mat4, effects: bool, sculpt: bool) -> Parameters {
        let right = vp.row(0).truncate().normalize();
        let up = vp.row(1).truncate().normalize();
        let back = right.cross(up);
        let (sin, cos) = self.rotation.to_radians().sin_cos();
        // Light coordinates are right, up and toward the viewer. World
        // lighting instead rotates a fixed rig about the scene's Z axis.
        let direction = |x: f32, y: f32, z: f32, strength: f32| {
            let a = x * cos - z * sin;
            let b = x * sin + z * cos;
            let dir = if self.world {
                Vec3::new(a, -b, y)
            } else {
                a * right + y * up + b * back
            };
            dir.normalize().extend(strength).to_array()
        };
        let [key, fill, rim, bounce, ambient] = match self.studio {
            Studio::Soft => [0.62, 0.32, 0.46, 0.15, 0.24],
            Studio::Contrast => [0.88, 0.15, 0.38, 0.08, 0.13],
            Studio::Rim => [0.37, 0.24, 1.05, 0.12, 0.16],
        };
        let [x, y, z] = self.sun_direction();
        let eevee = self.engine == Engine::Eevee && !sculpt;
        let shadows = effects
            && if eevee {
                self.eevee_shadows
            } else {
                self.shadows
            };
        Parameters {
            engine: if eevee {
                [
                    self.exposure.exp2(),
                    self.sunlight,
                    self.environment,
                    if effects { self.occlusion } else { 0. },
                ]
            } else {
                [0.; 4]
            },
            lights: [
                direction(-0.55, 0.68, 0.62, key),
                direction(0.82, 0.22, 0.52, fill),
                direction(0.46, 0.55, -0.75, rim),
                direction(-0.24, -0.93, 0.15, bounce),
            ],
            studio: [
                ambient,
                f32::from(self.highlights),
                f32::from(self.lighting == Lighting::Flat),
                f32::from(
                    sculpt
                        || matches!(
                            self.colors,
                            Colors::Material | Colors::Vertex | Colors::Texture
                        ),
                ),
            ],
            background: rgb(self.background)
                .extend(f32::from(self.custom_background))
                .to_array(),
            outline: rgb(self.outline_color)
                .extend(f32::from(effects && self.outline))
                .to_array(),
            detail: [
                if effects && self.cavity {
                    self.ridge
                } else {
                    0.
                },
                if effects && self.cavity {
                    self.valley
                } else {
                    0.
                },
                f32::from(effects && self.cull),
                f32::from(matches!(self.colors, Colors::Material | Colors::Texture)),
            ],
            sun: [x, y, z, if shadows { self.shadow_strength } else { 0. }],
            light_matrix: Mat4::IDENTITY.to_cols_array_2d(),
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct Parameters {
    pub engine: [f32; 4],
    pub lights: [[f32; 4]; 4],
    pub studio: [f32; 4],
    pub background: [f32; 4],
    pub outline: [f32; 4],
    pub detail: [f32; 4],
    pub sun: [f32; 4],
    pub light_matrix: [[f32; 4]; 4],
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cycles_devices_roundtrip_and_load_old_cuda_switch() {
        for device in CyclesDevice::ALL {
            let wb = Workbench {
                cycles_device: device,
                ..Default::default()
            };
            let json = serde_json::to_string(&wb).unwrap();
            assert!(!json.contains("cycles_cuda"));
            assert_eq!(serde_json::from_str::<Workbench>(&json).unwrap(), wb);
        }
        for (json, device) in [
            ("{}", CyclesDevice::Auto),
            (r#"{"cycles_device":"AUTO"}"#, CyclesDevice::Auto),
            (r#"{"cycles_device":"CPU"}"#, CyclesDevice::Cpu),
            (r#"{"cycles_cuda":true}"#, CyclesDevice::Cuda),
            (r#"{"cycles_cuda":false}"#, CyclesDevice::Cpu),
            (r#"{"cycles_device":"HIP_RT"}"#, CyclesDevice::HipRt),
            (r#"{"cycles_device":"OPTIX"}"#, CyclesDevice::Optix),
        ] {
            assert_eq!(
                serde_json::from_str::<Workbench>(json)
                    .unwrap()
                    .cycles_device,
                device
            );
        }
        assert!(serde_json::from_str::<Workbench>(r#"{"cycles_device":"unknown"}"#).is_err());
    }

    #[test]
    fn engine_settings_roundtrip_and_old_projects_default_to_workbench() {
        let prior: Workbench = serde_json::from_str(r#"{"colors":"Material"}"#).unwrap();
        assert_eq!(prior.engine, Engine::Workbench);
        let eevee = Workbench {
            engine: Engine::Eevee,
            exposure: 2.,
            ..prior
        };
        let encoded = serde_json::to_string(&eevee).unwrap();
        assert_eq!(serde_json::from_str::<Workbench>(&encoded).unwrap(), eevee);
        let cycles = Workbench {
            engine: Engine::Cycles,
            cycles_samples: 123,
            cycles_device: CyclesDevice::Cuda,
            cycles_scale: 90,
            cycles_bounces: 9,
            ..prior
        };
        let saved = serde_json::to_string(&cycles).unwrap();
        assert_eq!(serde_json::from_str::<Workbench>(&saved).unwrap(), cycles);
        assert!(cycles.valid());
        assert!(
            !Workbench {
                cycles_samples: 0,
                ..cycles
            }
            .valid()
        );
        assert!(
            !Workbench {
                cycles_scale: 101,
                ..cycles
            }
            .valid()
        );
        assert!(
            !Workbench {
                cycles_bounces: 33,
                ..cycles
            }
            .valid()
        );
        let settings = eevee.uniforms(Mat4::IDENTITY, true, false);
        assert_eq!(settings.engine[0], 4.);
        assert!(settings.engine[3] > 0. && settings.sun[3] > 0.);
        assert_eq!(eevee.uniforms(Mat4::IDENTITY, false, false).engine[3], 0.);
        assert!(
            !Workbench {
                sunlight: f32::NAN,
                ..eevee
            }
            .valid()
        );
    }

    #[test]
    fn studio_follows_camera_unless_world_locked() {
        let camera = Mat4::from_rotation_y(0.7);
        for world in [false, true] {
            let wb = Workbench {
                world,
                ..Default::default()
            };
            let a = wb.uniforms(Mat4::IDENTITY, true, false);
            let b = wb.uniforms(camera, true, false);
            assert_eq!(a.lights == b.lights, world);
            let rotated = Workbench {
                rotation: 90.,
                ..wb
            };
            assert_ne!(rotated.uniforms(camera, true, false).lights, b.lights);
        }
    }

    #[test]
    fn random_colors_follow_owners_across_material_slots() {
        let wb = Workbench {
            colors: Colors::Random,
            ..Default::default()
        };
        let a = crate::graph::Material::default();
        let b = crate::graph::Material {
            color: [10, 20, 30],
            metallic: 1.,
            ..a
        };
        assert_eq!(wb.color(42, a), wb.color(42, b));
        assert_ne!(wb.color(42, a), wb.color(43, a));
    }

    #[test]
    fn xray_and_specialized_previews_skip_surface_effects() {
        let wb = Workbench {
            outline: true,
            cavity: true,
            shadows: true,
            cull: true,
            ..Default::default()
        };
        let data = wb.uniforms(Mat4::IDENTITY, false, false);
        assert_eq!(data.sun[3], 0.);
        assert_eq!(data.outline[3], 0.);
        assert_eq!(data.detail[..3], [0.; 3]);
    }
}
