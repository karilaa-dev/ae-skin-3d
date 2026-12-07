use super::*;
use anyhow::Context as _;
use mcskin_renderer::{Scene, WorldMesh, litematic::Litematic};
use mcskin_storage::SceneId;
use std::{collections::HashMap, fs::File, path::Path, sync::Arc};

#[derive(Default)]
pub(super) struct SceneAssets {
    meshes: HashMap<SceneId, Arc<WorldMesh>>,
    spawns: HashMap<SceneId, [f32; 3]>,
    request: u64,
    loading: bool,
}

impl SceneAssets {
    pub(super) fn loaded_custom_mesh(&self, scene: &SceneId) -> Option<&Arc<WorldMesh>> {
        if self.loading || !scene.supports_placement() {
            return None;
        }
        self.meshes.get(scene)
    }

    pub(super) fn can_place_skin(&self, scene: &SceneId) -> bool {
        self.loaded_custom_mesh(scene).is_some()
    }
}

pub(super) struct SceneSetup {
    mesh: Option<Arc<WorldMesh>>,
    feet: [f32; 3],
    rotation: [f32; 3],
    anchor: Option<[f32; 3]>,
    time: u16,
    locked: bool,
}

impl SceneSetup {
    pub(super) fn apply<'a>(&'a self, scene: Scene<'a>) -> Scene<'a> {
        let scene = match &self.mesh {
            Some(mesh) => scene.with_world(mesh, self.feet, self.time, self.locked),
            None => scene,
        };
        scene.with_player_transform(self.feet, self.rotation, self.anchor)
    }
}

fn read_schematic(path: &Path) -> Result<WorldMesh> {
    let file = File::open(path)?;
    let schematic = Litematic::from_reader(file).map_err(anyhow::Error::msg)?;
    WorldMesh::from_litematic(&schematic)
}

