use super::*;
use std::rc::Rc;

/// Built only when a picker opens. All submenus target the same library
/// entry, even if the editor has a different document active.
struct ModelChoices {
    owner: WeakEntity<EditorWindow>,
    path: PathBuf,
    current: String,
    ids: Vec<String>,
}

impl ModelChoices {
    fn menu(
        self: &Rc<Self>,
        folder: &str,
        mut menu: PopupMenu,
        w: &mut Window,
        cx: &mut Context<PopupMenu>,
    ) -> PopupMenu {
        for (label, target) in model_picker::entries(&self.ids, folder, "") {
            let choices = self.clone();
            match target {
                model_picker::Target::Back => {}
                model_picker::Target::Folder(path) => {
                    menu = menu.submenu(label, w, cx, move |menu, w, cx| {
                        choices.menu(&path, menu, w, cx)
                    });
                }
                model_picker::Target::Model(id) => {
                    let icon = model_picker::model_icon(&id);
                    let accessible = label.clone();
                    menu = menu.item(
                        PopupMenuItem::element(move |_, cx| {
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(crate::assets::icon(
                                    icon,
                                    IconSet::Lucid,
                                    cx.theme().foreground,
                                    15.,
                                ))
                                .child(label.clone())
                        })
                        .accessibility_label(accessible)
                        .checked(self.current == id)
                        .on_click(move |_, _, cx| {
                            let _ = choices.owner.update(cx, |this, cx| {
                                this.change_gallery_model(&choices.path, &choices.current, &id, cx);
                            });
                        }),
                    );
                }
            }
        }
        menu.scrollable(true)
    }
}

impl EditorWindow {
    pub(super) fn gallery_model_picker(
        &self,
        id: impl Into<ElementId>,
        path: &Path,
        model: Option<&str>,
        on_card: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let owner = cx.weak_entity();
        let path = path.to_owned();
        let name = if on_card {
            model
                .map(card_model_label)
                .unwrap_or_else(|| self.app.tr("Skin"))
        } else {
            model.map(model_short_label).unwrap_or_else(|| "—".into())
        };
        let tip = format!("{} · {name}", self.app.tr("Change model"));
        let button = Button::new(id).small().min_w_0().max_w_full().p_0();
        let label = div().min_w_0().truncate().child(name);
        let button = if on_card {
            button
                .text()
                .h_full()
                .text_color(cx.theme().muted_foreground)
                .child(label.text_size(ui_size(11.)))
        } else {
            let icon = model.map_or("model", model_picker::model_icon);
            button
                .ghost()
                .h(ui_size(26.))
                .justify_start()
                .child(self.glyph(icon, cx.theme().foreground, chrome::LABEL_ICON))
                .child(label)
                .child(self.glyph("chevron-down", cx.theme().muted_foreground, 12.))
        };
        button
            .accessibility_label(tip.clone())
            .tooltip(tip)
            .dropdown_menu_with_anchor(
                if on_card {
                    Anchor::TopLeft
                } else {
                    Anchor::BottomLeft
                },
                move |menu, w, cx| {
                    let Ok(Some(choices)) = owner.update(cx, |this, cx| {
                        let current = match this.app.resolve_skin_model(&path) {
                            Ok(id) => id,
                            Err(error) => {
                                this.report(Err(error));
                                cx.notify();
                                return None;
                            }
                        };
                        Some(Rc::new(ModelChoices {
                            owner: cx.weak_entity(),
                            path: path.clone(),
                            current,
                            ids: this.app.model_ids(),
                        }))
                    }) else {
                        return menu;
                    };
                    choices.menu("", menu, w, cx)
                },
            )
            .into_any_element()
    }

    fn change_gallery_model(&mut self, path: &Path, from: &str, to: &str, cx: &mut Context<Self>) {
        if from == to {
            return;
        }
        let result = self.app.set_gallery_model(path, from, to);
        if result.is_ok() {
            if self.app.skin().is_some_and(|f| f.path == path) {
                self.hidden.clear();
            }
            if let Some(loaded) = self.gallery.loaded.as_mut().filter(|l| l.path == path) {
                loaded.model_id = to.to_owned();
            }
            if self
                .gallery
                .loading_key
                .as_deref()
                .is_some_and(|(loading, _)| loading == path)
            {
                self.gallery.loading_key = None;
            }
        }
        self.report(result);
        self.changed(cx);
    }

    pub(super) fn gallery_preset_picker(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let loaded = self.gallery.loaded.as_ref()?;
        loaded.project.as_ref()?;
        let path = loaded.path.clone();
        let current = self.app.tr("Current skin");
        let label = self.app.tr("Preview preset");
        let tip = loaded
            .preset_name()
            .map_or_else(|| label.clone(), |name| format!("{label} · {name}"));
        let owner = cx.weak_entity();
        let button = Button::new("gallery-preset")
            .small()
            .h(ui_size(chrome::CONTROL))
            .child(self.glyph("project", cx.theme().foreground, chrome::LABEL_ICON))
            .when_some(loaded.preset_name(), |button, name| {
                button.child(
                    div()
                        .min_w_0()
                        .max_w(ui_size(138.))
                        .truncate()
                        .child(name.to_owned()),
                )
            })
            .child(self.glyph("chevron-down", cx.theme().muted_foreground, 12.))
            .max_w_full()
            .accessibility_label(tip.clone())
            .tooltip(tip)
            .dropdown_menu(move |mut menu, _, cx| {
                let Some(editor) = owner.upgrade() else {
                    return menu;
                };
                let Some(preview) = editor
                    .read(cx)
                    .gallery
                    .loaded
                    .as_ref()
                    .filter(|l| l.path == path)
                else {
                    return menu;
                };
                let Some(project) = &preview.project else {
                    return menu;
                };
                let choices = std::iter::once(None)
                    .chain(project.presets.iter().map(|p| Some(p.name.clone())));
                for name in choices {
                    let owner = owner.clone();
                    let path = path.clone();
                    let selected = preview.preset_name() == name.as_deref();
                    let is_current = name.is_none();
                    let title = name.clone().unwrap_or_else(|| current.clone());
                    menu = menu.item(PopupMenuItem::new(title).checked(selected).on_click(
                        move |_, _, cx| {
                            let _ = owner.update(cx, |this, cx| {
                                if let Some(preview) =
                                    this.gallery.loaded.as_mut().filter(|l| l.path == path)
                                {
                                    preview.show_preset(name.as_deref());
                                    this.gallery.invalidate_preview();
                                    cx.notify();
                                }
                            });
                        },
                    ));
                    if is_current {
                        menu = menu.separator();
                    }
                }
                menu.scrollable(true)
            });
        Some(
            div()
                .absolute()
                .top_2()
                .left_2()
                .max_w(relative(0.56))
                .child(button)
                .into_any_element(),
        )
    }
}
