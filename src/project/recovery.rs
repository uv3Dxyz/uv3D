use super::*;
use std::hash::{Hash, Hasher};
use std::thread::JoinHandle;

#[derive(Default)]
pub(super) struct Recovery {
    next: f64,
    job: Option<JoinHandle<Result<(), String>>>,
    slot: u8,
}

#[derive(Serialize)]
struct Snapshot {
    graph: Graph,
    #[serde(flatten)]
    tools: serde_json::Value,
}

impl Studio {
    fn recovery_dir(&self) -> Option<PathBuf> {
        self.project
            .recent
            .path
            .as_ref()?
            .parent()
            .map(|p| p.join("Recovery"))
    }
    pub(crate) fn recovery_menu(&self, ui: &mut Ui) -> Option<ProjectAction> {
        let mut action = None;
        ui.menu_button("Recover Autosave", |ui| {
            ui.set_max_width(380.);
            ui.weak("Two rotating copies per project, saved every two minutes while editing.");
            let mut copies: Vec<_> = self
                .recovery_dir()
                .and_then(|d| fs::read_dir(d).ok())
                .into_iter()
                .flatten()
                .flatten()
                .filter(|f| is_uv(&f.path()))
                .map(|f| (f.metadata().and_then(|m| m.modified()).ok(), f.path()))
                .collect();
            copies.sort_by_key(|(time, _)| std::cmp::Reverse(*time));
            if copies.is_empty() {
                ui.label("No recovery files yet.");
            }
            ScrollArea::vertical().max_height(280.).show(ui, |ui| {
                for (time, path) in copies {
                    let age = time
                        .and_then(|t| t.elapsed().ok())
                        .map_or(String::new(), |d| {
                            format!("  ·  {} min ago", d.as_secs() / 60)
                        });
                    let name = path.file_stem().unwrap_or_default().to_string_lossy();
                    if ui
                        .button(format!("{name}{age}"))
                        .on_hover_text("Open as an unsaved copy")
                        .clicked()
                    {
                        action = Some(ProjectAction::Recover(path));
                        ui.close();
                    }
                }
            });
        });
        action
    }

    pub(super) fn recover_copy(&mut self, path: &Path) -> Result<(), String> {
        let file: Project<Studio> =
            serde_json::from_slice(&fs::read(path).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
        if file.format != FORMAT || file.version != VERSION {
            return Err("Unsupported recovery file.".into());
        }
        let mut copy = file.studio;
        copy.validate_project()?;
        copy.graph.normalize_after_load();
        copy.objects.retain(&copy.graph);
        self.replace_project(copy, None);
        self.project.recovered = true;
        Ok(())
    }

    fn snapshot(&mut self) -> Result<Snapshot, String> {
        // Serialize view/tool state without the large geometry payload. The
        // worker streams a graph snapshot sharing immutable meshes and pages.
        let graph = std::mem::replace(&mut self.graph, Graph::empty());
        let tools = serde_json::to_value(&*self);
        self.graph = graph;
        let mut tools = tools.map_err(|e| e.to_string())?;
        tools.as_object_mut().unwrap().remove("graph");
        Ok(Snapshot {
            graph: self.graph.clone(),
            tools,
        })
    }

    pub(crate) fn autosave(&mut self, ctx: &Context) {
        let Some(dir) = self.recovery_dir() else {
            return;
        };
        let now = ctx.input(|i| i.time);
        if let Some(job) = &self.project.recovery.job {
            if !job.is_finished() {
                return;
            }
            if let Err(e) = self
                .project
                .recovery
                .job
                .take()
                .unwrap()
                .join()
                .unwrap_or_else(|_| Err("Recovery worker stopped".into()))
            {
                self.project.message = Some((format!("Autosave failed · {e}"), PINK, now + 10.));
            }
        }
        let state = &mut self.project.recovery;
        if state.next == 0. {
            state.next = now + 120.;
        }
        if now < state.next {
            ctx.request_repaint_after(Duration::from_secs_f64(state.next - now));
            return;
        }
        if self.objects.busy()
            || self.placing_nodes()
            || self.project.pending.is_some()
            || ctx.input(|i| i.pointer.any_down())
        {
            ctx.request_repaint_after(Duration::from_secs(2));
            return;
        }
        self.project.recovery.next = now + 120.;
        ctx.request_repaint_after(Duration::from_secs(120));
        if !self.dirty() {
            return;
        }
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.project.path.hash(&mut hasher);
        let name = Path::new(self.project.name())
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy();
        let base = format!(
            "{}-{:08x}",
            name.chars().take(64).collect::<String>(),
            hasher.finish() as u32
        );
        let slot = self.project.recovery.slot;
        let path = dir.join(format!("{base}-{slot}.uv"));
        let wake = ctx.clone();
        let job = self.snapshot().and_then(|studio| {
            std::thread::Builder::new()
                .name("Autosave".into())
                .spawn(move || {
                    let result =
                        fs::create_dir_all(dir)
                            .map_err(|e| e.to_string())
                            .and_then(|_| {
                                files::write_file(&path, |w| {
                                    serde_json::to_writer(
                                        w,
                                        &Project {
                                            format: FORMAT.into(),
                                            version: VERSION,
                                            studio,
                                        },
                                    )
                                })
                            });
                    wake.request_repaint();
                    result
                })
                .map_err(|e| e.to_string())
        });
        match job {
            Ok(worker) => {
                self.project.recovery.slot = 1 - slot;
                self.project.recovery.job = Some(worker);
            }
            Err(e) => {
                self.project.message = Some((format!("Autosave failed · {e}"), PINK, now + 10.))
            }
        }
    }
}

#[test]
fn background_rotation_keeps_last_two_snapshots_without_overwriting_saved_project() {
    let mut studio = Studio::default();
    let dir = tempfile::tempdir().unwrap();
    let original = dir.path().join("scan.uv");
    studio.project.recent.path = Some(dir.path().join("recent.json"));
    studio.save_project(&original).unwrap();
    let before = fs::read(&original).unwrap();
    let ctx = Context::default();
    for edit in 1..=3 {
        studio.graph.rename(1, &format!("Revision {edit}"));
        studio.project.recovery.next = -1.;
        studio.autosave(&ctx);
        studio
            .project
            .recovery
            .job
            .take()
            .unwrap()
            .join()
            .unwrap()
            .unwrap();
        assert!(studio.dirty());
    }
    let mut revisions = Vec::new();
    for entry in fs::read_dir(studio.recovery_dir().unwrap()).unwrap() {
        let mut copy = Studio::default();
        copy.recover_copy(&entry.unwrap().path()).unwrap();
        revisions.push(copy.graph.get(1).unwrap().name.clone());
    }
    revisions.sort();
    assert_eq!(revisions, ["Revision 2", "Revision 3"]);
    assert_eq!(fs::read(&original).unwrap(), before);
}

#[test]
fn recover_as_unsaved_project_and_preserve_original() {
    let mut studio = Studio::default();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("copy.uv");
    let file = Project {
        format: FORMAT.into(),
        version: VERSION,
        studio: studio.snapshot().unwrap(),
    };
    files::write_file(&path, |w| serde_json::to_writer(w, &file)).unwrap();
    let mut other = Studio::default();
    other.graph.clear();
    other.recover_copy(&path).unwrap();
    assert_eq!(other.graph, studio.graph);
    assert!(other.dirty() && other.project.path.is_none());
}
