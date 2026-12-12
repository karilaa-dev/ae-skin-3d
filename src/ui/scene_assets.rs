use super::*;
use anyhow::Context as _;
use mcskin_renderer::{
    Scene, WorldMesh,
    litematic::{Litematic, LoadCancellation},
};
use mcskin_storage::SceneId;
use sha2::{Digest, Sha256};
use std::{
    cell::RefCell,
    collections::HashMap,
    fs::File,
    io::{self, Read},
    path::Path,
    rc::Rc,
    sync::Arc,
};

#[derive(Default)]
pub(super) struct SceneAssets {
    meshes: HashMap<SceneId, Arc<WorldMesh>>,
    spawns: HashMap<SceneId, [f32; 3]>,
    source_digests: HashMap<SceneId, [u8; 32]>,
    pending_loads: HashMap<SceneId, PendingLoad>,
    loading: Option<SceneId>,
}

struct PendingLoad {
    import: bool,
    cancel: LoadCancellation,
    spawn_requests: Vec<async_channel::Sender<[f32; 3]>>,
}

impl Drop for PendingLoad {
    fn drop(&mut self) {
        // Also covers reimport, catalog deletion and closing the window.
        self.cancel.cancel();
    }
}

impl SceneAssets {
    fn leave_selection(&mut self) {
        if let Some(id) = self.loading.take()
            && self
                .pending_loads
                .get(&id)
                .is_some_and(|load| !load.import && load.spawn_requests.is_empty())
        {
            self.pending_loads.remove(&id);
        }
    }

    fn begin_load(&mut self, id: &SceneId, import: bool) -> Option<LoadCancellation> {
        if self.loading.as_ref() != Some(id) {
            self.leave_selection();
            self.loading = Some(id.clone());
        }
        // Repeated clicks (including returning to an in-flight import) share
        // the worker. An explicit reimport must read the new file.
        if !import && self.pending_loads.contains_key(id) {
            return None;
        }
        Some(self.start_load(id, import))
    }

    fn start_load(&mut self, id: &SceneId, import: bool) -> LoadCancellation {
        let cancel = LoadCancellation::default();
        self.pending_loads.insert(
            id.clone(),
            PendingLoad {
                import,
                cancel: cancel.clone(),
                spawn_requests: Vec::new(),
            },
        );
        cancel
    }

    fn request_spawn(
        &mut self,
        id: &SceneId,
    ) -> (Option<LoadCancellation>, async_channel::Receiver<[f32; 3]>) {
        let start = (!self.pending_loads.contains_key(id)).then(|| self.start_load(id, false));
        let (tx, rx) = async_channel::bounded(1);
        self.pending_loads
            .get_mut(id)
            .unwrap()
            .spawn_requests
            .push(tx);
        (start, rx)
    }

    fn finish_load(
        &mut self,
        id: &SceneId,
        cancel: &LoadCancellation,
        spawn: Option<[f32; 3]>,
    ) -> Option<bool> {
        if cancel.is_cancelled() {
            return None;
        }
        let load = self.pending_loads.remove(id)?;
        if let Some(spawn) = spawn {
            self.spawns.insert(id.clone(), spawn);
            for request in &load.spawn_requests {
                let _ = request.try_send(spawn);
            }
        }
        let current = self.loading.as_ref() == Some(id);
        if current {
            self.loading = None;
        }
        Some(current)
    }

