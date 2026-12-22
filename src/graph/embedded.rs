use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct MaterialRange {
    pub start: u32,
    pub material: Material,
}

/// A project-owned mesh is independent of files and the graph that produced it.
/// Each input island occupies a contiguous vertex range. The first run uses
/// the original material field so older projects still open unchanged.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MeshData {
    pub geometry: Arc<crate::obj::ObjMesh>,
    pub material: Material,
    #[serde(default, skip_serializing_if = "is_empty")]
    pub ranges: Arc<[MaterialRange]>,
}

fn is_empty(ranges: &[MaterialRange]) -> bool {
    ranges.is_empty()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EmbeddedAttribute {
    pub id: NodeId,
    pub name: String,
    pub curve_domain: Option<CurveDomain>,
    pub data: Attribute,
}

impl MeshData {
    pub(super) fn valid_materials(&self) -> bool {
        self.material.valid()
            && self.ranges.iter().all(|r| {
                r.start > 0 && r.start < self.geometry.topology.vertices && r.material.valid()
            })
            && self
                .ranges
                .windows(2)
                .all(|pair| pair[0].start < pair[1].start)
    }
}
