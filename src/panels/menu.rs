use super::*;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};

impl EditorWindow {
    pub(crate) fn entry_menu(
        &self,
        path: PathBuf,
        directory: bool,
        cx: &Context<Self>,
    ) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + use<> {
        let owner = cx.weak_entity();
        move |mut menu, _, cx| {
            let Some(editor) = owner.upgrade() else {
                return menu;
            };
            let (icons, items) = {
                let this = editor.read(cx);
                let root = this.app.library.contains(&path);
                let icons = this.app.settings.icons;
                let mut actions: Vec<(&'static str, &'static str)> = Vec::with_capacity(8);
                if !directory && !mcskin_library::is_project(&path) {
                    actions.push(("project", "Create project from skin"));
                }
                if !root {
                    actions.extend([("rename", "Rename…"), ("move", "Move to…")]);
                    if !directory {
                        actions.push(("clone", "Duplicate"));
                    }
                    actions.push(("delete", "Delete…"));
                }
                if directory {
                    actions.push(("new", "New skin…"));
                    if this.gallery_open {
                        actions.push(("project", "New project…"));
                    }
                    actions.extend([("folder-plus", "New folder…"), ("import", "Import here…")]);
                }
                actions.push(("open", "Show in file manager"));
                let items: Vec<_> = actions
                    .into_iter()
                    .map(|(key, label)| (key, this.app.tr(label)))
                    .collect();
                (icons, items)
            };
            for (key, label) in items {
                let path = path.clone();
                let owner = owner.clone();
                let accessible = label.clone();
                menu = menu.item(
                    PopupMenuItem::element(move |_, cx| {
                        div()
                            .flex()
                            .gap_2()
                            .items_center()
                            .child(icon(key, icons, cx.theme().foreground, 15.))
                            .child(label.clone())
                    })
                    .accessibility_label(accessible)
                    .on_click(move |_, w, cx| {
                        let _ = owner.update(cx, |this, cx| {
                            this.panels.selected = Some(path.clone());
                            match key {
                                "project" if directory => {
                                    let r = this.new_document_dialog(path.clone(), true, w, cx);
                                    this.report(r);
                                    this.changed(cx);
                                }
                                "project" => {
                                    let result = this.app.create_project(&path);
                                    if result.is_ok() {
                                        this.panels.selected =
                                            this.app.skin().map(|s| s.path.clone());
                                        this.gallery_open = false;
                                        this.focus.focus(w, cx);
                                    }
                                    this.report(result);
                                    this.changed(cx);
                                }
                                "rename" => {
                                    this.begin_dialog(FileDialog::Rename(path.clone()), w, cx)
                                }
                                "move" => this.begin_dialog(
                                    FileDialog::Move {
                                        source: path.clone(),
                                        parent: path.parent().unwrap_or(&path).to_owned(),
                                    },
                                    w,
                                    cx,
                                ),
                                "delete" => {
                                    this.begin_dialog(FileDialog::Delete(path.clone()), w, cx)
                                }
                                "folder-plus" => {
                                    this.begin_dialog(FileDialog::Folder(path.clone()), w, cx)
                                }
                                "clone" | "new" => {
                                    let r = if key == "clone" {
                                        this.app.duplicate(&path)
                                    } else {
                                        this.new_skin_dialog(Some(path.clone()), w, cx)
                                    };
                                    this.report(r);
                                    this.changed(cx);
                                }
                                "import" => this.pick_library_paths(Some(path.clone()), cx),
                                _ => cx.reveal_path(&path),
                            }
                        });
                    }),
                );
            }
            menu
        }
    }
}
