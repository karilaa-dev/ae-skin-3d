use super::*;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};

impl EditorWindow {
    pub(super) fn entry_menu(
        &self,
        path: PathBuf,
        directory: bool,
        cx: &Context<Self>,
    ) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + use<> {
        let owner = cx.weak_entity();
        let root = self.app.library.contains(&path);
        let icons = self.app.settings.icons;
        let mut actions = Vec::new();
        if !root {
            actions.extend([("rename", "Rename…"), ("move", "Move to…")]);
            if !directory {
                actions.push(("clone", "Duplicate"));
            }
            actions.push(("delete", "Delete…"));
        }
        if directory {
            actions.extend([
                ("new", "New skin…"),
                ("folder-plus", "New folder…"),
                ("import", "Import here…"),
            ]);
        }
        #[cfg(not(target_family = "wasm"))]
        actions.push(("open", "Show in file manager"));
        #[cfg(target_family = "wasm")]
        if !directory {
            actions.push(("export-skin", "Download skin"));
        }
        let items: Vec<_> = actions
            .into_iter()
            .map(|(key, label)| (key, self.app.tr(label)))
            .collect();
        move |mut menu, _, _| {
            for (key, label) in &items {
                let (key, label) = (*key, label.clone());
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
                                "clone" => {
                                    let r = this.app.duplicate(&path);
                                    this.report(r);
                                    this.changed(cx);
                                }
                                "new" => {
                                    let r = this.new_skin_dialog(Some(path.clone()), w, cx);
                                    this.report(r);
                                    this.changed(cx);
                                }
                                "folder-plus" => {
                                    this.begin_dialog(FileDialog::Folder(path.clone()), w, cx)
                                }
                                "import" => this.pick_library_paths(Some(path.clone()), cx),
                                #[cfg(not(target_family = "wasm"))]
                                "open" => cx.reveal_path(&path),
                                #[cfg(target_family = "wasm")]
                                "export-skin" => {
                                    let result =
                                        this.app.export_path(&path).and_then(|(name, png)| {
                                            crate::browser::download(&name, "image/png", &png)
                                        });
                                    this.report(result);
                                    cx.notify();
                                }
                                _ => {}
                            }
                        });
                    }),
                );
            }
            menu
        }
    }
}
