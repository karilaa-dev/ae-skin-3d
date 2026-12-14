use super::*;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};

/// Painting still has one target. The extra selection belongs to this
/// sidebar, and follows layer IDs through reordering and preset changes.
#[derive(Default)]
pub(super) struct LayerSelection {
    pub(super) ids: BTreeSet<u64>,
    anchor: Option<u64>,
}

impl LayerSelection {
    fn single(&mut self, id: u64) {
        self.ids.clear();
        self.ids.insert(id);
        self.anchor = Some(id);
    }

    pub(super) fn sync(&mut self, p: &Project) {
        let active = p.layers[p.active].id;
        if !self.ids.contains(&active) {
            self.single(active);
        } else if self.ids.len() > 1 {
            self.ids = p
                .layers
                .iter()
                .map(|l| l.id)
                .filter(|id| self.ids.contains(id))
                .collect();
        }
        if self.anchor.is_none_or(|id| !self.ids.contains(&id)) {
            self.anchor = Some(active);
        }
    }

    fn click(&mut self, p: &Project, index: usize, toggle: bool, range: bool) -> usize {
        let id = p.layers[index].id;
        if range {
            let from = p
                .layers
                .iter()
                .position(|l| Some(l.id) == self.anchor)
                .unwrap_or(p.active);
            if !toggle {
                self.ids.clear();
            }
            self.ids.extend(
                p.layers[from.min(index)..=from.max(index)]
                    .iter()
                    .map(|l| l.id),
            );
        } else if toggle && self.ids.len() > 1 && self.ids.remove(&id) {
            let active = if index == p.active {
                p.layers
                    .iter()
                    .position(|l| self.ids.contains(&l.id))
                    .unwrap()
            } else {
                p.active
            };
            self.anchor = Some(p.layers[active].id);
            return active;
        } else if toggle {
            self.ids.insert(id);
            self.anchor = Some(id);
        } else {
            self.single(id);
        }
        index
    }

    fn context(&mut self, id: u64) {
        if !self.ids.contains(&id) {
            self.single(id);
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum LayerCommand {
    Rename,
    Toggle,
    Duplicate,
    Up,
    Down,
    Merge,
    Delete,
}

impl LayerCommand {
    pub(super) fn enabled(self, p: &Project, selection: &LayerSelection) -> bool {
        match self {
            Self::Up => p.active + 1 < p.layers.len(),
            Self::Down => p.active > 0,
            Self::Merge => p.can_merge(&selection.ids),
            Self::Delete => p.layers.len() > 1,
            _ => true,
        }
    }
}

impl EditorWindow {
    pub(super) fn select_project_layer(
        &mut self,
        index: usize,
        modifiers: Option<Modifiers>,
        cx: &mut Context<Self>,
    ) {
        let Some(p) = self.app.project() else { return };
        let selection = &mut self.project_ui.layers;
        let target = if let Some(m) = modifiers {
            selection.click(p, index, m.control || m.platform, m.shift)
        } else {
            selection.context(p.layers[index].id);
            index
        };
        self.app
            .editor
            .select_layer(self.app.active.unwrap(), target);
        self.changed(cx);
    }

    pub(super) fn layer_command(
        &mut self,
        action: LayerCommand,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(p) = self.app.project() else { return };
        if !action.enabled(p, &self.project_ui.layers) {
            return;
        }
        let i = p.active;
        match action {
            LayerCommand::Rename => self.project_prompt(ProjectAction::Layer(i), w, cx),
            LayerCommand::Toggle => self.project_edit(cx, |p| p.toggle(i)),
            LayerCommand::Duplicate => {
                let suffix = self.app.tr("Copy");
                self.project_edit(cx, |p| {
                    p.duplicate_layer(i, format!("{} ({suffix})", p.layers[i].name))
                });
            }
            LayerCommand::Up => self.project_edit(cx, |p| p.move_layer(i, i + 1)),
            LayerCommand::Down => self.project_edit(cx, |p| p.move_layer(i, i - 1)),
            LayerCommand::Merge => self.project_prompt(
                ProjectAction::Merge(self.project_ui.layers.ids.clone()),
                w,
                cx,
            ),
            LayerCommand::Delete => self.project_prompt(ProjectAction::DeleteLayer(i), w, cx),
        }
    }

    pub(super) fn layer_menu(
        &self,
        doc: DocId,
        layer: u64,
        cx: &Context<Self>,
    ) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + use<> {
        let owner = cx.weak_entity();
        move |mut menu, _, cx| {
            let Some(editor) = owner.upgrade() else {
                return menu;
            };
            let this = editor.read(cx);
            let Some(p) = this.app.project() else {
                return menu;
            };
            let visibility = if p.layers[p.active].visible {
                "Hide layer"
            } else {
                "Show layer"
            };
            for (label, action) in [
                ("Rename layer", LayerCommand::Rename),
                (visibility, LayerCommand::Toggle),
                ("Duplicate layer", LayerCommand::Duplicate),
                ("Move layer up", LayerCommand::Up),
                ("Move layer down", LayerCommand::Down),
                ("Merge selected layers", LayerCommand::Merge),
                ("Delete layer", LayerCommand::Delete),
            ] {
                if matches!(action, LayerCommand::Merge | LayerCommand::Delete) {
                    menu = menu.separator();
                }
                let owner = owner.clone();
                menu = menu.item(
                    PopupMenuItem::new(this.app.tr(label))
                        .disabled(!action.enabled(p, &this.project_ui.layers))
                        .on_click(move |_, w, cx| {
                            let _ = owner.update(cx, |this, cx| {
                                if this.app.active == Some(doc)
                                    && this
                                        .app
                                        .project()
                                        .is_some_and(|p| p.layers[p.active].id == layer)
                                {
                                    this.layer_command(action, w, cx);
                                }
                            });
                        }),
                );
            }
            menu
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{LayerSelection, Project, RgbaImage};

    #[test]
    fn selection_handles_ranges_context_clicks_and_stack_changes() {
        let mut p = Project::new("A".into(), RgbaImage::new(1, 1));
        for name in ["B", "C", "D"] {
            p.add_layer(name.into(), RgbaImage::new(1, 1));
        }
        let mut selection = LayerSelection::default();
        selection.sync(&p);
        p.active = selection.click(&p, 1, true, false);
        assert_eq!(selection.ids, [2, 4].into());
        selection.context(4);
        assert_eq!(selection.ids, [2, 4].into());
        p.active = selection.click(&p, 3, false, true);
        assert_eq!(selection.ids, [2, 3, 4].into());
        p.active = selection.click(&p, 3, true, false);
        assert_eq!(selection.ids, [2, 3].into());
        assert!(selection.ids.contains(&p.layers[p.active].id));
        p.move_layer(1, 3);
        selection.sync(&p);
        assert_eq!(selection.ids, [2, 3].into());
        p.remove_layer(1);
        selection.sync(&p);
        assert_eq!(selection.ids, [2].into());
        selection.context(1);
        assert_eq!(selection.ids, [1].into());
    }
}