impl EditorWindow {
    pub(super) fn open_scenes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu = None;
        if self.placement_active() {
            self.set_placement_tool(None, cx);
        }
        self.app.editor.end();
        self.viewport.end_placement_gesture();
        self.gallery_open = false;
        self.scenes_open = true;
        self.layers_open = false;
        self.lighting_open = false;
        self.focus.focus(window, cx);
        self.changed(cx);
    }

    pub(super) fn close_scenes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.scene_rename = None;
        self.scenes_open = false;
        self.menu = None;
        self.focus.focus(window, cx);
        self.changed(cx);
    }

    pub(super) fn can_place_from_scenes(&self) -> bool {
        self.scenes_open
            && self.view_model_id().is_some()
            && self
                .scene_assets
                .can_place_skin(&self.app.settings.active_scene())
    }

    pub(super) fn place_from_scenes(
        &mut self,
        id: SceneId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.can_place_from_scenes() && id == self.app.settings.active_scene() {
            self.close_scenes(window, cx);
            self.set_placement_tool(Some(PlacementTool::Surface), cx);
        }
    }

    pub(super) fn scene_setup(&self) -> SceneSetup {
        let settings = &self.app.settings;
        let id = settings.active_scene();
        let mesh = self.scene_assets.meshes.get(&id);
        let options = settings.scene_options(&id);
        SceneSetup {
            mesh: mesh.cloned(),
            feet: options.resolved_position(mesh.map_or([0.; 3], |m| m.spawn())),
            rotation: options.rotation,
            anchor: self.placement_anchor,
            time: settings.scene_time,
            locked: settings.scene_lighting_locked(),
        }
    }

    pub(super) fn placement_transform(&self) -> ([f32; 3], [f32; 3]) {
        let setup = self.scene_setup();
        (setup.feet, setup.rotation)
    }

    pub(super) fn with_scene_spawn_axis(
        &mut self,
        scene: &SceneId,
        axis: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
        apply: impl FnOnce(&mut Self, f32, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if let Some(spawn) = self.scene_assets.spawns.get(scene) {
            apply(self, spawn[axis], window, cx);
            return;
        }
        let SceneId::Custom(path) = scene else {
            return;
        };
        let path = path.clone();
        let scene = scene.clone();
        // A catalog entry can be edited before its mesh has been opened this session.
        let worker = cx.background_executor().spawn(async move {
            read_schematic(&path)
                .with_context(|| format!("Loading {}", path.display()))
                .map(|mesh| mesh.spawn())
        });
        cx.spawn_in(window, async move |weak, cx| {
            let result = worker.await;
            let _ = weak.update_in(cx, |this, w, cx| match result {
                Ok(spawn) => {
                    this.scene_assets.spawns.insert(scene, spawn);
                    apply(this, spawn[axis], w, cx);
                }
                Err(error) => {
                    this.report(Err(error));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn update_placement(
        &mut self,
        feet: [f32; 3],
        rotation: [f32; 3],
        cx: &mut Context<Self>,
    ) {
        if !self.placement_active() || !feet.iter().chain(&rotation).all(|v| v.is_finite()) {
            return;
        }
        let id = self.app.settings.active_scene();
        if !self.scene_assets.can_place_skin(&id) {
            return;
        }
        let (old_feet, old_rotation) = self.placement_transform();
        if feet == old_feet && rotation == old_rotation {
            return;
        }
        let mut options = self.app.settings.scene_options(&id);
        if feet != old_feet {
            options.set_position(feet);
        }
        options.rotation = rotation;
        self.app.settings.set_scene_options(&id, options);
        self.save_preferences_debounced(true, cx);
    }

    pub(super) fn restore_scene(&mut self, cx: &mut Context<Self>) {
        let id = self.app.settings.active_scene();
        if id != SceneId::Studio {
            self.select_scene(id, cx);
        }
    }

    pub(crate) fn select_scene(&mut self, id: SceneId, cx: &mut Context<Self>) {
        self.exit_walkthrough(cx);
        if id != SceneId::Studio && !self.scene_assets.meshes.contains_key(&id) {
            self.load_scene(id, false, cx);
        } else {
            self.scene_assets.request += 1;
            self.scene_assets.loading = false;
            self.activate_loaded_scene(&id, false, cx);
        }
    }

    fn activate_loaded_scene(&mut self, id: &SceneId, imported: bool, cx: &mut Context<Self>) {
        let switching = self.app.settings.active_scene() != *id;
        if switching || imported {
            self.exit_walkthrough(cx);
            self.viewport.end_placement_gesture();
            self.placement_anchor = None;
            self.placement_inspector = None;
            self.placement_tool = None;
        }
        self.app.settings.activate_scene(id);
        if self.placement_active() || switching || id.supports_rotation() {
            self.frame_scene_player();
        }
        self.app.status.clear();
        self.persist(cx);
    }

    pub(crate) fn choose_litematic(&mut self, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(self.app.tr("Open Litematica schematic (.litematic)").into()),
        });
        cx.spawn(async move |this, cx| {
            let result: Result<_> = async { picker.await? }.await;
            let _ = this.update(cx, |this, cx| match result {
                Ok(Some(paths)) => {
                    if let Some(path) = paths.into_iter().next() {
                        this.load_scene(SceneId::Custom(path), true, cx);
                    }
                }
                Ok(None) => (),
                Err(error) => {
                    this.report(Err(error));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn load_scene(&mut self, id: SceneId, import: bool, cx: &mut Context<Self>) {
        self.scene_assets.request += 1;
        self.scene_assets.loading = true;
        let request = self.scene_assets.request;
        let worker = cx.background_executor().spawn(async move {
            let mesh = match &id {
                SceneId::Studio => unreachable!("the classic scene has no world mesh"),
                SceneId::Plains => WorldMesh::plains(),
                SceneId::Superflat => WorldMesh::superflat(),
                SceneId::Custom(path) => read_schematic(path)
                    .with_context(|| format!("Opening scene {}", path.display()))?,
            };
            Ok((id, Arc::new(mesh)))
        });
        self.app.status = self.app.tr("Loading scene…");
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = worker.await;
            let _ = this.update(cx, |this, cx| {
                let current = request == this.scene_assets.request;
                if current {
                    this.scene_assets.loading = false;
                }
                match result {
                    Ok((id, mesh)) => {
                        this.scene_assets.spawns.insert(id.clone(), mesh.spawn());
                        if import && let SceneId::Custom(path) = &id {
                            this.app
                                .settings
                                .register_custom_scene(path.clone(), mesh.spawn());
                        }
                        // A completed import belongs in the list even when the user has
                        // selected another scene in the meantime. Only the latest selects it.
                        if !current {
                            if import {
                                this.persist_ui(cx);
                            }
                            return;
                        }
                        if matches!(id, SceneId::Custom(_)) {
                            // Keep presets on disk, but only keep the current custom mesh in memory.
                            this.scene_assets
                                .meshes
                                .retain(|key, _| !matches!(key, SceneId::Custom(_)));
                        }
                        this.scene_assets.meshes.insert(id.clone(), mesh);
                        this.activate_loaded_scene(&id, import, cx);
                    }
                    Err(error) if current => {
                        // A missing file at startup leaves its catalog entry available.
                        let active = this.app.settings.active_scene();
                        if matches!(active, SceneId::Custom(_))
                            && !this.scene_assets.meshes.contains_key(&active)
                        {
                            this.activate_loaded_scene(&SceneId::Studio, false, cx);
                        }
                        this.report(Err(error));
                        cx.notify();
                    }
                    Err(_) => (),
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::{Arc, SceneAssets, SceneId, WorldMesh};

    #[test]
    fn placement_requires_a_loaded_imported_scene() {
        let mut assets = SceneAssets::default();
        let imported = SceneId::Custom("house.litematic".into());
        assert!(!assets.can_place_skin(&imported));
        let mesh = Arc::new(WorldMesh::superflat());
        for builtin in [SceneId::Studio, SceneId::Superflat, SceneId::Plains] {
            assets.meshes.insert(builtin.clone(), mesh.clone());
            assert!(!assets.can_place_skin(&builtin));
        }
        assets.meshes.insert(imported.clone(), mesh);
        assert!(assets.can_place_skin(&imported));
        assets.loading = true;
        assert!(!assets.can_place_skin(&imported));
    }
}
