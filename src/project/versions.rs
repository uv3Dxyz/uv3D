//! An opt-in, self-contained project journal. A revision carries the complete
//! node order and view state but only changed node payloads. Each record ends
//! with a checksum chained to its predecessor. A torn tail is never replayed.
use super::*;
use crate::graph::{Node, NodeId};
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::time::{SystemTime, UNIX_EPOCH};

pub(super) const MAGIC: &[u8] = b"uv3d.history.1\n";

#[derive(Default)]
pub(super) struct History {
    rows: Vec<(u64, usize, usize)>,
    end: u64,
    checksum: u32,
    interrupted: bool,
}

impl History {
    pub(super) fn enabled(&self) -> bool {
        !self.rows.is_empty()
    }

    pub(super) fn interrupted(&self) -> bool {
        self.interrupted
    }
}

#[derive(Serialize, Deserialize)]
struct Change {
    saved: u64,
    workspace: serde_json::Value,
    order: Vec<NodeId>,
    #[serde(serialize_with = "crate::parameter::serialize_nodes")]
    nodes: Vec<Node>,
}

fn checksum(previous: u32, bytes: &[u8]) -> u32 {
    let mut hash = crc32fast::Hasher::new_with_initial(previous);
    hash.update(bytes);
    hash.finalize()
}

pub(super) fn decode(bytes: &[u8], revision: Option<usize>) -> Result<Studio, String> {
    let mut data = bytes
        .strip_prefix(MAGIC)
        .ok_or("Missing project journal header.")?;
    let mut state = History::default();
    let mut nodes = HashMap::<NodeId, Node>::new();
    let mut last = None;
    while !data.is_empty() && revision.is_none_or(|limit| state.rows.len() < limit) {
        let Some(header) = data.get(..8) else { break };
        let len = usize::try_from(u64::from_le_bytes(header.try_into().unwrap()))
            .map_err(|_| "Invalid revision length.")?;
        let Some(record) = len.checked_add(12).and_then(|n| data.get(..n)) else {
            break;
        };
        let payload = &record[8..8 + len];
        let digest = checksum(state.checksum, payload);
        if record[8 + len..] != digest.to_le_bytes() {
            break;
        }
        let mut change: Change =
            serde_json::from_slice(payload).map_err(|e| format!("Invalid revision. {e}"))?;
        state.rows.push((change.saved, change.nodes.len(), len));
        for n in change.nodes.drain(..) {
            nodes.insert(n.id, n);
        }
        state.checksum = digest;
        data = &data[record.len()..];
        last = Some(change);
    }
    if revision.is_some_and(|r| state.rows.len() != r) {
        return Err("Revision is incomplete.".into());
    }
    let change = last.ok_or("No complete project revisions.")?;
    let mut loaded: Studio = serde_json::from_value(change.workspace).map_err(|e| e.to_string())?;
    loaded.graph.nodes = change
        .order
        .into_iter()
        .map(|id| {
            nodes
                .remove(&id)
                .ok_or("Missing or repeated node in revision.")
        })
        .collect::<Result<_, _>>()?;
    loaded.validate_project()?;
    loaded.graph.normalize_after_load();
    loaded.objects.retain(&loaded.graph);
    state.end = (bytes.len() - data.len()) as u64;
    state.interrupted = !data.is_empty() && revision.is_none();
    loaded.project.recovered = state.interrupted;
    loaded.project.versions = state;
    Ok(loaded)
}

impl Studio {
    pub(super) fn save_revision(&mut self, path: &Path, first: bool) -> Result<(), String> {
        self.validate_project()?;
        let all = std::mem::take(&mut self.graph.nodes);
        let workspace = serde_json::to_value(&*self);
        self.graph.nodes = all;
        let change = Change {
            saved: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
            workspace: workspace.map_err(|e| e.to_string())?,
            order: self.graph.nodes.iter().map(|n| n.id).collect(),
            nodes: self
                .graph
                .nodes
                .iter()
                .filter(|n| first || self.project.saved.get(n.id) != Some(*n))
                .cloned()
                .collect(),
        };
        let data = serde_json::to_vec(&change).map_err(|e| e.to_string())?;
        let len = (data.len() as u64).to_le_bytes();
        let state = &mut self.project.versions;
        let digest = checksum(if first { 0 } else { state.checksum }, &data);
        let record = |w: &mut dyn Write| -> std::io::Result<()> {
            w.write_all(&len)?;
            w.write_all(&data)?;
            w.write_all(&digest.to_le_bytes())
        };
        if first {
            files::write_binary(path, |w| {
                w.write_all(MAGIC)?;
                record(w)
            })?;
            *state = History {
                end: MAGIC.len() as u64,
                ..Default::default()
            };
        } else {
            if state.interrupted {
                return Err(
                    "Recovered the last complete revision. Save As to a new file to keep it."
                        .into(),
                );
            }
            let append = || -> std::io::Result<()> {
                let mut file = fs::OpenOptions::new().read(true).append(true).open(path)?;
                file.try_lock()?;
                // Check the tail under the lock so two windows cannot append to different bases.
                let mut tip = [0u8; 4];
                let end = file.seek(SeekFrom::End(-4))? + 4;
                file.read_exact(&mut tip)?;
                if end != state.end || tip != state.checksum.to_le_bytes() {
                    return Err(std::io::Error::other(
                        "Project changed on disk. Save As to keep your edits.",
                    ));
                }
                record(&mut file)?;
                file.sync_all()
            };
            append().map_err(|e| e.to_string())?;
        }
        state
            .rows
            .push((change.saved, change.nodes.len(), data.len()));
        state.end += 12 + data.len() as u64;
        state.checksum = digest;
        Ok(())
    }