    pub(super) fn loaded_custom_mesh(&self, scene: &SceneId) -> Option<&Arc<WorldMesh>> {
        if self.loading.is_some() || !scene.supports_placement() {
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

impl Drop for SceneSetup {
    fn drop(&mut self) {
        // An in-flight render may outlive the editor's reference to this mesh.
        if let Some(mesh) = self.mesh.take() {
            release_mesh(mesh);
        }
    }
}

struct SchematicReader {
    file: File,
    digest: Rc<RefCell<Sha256>>,
}

impl Read for SchematicReader {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self.file.read(buffer)?;
        self.digest.borrow_mut().update(&buffer[..count]);
        Ok(count)
    }
}

fn read_schematic(path: &Path, cancel: &LoadCancellation) -> Result<(WorldMesh, [u8; 32])> {
    let mut pass_digests = Vec::new();
    let schematic = Litematic::from_reopenable_with_cancel(
        || {
            let file = File::open(path)?;
            let digest = Rc::new(RefCell::new(Sha256::new()));
            pass_digests.push(digest.clone());
            Ok(SchematicReader { file, digest })
        },
        cancel,
    )
    .map_err(anyhow::Error::msg)?;
    let mut hashes = pass_digests
        .into_iter()
        .map(|digest| digest.take().finalize());
    let hash = hashes
        .next()
        .context("Could not read the .litematic file")?;
    anyhow::ensure!(
        hashes.all(|other| other == hash),
        "Schematic file changed while loading"
    );
    Ok((
        WorldMesh::from_owned_litematic_with_cancel(schematic, cancel)?,
        hash.into(),
    ))
}

// Dropping a large mesh can free thousands of chunk, collision and lighting
// allocations. Keep that work out of the UI event handler.
fn retire_mesh(mesh: Arc<WorldMesh>, cx: &Context<EditorWindow>) {
    cx.background_executor()
        .spawn(async move { release_mesh(mesh) })
        .detach();
}

fn release_mesh(mesh: Arc<WorldMesh>) {
    // Only the last holder does the work. A normal frame just releases its Arc.
    if let Some(mesh) = Arc::into_inner(mesh) {
        let bytes: usize = mesh
            .chunks
            .iter()
            .map(|chunk| std::mem::size_of_val(chunk.quads.as_slice()))
            .sum();
        drop(mesh);
        if bytes >= 64 * 1024 * 1024 {
            release_unused_pages();
        }
    }
}

pub(super) fn release_unused_pages() {
    // glibc keeps freed, scattered allocations in each worker's arena.
    // Return whole unused pages after large releases, off the UI thread.
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: malloc_trim is thread-safe and takes only a size hint, no pointers.
    unsafe {
        libc::malloc_trim(0);
    }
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
        let (feet, rotation) = if let Some(view) = self.paused_walk_view() {
            (
                view.feet.map(|v| v as f32),
                [0., -view.yaw.to_degrees(), 0.],
            )
        } else {
            (
                options.resolved_position(mesh.map_or([0.; 3], |m| m.spawn())),
                options.rotation,
            )
        };
        SceneSetup {
            mesh: mesh.cloned(),
            feet,
            rotation,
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
        let SceneId::Custom(_) = scene else {
            return;
        };
        // Resetting multiple axes in the catalog, or then opening the scene,
        // must not build several copies of the same large mesh.
        let (start, spawn) = self.scene_assets.request_spawn(scene);
        if let Some(cancel) = start {
            self.spawn_scene_worker(scene.clone(), false, cancel, cx);
        }
        cx.spawn_in(window, async move |weak, cx| {
            if let Ok(spawn) = spawn.recv().await {
                let _ = weak.update_in(cx, |this, w, cx| apply(this, spawn[axis], w, cx));
            }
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
        self.forget_walk_placement(&id);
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
        if id != SceneId::Studio
            && (!self.scene_assets.meshes.contains_key(&id)
                || self.scene_assets.pending_loads.contains_key(&id))
        {
            self.load_scene(id, false, cx);
        } else {
            self.scene_assets.leave_selection();
            self.activate_loaded_scene(&id, false, cx);
        }
    }

    fn activate_loaded_scene(&mut self, id: &SceneId, mesh_changed: bool, cx: &mut Context<Self>) {
        let previous = self.app.settings.active_scene();
        let switching = previous != *id;
        if switching || mesh_changed {
            self.viewport.scene_changed();
            self.exit_walkthrough(cx);
            self.viewport.end_placement_gesture();
            self.placement_anchor = None;
            self.placement_inspector = None;
            self.placement_tool = None;
        }
        if switching
            && matches!(previous, SceneId::Custom(_))
            && let Some(mesh) = self.scene_assets.meshes.remove(&previous)
        {
            retire_mesh(mesh, cx);
        }
        self.app.settings.activate_scene(id);
        if self.placement_active() || switching || id.supports_rotation() {
            self.frame_scene_player();
        }
        self.restore_walk_heading();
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

    pub(super) fn remove_custom_scene(&mut self, id: &SceneId, cx: &mut Context<Self>) {
        let active = self.app.settings.active_scene() == *id;
        let mut settings = self.app.settings.clone();
        if !settings.remove_custom_scene(id) {
            return;
        }
        if let Err(error) = settings.save(&self.app.paths.settings) {
            self.report(Err(error));
            cx.notify();
            return;
        }
        if active {
            self.viewport.scene_changed();
            self.exit_walkthrough(cx);
            self.viewport.end_placement_gesture();
            self.placement_anchor = None;
            self.placement_inspector = None;
            self.placement_tool = None;
        }
        self.scene_assets.pending_loads.remove(id);
        if self.scene_assets.loading.as_ref() == Some(id) {
            self.scene_assets.loading = None;
            self.app.status.clear();
        }
        self.forget_walk_placement(id);
        if let Some(mesh) = self.scene_assets.meshes.remove(id) {
            retire_mesh(mesh, cx);
        }
        self.scene_assets.source_digests.remove(id);
        self.scene_assets.spawns.remove(id);
        self.app.settings = settings;
        if active {
            self.frame_scene_player();
        }
        self.changed(cx);
    }

    fn load_scene(&mut self, id: SceneId, import: bool, cx: &mut Context<Self>) {
        self.app.status = self.app.tr("Loading scene…");
        cx.notify();
        if let Some(cancel) = self.scene_assets.begin_load(&id, import) {
            self.spawn_scene_worker(id, import, cancel, cx);
        }
    }

    fn spawn_scene_worker(
        &mut self,
        id: SceneId,
        import: bool,
        cancel: LoadCancellation,
        cx: &mut Context<Self>,
    ) {
        let loading_id = id.clone();
        let token = cancel.clone();
        let worker = cx.background_executor().spawn(async move {
            anyhow::ensure!(!token.is_cancelled(), "Scene load cancelled");
            let (mesh, digest) = match &id {
                SceneId::Studio => unreachable!("the classic scene has no world mesh"),
                SceneId::Plains => (WorldMesh::plains(), None),
                SceneId::Superflat => (WorldMesh::superflat(), None),
                SceneId::Custom(path) => {
                    let (mesh, digest) = read_schematic(path, &token)
                        .inspect_err(|_| release_unused_pages())
                        .with_context(|| format!("Opening scene {}", path.display()))?;
                    (mesh, Some(digest))
                }
            };
            Ok((id, Arc::new(mesh), digest))
        });
        cx.spawn(async move |this, cx| {
            let result = worker.await;
            let _ = this.update(cx, |this, cx| {
                // A deleted or reimported preset can have an older load still in flight.
                let spawn = result.as_ref().ok().map(|(_, mesh, _)| mesh.spawn());
                let Some(current) = this.scene_assets.finish_load(&loading_id, &cancel, spawn)
                else {
                    if let Ok((_, mesh, _)) = result {
                        retire_mesh(mesh, cx);
                    }
                    return;
                };
                match result {
                    Ok((id, mesh, digest)) => {
                        if !current && !import {
                            retire_mesh(mesh, cx);
                            return;
                        }
                        if let Some(digest) = digest {
                            let old = this.scene_assets.source_digests.insert(id.clone(), digest);
                            if import || old.is_some_and(|old| old != digest) {
                                if id == this.app.settings.active_scene() {
                                    this.exit_walkthrough(cx);
                                }
                                this.forget_walk_placement(&id);
                            }
                        }
                        if import && let SceneId::Custom(path) = &id {
                            this.app
                                .settings
                                .register_custom_scene(path.clone(), mesh.spawn());
                        }
                        // A completed import belongs in the list even when the user has
                        // selected another scene in the meantime. Only the latest selects it.
                        if !current {
                            retire_mesh(mesh, cx);
                            if import {
                                this.persist_ui(cx);
                            }
                            return;
                        }
                        if let Some(old) = this.scene_assets.meshes.insert(id.clone(), mesh) {
                            retire_mesh(old, cx);
                        }
                        this.activate_loaded_scene(&id, true, cx);
                    }
                    Err(error) if current || !import => {
                        // A missing file at startup leaves its catalog entry available.
                        let active = this.app.settings.active_scene();
                        if current
                            && matches!(active, SceneId::Custom(_))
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
    fn rapid_selections_cancel_old_loads_and_share_pending_work() {
        let mut assets = SceneAssets::default();
        let large = SceneId::Custom("large.litematic".into());
        let small = SceneId::Custom("small.litematic".into());
        let first = assets.begin_load(&large, false).unwrap();
        assert!(assets.begin_load(&large, false).is_none());
        assert!(!first.is_cancelled());
        let second = assets.begin_load(&small, false).unwrap();
        assert!(first.is_cancelled());
        assert_eq!(assets.pending_loads.len(), 1);
        let third = assets.begin_load(&large, false).unwrap();
        assert!(second.is_cancelled());
        // A late completion for the very same path cannot consume its replacement.
        assert_eq!(assets.finish_load(&large, &first, None), None);
        assert_eq!(assets.finish_load(&large, &third, None), Some(true));
        assert!(assets.loading.is_none());
        assert!(assets.pending_loads.is_empty());
    }

    #[test]
    fn cached_selection_keeps_imports_but_cancels_unneeded_meshes() {
        let mut assets = SceneAssets::default();
        let scene = SceneId::Custom("house.litematic".into());
        let import = assets.begin_load(&scene, true).unwrap();
        let selection = assets.begin_load(&SceneId::Plains, false).unwrap();
        assets.leave_selection();
        assert!(selection.is_cancelled());
        assert!(!import.is_cancelled());
        assert_eq!(assets.finish_load(&scene, &import, None), Some(false));
        assert!(assets.pending_loads.is_empty());
    }

    #[test]
    fn reimport_delete_and_window_close_retire_the_worker() {
        let mut assets = SceneAssets::default();
        let scene = SceneId::Custom("house.litematic".into());
        let first = assets.begin_load(&scene, true).unwrap();
        assets.leave_selection();
        assert!(assets.begin_load(&scene, false).is_none());
        let second = assets.begin_load(&scene, true).unwrap();
        assert!(first.is_cancelled());
        assert_eq!(assets.finish_load(&scene, &first, None), None);
        assets.pending_loads.remove(&scene);
        assert!(second.is_cancelled());
        let last = assets.begin_load(&scene, false).unwrap();
        drop(assets);
        assert!(last.is_cancelled());
    }

    #[test]
    fn spawn_resets_share_the_selected_mesh_and_observe_deletion() {
        let mut assets = SceneAssets::default();
        let scene = SceneId::Custom("castle.litematic".into());
        let (first, x) = assets.request_spawn(&scene);
        let (second, y) = assets.request_spawn(&scene);
        assert!(second.is_none());
        assert!(assets.loading.is_none());
        assert!(assets.begin_load(&scene, false).is_none());
        let spawn = [2., 4., 8.];
        assert_eq!(
            assets.finish_load(&scene, &first.unwrap(), Some(spawn)),
            Some(true)
        );
        assert_eq!(x.try_recv().unwrap(), spawn);
        assert_eq!(y.try_recv().unwrap(), spawn);
        assert_eq!(assets.spawns[&scene], spawn);

        let other = SceneId::Custom("tower.litematic".into());
        let load = assets.begin_load(&other, false).unwrap();
        let (_, reset) = assets.request_spawn(&other);
        assets.pending_loads.remove(&other);
        assert_eq!(assets.finish_load(&other, &load, Some(spawn)), None);
        assert!(reset.is_closed());
        assert!(!assets.spawns.contains_key(&other));
    }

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
        assets.loading = Some(imported.clone());
        assert!(!assets.can_place_skin(&imported));
    }
}
