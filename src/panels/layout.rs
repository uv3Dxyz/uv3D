use crate::{Viewport, Workspace, ui::Icon};
use eframe::egui::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

pub(super) const GAP: f32 = 3.;
// Leave space for the project JSON enclosing the recursive split tree.
const MAX_DEPTH: usize = 24;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub(crate) enum Editor {
    Viewport,
    Nodes,
    Properties,
    Timeline,
    #[serde(rename = "GraphEditor")]
    Curves,
    #[serde(rename = "DriverEditor")]
    Drivers,
    Profiler,
    RenderViewer,
}

impl Editor {
    pub(super) const ALL: [Self; 8] = [
        Self::Viewport,
        Self::Nodes,
        Self::Properties,
        Self::Timeline,
        Self::Curves,
        Self::Drivers,
        Self::Profiler,
        Self::RenderViewer,
    ];

    pub(super) fn title(self) -> &'static str {
        match self {
            Self::Viewport => "3D Viewport",
            Self::Nodes => "Node Editor",
            Self::Properties => "Node Properties",
            Self::Timeline => "Timeline",
            Self::Curves => "Graph Editor",
            Self::Drivers => "Driver Editor",
            Self::Profiler => "Performance Profiler",
            Self::RenderViewer => "Render Viewer",
        }
    }

    pub(super) fn icon(self) -> Icon {
        match self {
            Self::Viewport => Icon::Cube,
            Self::Nodes => Icon::Graph,
            Self::Properties => Icon::Sliders,
            Self::Timeline => Icon::Timeline,
            Self::Curves => Icon::Curves,
            Self::Drivers => Icon::Math,
            Self::Profiler => Icon::Curves,
            Self::RenderViewer => Icon::Camera,
        }
    }

    pub(super) fn minimum(self) -> Vec2 {
        match self {
            Self::Viewport | Self::RenderViewer => vec2(360., 250.),
            Self::Nodes | Self::Properties => vec2(310., 180.),
            Self::Timeline => vec2(310., 126.),
            Self::Curves => vec2(380., 205.),
            Self::Drivers => vec2(390., 214.),
            Self::Profiler => vec2(360., 210.),
        }
    }
}

// Slot zero is the original editor shared by the workspace tabs. Copies
// have their own navigation and keep their identities when docked or swapped.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub(crate) struct Pane {
    pub editor: Editor,
    pub slot: u32,
}

