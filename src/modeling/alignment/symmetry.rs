//! Linked landmarks are stored as ordinary anchors, in the same order on
//! both meshes. Only the editor needs to know which ones were mirrored.
use super::*;
use soft::Surface;
use std::{ops::Range, sync::Weak};
mod topology;
pub(crate) fn mirror_indices(mesh: &Mesh, axis: usize) -> Vec<u32> {
    let rest: Vec<_> = mesh
        .vertices
        .iter()
        .map(|v| Vec3::from(v.position))
        .collect();
    topology::Mapping::build(mesh, &rest, axis).indices()
}
pub(super) use topology::{Reflection, detect, match_shells};

// Use the same origin and axes as the viewport's object transform. A Join
// has one shared frame, so reflections can reach a different input part.
pub(crate) fn symmetry_frame(scene: &Scene) -> Mat4 {
    let Some(first) = scene.parts.first() else {
        return Mat4::IDENTITY;
    };
    if scene.parts.len() == 1 {
        return first.model;
    }
    let origin = scene
        .parts
        .iter()
        .map(|p| p.model.w_axis.truncate())
        .sum::<Vec3>()
        / scene.parts.len() as f32;
    Mat4::from_rotation_translation(first.orientation, origin)
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct MirrorGroup {
    first: usize,
    // Bit m stores the presence of the reflection with axis mask m
    // (X=1, Y=2, Z=4). Bit 0 is the original. Skip coincident copies.
    members: u8,
    topology: [bool; 2],
}

impl MirrorGroup {
    fn masks(self) -> impl Iterator<Item = u8> {
        (0..8).filter(move |m| self.members & (1 << m) != 0)
    }

    fn range(&self) -> Range<usize> {
        self.first..self.first + self.members.count_ones() as usize
    }
}

impl PointPairs {
    pub(super) fn valid_mirrors(&self) -> bool {
        let [a, b] = self.points.each_ref().map(Vec::len);
        let mut end = 0;
        for g in &self.mirrors {
            if g.first < end || g.first > a.max(b) || g.members & 1 == 0 || g.members == 1 {
                return false;
            }
            end = g.range().end;
            if end > a.max(b) || (g.first < a.min(b) && a.min(b) < end) {
                return false;
            }
        }
        true
    }

    fn group(&self, index: usize) -> Option<usize> {
        let i = self
            .mirrors
            .partition_point(|g| g.first <= index)
            .checked_sub(1)?;
        self.mirrors[i].range().contains(&index).then_some(i)
    }

    pub(super) fn unlink_group(&mut self, index: usize) -> Range<usize> {
        let range = match self.group(index) {
            Some(i) => self.mirrors.remove(i).range(),
            None => index..index + 1,
        };
        for g in &mut self.mirrors {
            if g.first > range.start {
                g.first -= range.len();
            }
        }
        range
    }
}

#[derive(Default)]
pub(crate) struct PairMirrors {
    mesh: Weak<Mesh>,
    transforms: Vec<Mat4>,
    positions: Arc<[Vec3]>,
    tolerance: f32,
    surface: Option<Surface<Arc<[Vec3]>>>,
    maps: [Option<topology::Mapping>; 3],
}

fn local_positions(mesh: &Mesh, transforms: &[Mat4]) -> Vec<Vec3> {
    mesh.vertices
        .iter()
        .map(|v| transforms[v.part as usize].transform_point3(v.position.into()))
        .collect()
}

impl PairMirrors {
    // The projected surface and the connectivity maps can be large. Build
    // each on first use and reuse it across picks and drag frames.
    fn prepare(&mut self, scene: &Scene, mesh: &Arc<Mesh>) -> ResultOf<()> {
        let transforms = if scene.parts.len() == 1 {
            vec![Mat4::IDENTITY]
        } else {
            let inverse = symmetry_frame(scene).inverse();
            scene.parts.iter().map(|p| inverse * p.model).collect()
        };
        if self.mesh.as_ptr() == Arc::as_ptr(mesh) && transforms == self.transforms {
            return Ok(());
        }
        let positions = local_positions(mesh, &transforms);
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = -min;
        for &p in &positions {
            min = min.min(p);
            max = max.max(p);
        }
        let extent = max.distance(min);
        if !extent.is_finite() {
            return Err("Cannot mirror this mesh.");
        }
        *self = Self {
            mesh: Arc::downgrade(mesh),
            transforms,
            positions: positions.into(),
            tolerance: extent * 1e-5,
            ..Default::default()
        };
        Ok(())
    }

    fn reflect(
        &mut self,
        mesh: &Mesh,
        base: &Mesh,
        mut a: Anchor,
        mask: u8,
        topology: bool,
    ) -> ResultOf<Anchor> {
        if mask == 0 {
            return Ok(a);
        }
        if topology {
            for axis in 0..3 {
                if mask & (1 << axis) != 0 {
                    let map = self.maps[axis].get_or_insert_with(|| {
                        let rest = local_positions(base, &self.transforms);
                        topology::Mapping::build(mesh, &rest, axis)
                    });
                    a = map.mirror(mesh, a)?;
                }
            }
            Ok(a)
        } else {
            let signs = [1, 2, 4].map(|bit| if mask & bit == 0 { 1. } else { -1. });
            let p = a.resolve(&self.positions)? * Vec3::from(signs);
            let surface = self
                .surface
                .get_or_insert_with(|| Surface::new((mesh, self.positions.clone())));
            Ok(surface.nearest(p)?.0)
        }
    }

    pub(crate) fn edit(
        &mut self,
        data: &mut PointPairs,
        side: usize,
        moving: Option<usize>,
        anchor: Anchor,
        (scene, mesh, base): (&Scene, &Arc<Mesh>, &Mesh),
    ) -> ResultOf<()> {
        let start = data.points[side].len();
        let index = moving.unwrap_or(start);
        if moving.is_some() && index >= start {
            return Err("Pick a landmark to move.");
        }
        let group = data.group(index);
        let create = moving.is_none() && start >= data.points[1 - side].len();
        let axes = data.symmetry;
        let enabled = axes[0] as u8 | (axes[1] as u8) << 1 | (axes[2] as u8) << 2;
        if group.is_none() && (!create || enabled == 0) {
            if moving.is_some() {
                data.points[side][index] = anchor;
            } else if start < MAX_PAIRS {
                data.points[side].push(anchor);
            } else {
                return Err("Landmark limit reached.");
            }
            return Ok(());
        }
        self.prepare(scene, mesh)?;
        // When filling in the shorter side, honor the first side's numbering
        // even if the user has since changed the axis buttons. The method can
        // differ, e.g. topology on a template and projection on a scan.
        let mut link = match group {
            Some(i) => data.mirrors[i],
            None => MirrorGroup {
                first: start,
                members: (0..8)
                    .filter(|m| m & !enabled == 0)
                    .fold(0, |bits, m| bits | (1 << m)),
                topology: [false; 2],
            },
        };
        if moving.is_none() {
            link.topology[side] = data.topology;
        }
        let from = link.masks().nth(index - link.first).unwrap();
        let mut anchors = [anchor; 8];
        let mut positions = [Vec3::ZERO; 8];
        let mut count = 0;
        for mask in link.masks() {
            let a = self.reflect(mesh, base, anchor, from ^ mask, link.topology[side])?;
            let p = a.resolve(&self.positions)?;
            if moving.is_none()
                && positions[..count]
                    .iter()
                    .any(|q| p.distance(*q) <= self.tolerance)
            {
                if create {
                    link.members &= !(1 << mask);
                    continue;
                }
                return Err("Pick away from the mirror plane or unlink mirrors.");
            }
            positions[count] = p;
            anchors[count] = a;
            count += 1;
        }
        // Commit only after every requested reflection has succeeded.
        if moving.is_some() {
            data.points[side][link.range()].copy_from_slice(&anchors[..count]);
        } else {
            if start + count > MAX_PAIRS {
                return Err("Landmark limit reached.");
            }
            if let Some(i) = group {
                data.mirrors[i] = link;
            } else if count > 1 {
                data.mirrors.push(link);
            }
            data.points[side].extend_from_slice(&anchors[..count]);
        }
        Ok(())
    }
}
