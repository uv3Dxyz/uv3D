//! Sculpt callbacks share a CPU preview. Each viewport keeps its own upload
//! revision, including when a split view skips frames or changes render slots.
use super::{Buffer, Mesh, MeshBuffers, Queue, line_segments};
use std::sync::{Arc, RwLock, Weak};

pub(crate) type Live = Arc<RwLock<LiveMesh>>;

pub(crate) struct LiveMesh {
    pub mesh: Mesh,
    revision: u64,
    vertices: Vec<u64>,
    indices: Vec<u64>,
}

const VERTICES: usize = 128;
const INDICES: usize = 1024;

impl LiveMesh {
    pub(crate) fn mark_all_vertices(&mut self) {
        self.revision += 1;
        self.vertices.fill(self.revision);
    }
    pub fn new(source: &Mesh) -> Live {
        Arc::new(RwLock::new(Self {
            mesh: source.clone(),
            revision: 0,
            vertices: vec![0; source.vertices.len().div_ceil(VERTICES)],
            indices: if source.faces.has_ngons {
                vec![0; source.indices.len().div_ceil(INDICES)]
            } else {
                vec![]
            },
        }))
    }

    pub fn mark(&mut self, vertices: &[u32], polygons: &[u32]) {
        self.revision += 1;
        for &v in vertices {
            self.vertices[v as usize / VERTICES] = self.revision;
        }
        for &i in polygons {
            let span = self.mesh.faces.indices(i as usize);
            self.indices[span.start / INDICES..=(span.end - 1) / INDICES].fill(self.revision);
        }
    }
}

#[derive(Default)]
pub(super) struct Upload {
    source: Weak<RwLock<LiveMesh>>,
    revision: u64,
}

impl Upload {
    pub(super) fn replaced(&self, live: Option<&Live>) -> bool {
        self.revision != 0 && live.is_none_or(|l| self.source.as_ptr() != Arc::as_ptr(l))
    }
}

fn spans(stamps: &[u64], since: u64, mut send: impl FnMut(usize, usize)) {
    let mut i = 0;
    while i < stamps.len() {
        if stamps[i] <= since {
            i += 1;
            continue;
        }
        let start = i;
        i += 1;
        while i < stamps.len() && stamps[i] > since {
            i += 1;
        }
        send(start, i);
    }
}

impl MeshBuffers {
    pub(super) fn refresh(&mut self, queue: &Queue, live: &Live) {
        let state = live.read().unwrap();
        let since = self.upload.revision;
        if state.revision == since {
            return;
        }
        // Grow the shadow volume only over changed sculpt pages.
        if let Some(bounds) = &mut self.bounds {
            bounds.invalidate();
            spans(&state.vertices, since, |first, end| {
                bounds.include(
                    &state.mesh.vertices
                        [first * VERTICES..(end * VERTICES).min(state.mesh.vertices.len())],
                );
            });
        }
        let write = |stamps: &[u64], bytes: &[u8], block: usize, buffer: &Buffer| {
            spans(stamps, since, |first, end| {
                let start = first * block;
                queue.write_buffer(
                    buffer,
                    start as u64,
                    &bytes[start..(end * block).min(bytes.len())],
                );
            });
        };
        write(
            &state.vertices,
            bytemuck::cast_slice(&state.mesh.vertices),
            VERTICES * size_of::<super::Vertex>(),
            &self.vertices,
        );
        write(
            &state.indices,
            bytemuck::cast_slice(&state.mesh.indices),
            INDICES * size_of::<u32>(),
            &self.triangles,
        );
        if let Some((lines, _)) = &self.curves {
            let segments = line_segments(&state.mesh, &self.splines);
            if !segments.is_empty() {
                queue.write_buffer(lines, 0, bytemuck::cast_slice(&segments));
            }
        }
        self.upload = Upload {
            source: Arc::downgrade(live),
            revision: state.revision,
        };
    }
}

#[test]
fn separate_views_receive_all_changed_pages_since_their_last_frame() {
    let revisions = [1, 3, 2, 0, 4, 0, 0, 2];
    let changed = |since| {
        let mut blocks = Vec::new();
        spans(&revisions, since, |i, j| blocks.push(i..j));
        blocks
    };
    assert_eq!(changed(0), [0..3, 4..5, 7..8]);
    assert_eq!(changed(2), [1..2, 4..5]);
    assert!(changed(4).is_empty());
}
