use super::*;
use crate::{geometry::Primitive, graph::Kind};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
type Links = BTreeMap<PathBuf, PathBuf>;

#[derive(Default)]
pub(super) struct Browser {
    open: bool,
    missing: Vec<PathBuf>,
    proposed: Links,
    worker: Option<std::thread::JoinHandle<(Links, usize)>>,
    status: String,
}

// Skip symlinks. When multiple files have the same name leave the choice to the user.
fn search(folder: PathBuf, missing: &[PathBuf]) -> (Links, usize) {
    let mut names: BTreeMap<_, Vec<PathBuf>> = missing
        .iter()
        .filter_map(|p| p.file_name())
        .map(|s| (s.to_ascii_lowercase(), vec![]))
        .collect();
    let mut dirs = vec![folder];
    let mut skipped = 0;
    while let Some(dir) = dirs.pop() {
        let Ok(entries) = fs::read_dir(dir) else {
            skipped += 1;
            continue;
        };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                dirs.push(entry.path());
            } else if kind.is_file()
                && let Some(matches) = names.get_mut(&entry.file_name().to_ascii_lowercase())
                && matches.len() < 2
            {
                matches.push(entry.path());
            }
        }
    }
    let links = missing
        .iter()
        .filter_map(|path| {
            let [target] = names
                .get(&path.file_name()?.to_ascii_lowercase())?
                .as_slice()
            else {
                return None;
            };
            Some((path.clone(), target.clone()))
        })
        .collect();
    (links, skipped)
}

impl Studio {
    fn missing_assets(&self) -> Vec<PathBuf> {
        let mut paths = Vec::new();
        for n in &self.graph.nodes {
            if let Some(tree) = &n.shader {
                tree.asset_paths(&mut paths);
            }
            match &n.kind {
                Kind::Source(Primitive::Obj(Some(obj))) => paths.push(obj.path.clone()),
                Kind::LoadAttribute(load) => paths.extend(load.file.iter().map(|f| f.path.clone())),
                _ => {}
            }
        }
        paths.extend(
            std::iter::once(&self.camera)
                .chain(self.layouts.cameras.values())
                .filter_map(|cam| cam.linked_texture().cloned()),
        );
        paths
            .into_iter()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .filter(|p| !p.as_os_str().is_empty() && !p.is_file())
            .collect()
    }

    fn relink_assets(&mut self, links: &Links) {
        for n in &mut self.graph.nodes {
            if let Some(tree) = &mut n.shader {
                let mut images = vec![];
                tree.asset_paths(&mut images);
                if images.iter().any(|p| links.contains_key(p)) {
                    Arc::make_mut(tree).relink_assets(links);
                }
            }
            match &mut n.kind {
                Kind::Source(Primitive::Obj(Some(obj))) => {
                    if let Some(new) = links.get(&obj.path) {
                        Arc::make_mut(obj).path.clone_from(new);
                    }
                }
                Kind::LoadAttribute(load) => {
                    if let Some(f) = &mut load.file
                        && let Some(new) = links.get(&f.path)
                    {
                        f.path.clone_from(new);
                    }
                }
                _ => {}
            }
        }
        for cam in std::iter::once(&mut self.camera).chain(self.layouts.cameras.values_mut()) {
            cam.relink_texture(links);
        }
    }

    pub(crate) fn open_assets(&mut self) {
        self.project.assets = Browser {
            open: true,
            missing: self.missing_assets(),
            ..Default::default()
        };
    }