    pub(super) fn restore_revision(&mut self, path: &Path, number: usize) -> Result<(), String> {
        let mut copy = decode(&fs::read(path).map_err(|e| e.to_string())?, Some(number))?;
        copy.project.versions = History::default();
        self.replace_project(copy, None);
        self.project.recovered = true;
        Ok(())
    }

    pub(super) fn start_history(&mut self) -> Result<bool, String> {
        let Some(path) = self
            .project
            .dialog("Save incremental project")
            .add_filter("uv3D project", &["uv"])
            .set_file_name("History.uv")
            .save_file()
        else {
            return Ok(false);
        };
        let target = if is_uv(&path) {
            path.clone()
        } else {
            path.with_extension("uv")
        };
        if target.exists() && (path != target || self.project.path.as_ref() == Some(&target)) {
            return Err("Choose a new .uv file to start a separate history.".into());
        }
        self.save_revision(&target, true)?;
        self.saved_at(&target);
        Ok(true)
    }

    pub(crate) fn version_menu(&self, ui: &mut Ui) -> Option<ProjectAction> {
        let mut action = None;
        ui.menu_button("Version History", |ui| {
            ui.set_max_width(385.);
            if ui.button("Save incremental project as…").clicked() {
                action = Some(ProjectAction::Incremental);
            }
            let state = &self.project.versions;
            if state.interrupted {
                ui.colored_label(
                    PINK,
                    "Incomplete last save. Recovered the previous revision. Use Save As.",
                );
            }
            if !state.enabled() {
                ui.weak(
                    "Start a history to save changed nodes on Ctrl+S. \
                         Each revision lives inside the new .uv file.",
                );
                return;
            }
            ui.weak(
                "Open a revision as an unsaved copy. \
                     Save As to another file writes a single portable snapshot.",
            );
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            if let Some(path) = &self.project.path {
                ScrollArea::vertical().max_height(280.).show(ui, |ui| {
                    for (i, &(when, n, len)) in state.rows.iter().enumerate().rev() {
                        let text = format!(
                            "#{}    {} min ago   ·   {} nodes written   ·   {} KiB",
                            i + 1,
                            now.saturating_sub(when) / 60,
                            n,
                            len.div_ceil(1024)
                        );
                        if ui.button(text).clicked() {
                            action = Some(ProjectAction::Revision(path.clone(), i + 1));
                        }
                    }
                });
            }
        });
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn history_recovers_partial_tail_and_rejects_concurrent_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("example.uv");
        let mut a = Studio::default();
        a.save_revision(&path, true).unwrap();
        a.saved_at(&path);
        let mut b = Studio::default();
        b.load_project(&path).unwrap();
        let original = b.graph.clone();
        a.graph.nodes[1].name = "Edited".into();
        a.save_project(&path).unwrap();
        assert_eq!(a.project.versions.rows[1].1, 1);
        assert!(b.save_project(&path).is_err());
        let newer = a.graph.clone();
        a.graph.remove(&[2]);
        a.save_project(&path).unwrap();
        assert_eq!(Studio::read_project(&path).unwrap().graph, a.graph);
        let bytes = fs::read(&path).unwrap();
        let recovered = decode(&bytes[..bytes.len() - 3], None).unwrap();
        assert_eq!(recovered.graph, newer);
        assert!(recovered.dirty());
        b.restore_revision(&path, 1).unwrap();
        assert!(b.dirty() && b.project.path.is_none());
        assert_eq!(b.graph, original);
        let compact = dir.path().join("copy.uv");
        a.save_project(&compact).unwrap();
        assert_eq!(Studio::read_project(&compact).unwrap().graph, a.graph);
        assert!(!a.project.versions.enabled());
    }
}
