//! Final renders are explicit jobs. Only settings and wires are project data.
use crate::{
    graph::{Camera, Graph, Kind, Node, NodeId},
    renderer::workbench::{Engine, Workbench},
};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

mod blender;
mod composite;
mod job;
mod passes;
mod settings;
#[cfg(test)]
mod tests;
mod viewer;
pub use composite::{Compositor, Op};
pub(crate) use settings::properties;
pub(crate) use viewer::Session;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Format {
    #[default]
    Png,
    Jpeg,
    Exr,
}

impl Format {
    fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::Exr => "exr",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    active: bool,
    pub camera: Camera,
    pub shading: Workbench,
    pub width: u32,
    pub height: u32,
    percent: u32,
    transparent: bool,
    denoise: bool,
    timeline_range: bool,
    start: i32,
    end: i32,
    step: u32,
    pub(crate) folder: PathBuf,
    prefix: String,
    format: Format,
    resume: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            active: false,
            camera: Camera::default(),
            shading: Workbench {
                engine: Engine::Eevee,
                cycles_samples: 128,
                ..Default::default()
            },
            width: 1920,
            height: 1080,
            percent: 100,
            transparent: false,
            denoise: false,
            timeline_range: true,
            start: 1,
            end: 250,
            step: 1,
            folder: PathBuf::new(),
            prefix: "frame_".into(),
            format: Format::Png,
            resume: true,
        }
    }
}

impl Settings {
    fn size(&self) -> [u32; 2] {
        [self.width, self.height].map(|v| (v.saturating_mul(self.percent) / 100).max(1))
    }
    pub fn valid(&self) -> bool {
        self.shading.valid()
            && self.camera.transform.valid()
            && (1.0..=175.).contains(&self.camera.fov)
            && (0.001..=1e7).contains(&self.camera.height)
            && (1..=8192).contains(&self.width)
            && (1..=8192).contains(&self.height)
            && (1..=100).contains(&self.percent)
            && (1..=10000).contains(&self.step)
            && (-100_000..=1_000_000).contains(&self.start)
            && (-100_000..=1_000_000).contains(&self.end)
    }
}

impl Kind {
    pub fn image_node(&self) -> bool {
        matches!(self, Self::Render(_) | Self::Compositor(_))
    }
    pub fn image_output(&self) -> bool {
        match self {
            Self::Render(_) => true,
            Self::Compositor(c) => !c.op.terminal(),
            _ => false,
        }
    }
    pub fn accepts_render_input(&self, source: &Node, index: usize) -> bool {
        match self {
            Self::Render(_) => match index {
                0 => source.camera(),
                1 => source.kind.timeline_node(),
                _ => source.mesh(),
            },
            Self::Compositor(c) if c.op.is_pass() => matches!(source.kind, Self::Render(_)),
            Self::Compositor(_) => source.kind.image_output(),
            _ => false,
        }
    }
    pub fn render_socket(&self, input: Option<usize>) -> &'static str {
        match (self, input) {
            (Self::Render(_), Some(0)) => "Camera",
            (Self::Render(_), Some(1)) => "Timeline",
            (Self::Render(_), Some(_)) => "Geometry · multiple meshes or all visible",
            (Self::Compositor(c), Some(i)) => c.op.socket(i),
            (Self::Compositor(c), None) => c.output_label(),
            _ => "Image",
        }
    }
}

pub fn inputs(g: &Graph, kind: &Kind, selected: &[NodeId]) -> Vec<Option<NodeId>> {
    let sources = || selected.iter().copied().filter_map(|id| g.get(id));
    if matches!(kind, Kind::Render(_)) {
        let mut inputs = vec![
            sources().find(|n| n.camera()).map(|n| n.id),
            sources().find(|n| n.kind.timeline_node()).map(|n| n.id),
        ];
        inputs.extend(sources().filter(|n| n.mesh()).map(|n| Some(n.id)));
        inputs.push(None);
        inputs
    } else if let Kind::Compositor(c) = kind {
        let mut sources = sources().filter(|n| kind.accepts_render_input(n, 0));
        if let Op::Blender(entry) = c.op {
            return entry.auto_connect(sources);
        }
        (0..c.op.inputs())
            .map(|_| sources.next().map(|n| n.id))
            .collect()
    } else {
        unreachable!()
    }
}

impl Graph {
    pub(crate) fn active_render(&self) -> Option<NodeId> {
        self.nodes
            .iter()
            .filter_map(|n| match &n.kind {
                Kind::Render(s) => Some((n.id, s.active)),
                _ => None,
            })
            .reduce(|first, next| if next.1 { next } else { first })
            .map(|v| v.0)
    }

    fn set_active_render(&mut self, id: NodeId) {
        for node in &mut self.nodes {
            if let Kind::Render(s) = &mut node.kind {
                s.active = node.id == id;
            }
        }
    }
}

pub(crate) fn catalog() -> impl Iterator<Item = Kind> {
    Op::ALL
        .iter()
        .copied()
        .chain(blender::catalog())
        .map(|op| Kind::Compositor(Box::new(Compositor::new(op))))
}

#[derive(Clone, Copy)]
pub(crate) enum Request {
    Still(Option<NodeId>),
    Animation(Option<NodeId>),
    Export(NodeId, Format),
    Toggle,
    Cancel,
}

pub(crate) fn request(ctx: &eframe::egui::Context, command: Request) {
    ctx.data_mut(|d| d.insert_temp(eframe::egui::Id::unique("render command"), Some(command)));
    ctx.request_repaint();
}