    pub(crate) fn asset_window(&mut self, ctx: &Context) {
        let b = &mut self.project.assets;
        if !b.open {
            return;
        }
        if b.worker.as_ref().is_some_and(|job| job.is_finished()) {
            match b.worker.take().unwrap().join() {
                Ok((links, skipped)) => {
                    b.status = format!(
                        "{} unique matches · {skipped} unreadable folders",
                        links.len()
                    );
                    b.proposed = links;
                }
                Err(_) => b.status = "Folder search stopped.".into(),
            }
        }
        let mut refresh = false;
        let mut apply = false;
        Window::new("Missing Assets")
            .open(&mut b.open)
            .default_width(530.)
            .show(ctx, |ui| {
                ui.label(format!("{} missing paths", b.missing.len()));
                ui.weak(
                    "Search by filename, then review the matches. Embedded meshes and \
                     attributes keep their data. Only their source paths change.",
                );
                if b.worker.is_some() {
                    ui.spinner();
                    ui.label("Searching subfolders…");
                    ctx.request_repaint_after(Duration::from_millis(100));
                    return;
                }
                ui.horizontal(|ui| {
                    if ui.button("Search folder…").clicked()
                        && let Some(folder) = FileDialog::new().pick_folder()
                    {
                        let missing = b.missing.clone();
                        match std::thread::Builder::new()
                            .name("Asset search".into())
                            .spawn(move || search(folder, &missing))
                        {
                            Ok(job) => b.worker = Some(job),
                            Err(e) => b.status = e.to_string(),
                        }
                    }
                    refresh = ui.button("Rescan project").clicked();
                    apply = ui
                        .add_enabled(
                            !b.proposed.is_empty(),
                            Button::new(format!("Relink {}", b.proposed.len())),
                        )
                        .clicked();
                });
                if !b.status.is_empty() {
                    ui.label(&b.status);
                }
                ScrollArea::vertical().max_height(380.).show(ui, |ui| {
                    for p in &b.missing {
                        ui.separator();
                        ui.horizontal_wrapped(|ui| {
                            if ui.button("Locate…").clicked()
                                && let Some(new) = FileDialog::new().pick_file()
                            {
                                b.proposed.insert(p.clone(), new);
                            }
                            ui.label(p.display().to_string());
                        });
                        if let Some(new) = b.proposed.get(p) {
                            ui.colored_label(MINT, new.display().to_string());
                            if ui.small_button("Skip").clicked() {
                                b.proposed.remove(p);
                            }
                        }
                    }
                });
            });
        if apply {
            let mut links = std::mem::take(&mut b.proposed);
            links.retain(|old, new| !old.is_file() && new.is_file());
            self.relink_assets(&links);
        }
        if refresh || apply {
            self.open_assets();
            ctx.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn performance_asset_search_skips_duplicates_and_relinks_material_and_view() {
        let dir = tempfile::tempdir().unwrap();
        let duplicates = dir.path().join("sub");
        fs::create_dir(&duplicates).unwrap();
        let found = duplicates.join("Color.1001.png");
        for file in [
            found.clone(),
            dir.path().join("dup.png"),
            duplicates.join("dup.png"),
        ] {
            image::RgbaImage::new(4, 4).save(file).unwrap();
        }
        let missing = dir.path().join("moved/Color.1001.png");
        let (links, skipped) = search(
            dir.path().into(),
            &[missing.clone(), dir.path().join("old/dup.png")],
        );
        assert_eq!(skipped, 0);
        assert_eq!(links.len(), 1);
        let mut a = Studio::default();
        a.graph.get_mut(3).unwrap().shader = Some(crate::material::tests::preview_tree(
            [1., 0., 0., 1.],
            Some(missing.clone()),
        ));
        a.camera.preview_bake(
            missing.clone(),
            3,
            1001,
            crate::renderer::texture::Map::Color,
        );
        assert_eq!(a.missing_assets(), [missing]);
        a.relink_assets(&links);
        assert_eq!(a.camera.linked_texture(), Some(&found));
        assert!(a.missing_assets().is_empty());
        let path = dir.path().join("relocated.uv");
        a.write_project_copy(&path).unwrap();
        assert!(
            Studio::read_project(&path)
                .unwrap()
                .missing_assets()
                .is_empty()
        );
    }
}