impl Pane {
    pub(super) fn primary(editor: Editor) -> Self {
        Self { editor, slot: 0 }
    }
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub(super) enum Axis {
    X,
    Y,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub(super) enum Tile {
    Leaf(Pane),
    Split {
        axis: Axis,
        // None preserves the responsive sidebar and the sizes in older projects.
        fraction: Option<f32>,
        children: Box<[Tile; 2]>,
    },
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Layouts {
    pub(super) roots: [Tile; 3],
    pub(crate) cameras: BTreeMap<u32, Viewport>,
}

impl Default for Layouts {
    fn default() -> Self {
        let view = Tile::Leaf(Pane::primary(Editor::Viewport));
        let nodes = Tile::Leaf(Pane::primary(Editor::Nodes));
        let props = Tile::Leaf(Pane::primary(Editor::Properties));
        let split = |axis, a, b| Tile::Split {
            axis,
            fraction: None,
            children: Box::new([a, b]),
        };
        let sidebar = split(Axis::Y, nodes.clone(), props.clone());
        Self {
            roots: [
                split(Axis::X, view.clone(), sidebar),
                view,
                split(Axis::X, nodes, props),
            ],
            cameras: BTreeMap::new(),
        }
    }
}

impl Layouts {
    pub(super) fn root(&self, workspace: Workspace) -> &Tile {
        &self.roots[workspace as usize]
    }

    pub(super) fn free_slot(&self, editor: Editor) -> u32 {
        (1..)
            .find(|&slot| {
                !self
                    .roots
                    .iter()
                    .any(|root| root.any(|p| p == Pane { editor, slot }))
            })
            .unwrap()
    }

    pub(crate) fn validate(
        &self,
        editors: &BTreeMap<u32, crate::NodeEditor>,
    ) -> Result<(), &'static str> {
        let mut copies = HashSet::new();
        for root in &self.roots {
            let mut local = HashSet::new();
            if !root.valid(0) || root.any(|p| !local.insert(p) || p.slot != 0 && !copies.insert(p))
            {
                return Err("Invalid panel tree.");
            }
            if local
                .iter()
                .any(|p| !local.contains(&Pane::primary(p.editor)))
            {
                return Err("Missing primary editor.");
            }
        }
        for (&slot, camera) in &self.cameras {
            camera.validate()?;
            if !copies.remove(&Pane {
                editor: Editor::Viewport,
                slot,
            }) {
                return Err("Unexpected panel camera.");
            }
        }
        for (&slot, editor) in editors {
            editor.validate()?;
            if !copies.remove(&Pane {
                editor: Editor::Nodes,
                slot,
            }) {
                return Err("Unexpected node editor.");
            }
        }
        if copies.iter().any(|p| {
            !matches!(
                p.editor,
                Editor::Properties
                    | Editor::Timeline
                    | Editor::Curves
                    | Editor::Drivers
                    | Editor::Profiler
                    | Editor::RenderViewer
            )
        }) {
            return Err("Missing panel view.");
        }
        Ok(())
    }
}

pub(super) type LegacySize = (Option<f32>, Option<f32>);

pub(super) struct Divider {
    pub path: u32,
    pub axis: Axis,
    pub rect: Rect,
    pub parent: Rect,
    pub limits: [f32; 2],
}

#[derive(Default)]
pub(super) struct Geometry {
    pub panes: Vec<(Pane, Rect)>,
    pub dividers: Vec<Divider>,
}

impl Tile {
    pub(super) fn first(&self, mut test: impl FnMut(Pane) -> bool) -> Option<Pane> {
        fn visit(tile: &Tile, test: &mut impl FnMut(Pane) -> bool) -> Option<Pane> {
            match tile {
                Tile::Leaf(pane) => test(*pane).then_some(*pane),
                Tile::Split { children, .. } => {
                    children.iter().find_map(|child| visit(child, test))
                }
            }
        }
        visit(self, &mut test)
    }

    pub(super) fn any(&self, test: impl FnMut(Pane) -> bool) -> bool {
        self.first(test).is_some()
    }

    pub(super) fn has(&self, editor: Editor) -> bool {
        self.any(|p| p.editor == editor)
    }

    pub(super) fn valid(&self, depth: usize) -> bool {
        depth <= MAX_DEPTH
            && match self {
                Self::Leaf(_) => true,
                Self::Split {
                    fraction, children, ..
                } => {
                    fraction.is_none_or(|f| f > 0. && f < 1.)
                        && children.iter().all(|c| c.valid(depth + 1))
                }
            }
    }

    pub(super) fn find(&mut self, pane: Pane) -> Option<&mut Self> {
        match self {
            Self::Leaf(p) if *p == pane => Some(self),
            Self::Leaf(_) => None,
            Self::Split { children, .. } => children.iter_mut().find_map(|c| c.find(pane)),
        }
    }

    pub(super) fn remove(&mut self, pane: Pane) -> bool {
        let Self::Split { children, .. } = self else {
            return false;
        };
        if let Some(i) = children.iter().position(|c| *c == Self::Leaf(pane)) {
            *self = std::mem::replace(&mut children[1 - i], Self::Leaf(pane));
            true
        } else {
            children.iter_mut().any(|c| c.remove(pane))
        }
    }

    pub(super) fn insert(
        &mut self,
        target: Pane,
        pane: Pane,
        axis: Axis,
        before: bool,
        fraction: f32,
    ) {
        let mut children = [Self::Leaf(target), Self::Leaf(pane)];
        if before {
            children.swap(0, 1);
        }
        *self.find(target).unwrap() = Self::Split {
            axis,
            fraction: Some(fraction),
            children: Box::new(children),
        };
    }

    pub(super) fn swap(&mut self, a: Pane, b: Pane) {
        match self {
            Self::Leaf(p) if *p == a => *p = b,
            Self::Leaf(p) if *p == b => *p = a,
            Self::Leaf(_) => (),
            Self::Split { children, .. } => children.iter_mut().for_each(|c| c.swap(a, b)),
        }
    }

    pub(super) fn minimum(&self) -> Vec2 {
        match self {
            Self::Leaf(p) => p.editor.minimum(),
            Self::Split { axis, children, .. } => {
                let i = *axis as usize;
                let [a, b] = children.each_ref().map(Self::minimum);
                let mut size = a.max(b);
                size[i] = a[i] + GAP + b[i];
                size
            }
        }
    }

    pub(super) fn resize(&mut self, path: u32, value: f32) {
        let mut tile = self;
        // The leading bit marks the root. Each following bit selects a child.
        for bit in (0..path.ilog2()).rev() {
            let Self::Split { children, .. } = tile else {
                return;
            };
            tile = &mut children[((path >> bit) & 1) as usize];
        }
        if let Self::Split { fraction, .. } = tile {
            *fraction = Some(value);
        }
    }

    pub(super) fn geometry(&self, area: Rect, legacy: LegacySize) -> Geometry {
        let mut result = Geometry::default();
        self.arrange(area, legacy, 1, &mut result);
        result
    }

    fn arrange(&self, rect: Rect, legacy: LegacySize, path: u32, out: &mut Geometry) {
        match self {
            Self::Leaf(p) => out.panes.push((*p, rect)),
            Self::Split {
                axis,
                fraction,
                children,
            } => {
                let i = *axis as usize;
                let total = rect.size()[i];
                let gap = GAP.min(total * 0.1);
                let available = total - gap;
                let [a, b] = children.each_ref().map(|c| c.minimum()[i]);
                // A saved layout may reopen on a smaller monitor. Compress both
                // subtrees proportionally without changing the saved ratio.
                let limits = if available >= a + b {
                    [a, available - b]
                } else {
                    [available * a / (a + b); 2]
                };
                let requested = match (fraction, axis) {
                    (Some(f), _) => available * f,
                    (None, Axis::X) => {
                        available - legacy.0.unwrap_or((total * 0.35).clamp(360., 540.))
                    }
                    (None, Axis::Y) => total * legacy.1.unwrap_or(0.5),
                };
                let size = requested.clamp(limits[0], limits[1]);
                let mut first = rect;
                let mut second = rect;
                first.max[i] = rect.min[i] + size;
                second.min[i] = first.max[i] + gap;
                let mut bar = rect;
                bar.min[i] = first.max[i] - 2.;
                bar.max[i] = second.min[i] + 2.;
                out.dividers.push(Divider {
                    path,
                    axis: *axis,
                    rect: bar,
                    parent: rect,
                    limits,
                });
                children[0].arrange(first, legacy, path * 2, out);
                children[1].arrange(second, legacy, path * 2 + 1, out);
            }
        }
    }
}
