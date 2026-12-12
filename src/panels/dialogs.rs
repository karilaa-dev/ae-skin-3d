use super::*;

impl EditorWindow {
    pub(crate) fn begin_dialog(
        &mut self,
        dialog: FileDialog,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let value = match &dialog {
            FileDialog::Rename(p) | FileDialog::Move { source: p, .. } => Some(entry_name(p)),
            FileDialog::Folder(_) => Some(String::new()),
            FileDialog::Project(request) if request.confirmation().is_none() => {
                Some(request.value.clone())
            }
            _ => None,
        };
        if let FileDialog::Move { parent, .. } | FileDialog::MoveBatch { parent, .. } = &dialog {
            self.panels
                .move_expanded
                .extend(parent.ancestors().map(Path::to_owned));
            self.panels.move_focus.focus(window, cx);
        }
        self.panels.dialog = Some(dialog);
        self.panels.dialog_error.clear();
        if let Some(value) = value {
            self.panels.name.update(cx, |s, cx| {
                s.set_value(value, window, cx);
                s.focus(window, cx);
            });
        }
        cx.notify();
    }

    pub(super) fn close_panels(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.flush_preferences(cx);
        let from_explorer = self.panels.dialog.is_some() && self.app.project().is_none();
        self.panels.show_settings = false;
        self.panels.show_capes = false;
        self.panels.show_download = false;
        self.panels.scene_settings_target = None;
        self.finish_scene_placement();
        self.panels.show_licenses = false;
        self.panels.dialog = None;
        self.panels.move_return = None;
        self.panels.dialog_error.clear();
        if from_explorer {
            self.panels.focus.focus(window, cx);
        } else {
            self.focus.focus(window, cx);
        }
        cx.notify();
    }

    pub(super) fn submit_file_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.panels.dialog.clone() else {
            return;
        };
        let name = self.panels.name.read(cx).value().trim().to_owned();
        let named = |dir: bool, name: String| if dir { name } else { format!("{name}.png") };
        let r = match dialog {
            FileDialog::Project(request) => self.submit_project_prompt(request, name),
            FileDialog::Folder(parent) => self.app.create_folder(&parent, &name).map(|_| {
                self.panels.expanded.insert(parent.clone());
                self.panels.selected = Some(parent.join(name));
            }),
            FileDialog::Rename(path) => self.app.rename(&path, &name).map(|_| {
                let dir = !path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("png"));
                let renamed = path.with_file_name(named(dir, name));
                self.gallery.remap_moved(&path, &renamed);
                self.panels.selected = Some(renamed);
            }),
            FileDialog::Delete(path) => self
                .app
                .delete(&path)
                .map(|_| self.panels.selected = path.parent().map(Path::to_owned)),
            FileDialog::Move { source, parent } => {
                let folder = source.is_dir();
                self.app.move_named(&source, &parent, &name).map(|_| {
                    self.panels.expanded.insert(parent.clone());
                    let moved = parent.join(named(folder, name));
                    self.gallery.remap_moved(&source, &moved);
                    self.panels.selected = Some(moved);
                })
            }
            FileDialog::MoveBatch { sources, parent } => {
                let mut moved_any = None;
                let mut first_error = None;
                for source in &sources {
                    if source == &parent
                        || parent.starts_with(source)
                        || source.parent() == Some(parent.as_path())
                    {
                        continue;
                    }
                    match self.move_entry_auto_suffix(source, &parent) {
                        Ok(dest) => {
                            self.gallery.remap_moved(source, &dest);
                            moved_any = Some(dest);
                        }
                        Err(err) if first_error.is_none() => first_error = Some(err),
                        Err(_) => {}
                    }
                }
                if let Some(last) = moved_any {
                    self.panels.expanded.insert(parent.clone());
                    self.panels.selected = Some(last);
                    self.gallery.checked.clear();
                }
                first_error.map_or(Ok(()), Err)
            }
        };
        match r {
            Ok(()) => {
                self.panels.dialog = None;
                if self.gallery_open || self.app.project().is_some() {
                    self.focus.focus(window, cx);
                } else {
                    self.panels.focus.focus(window, cx);
                }
                self.panels.dialog_error.clear();
                if let Some(sources) = self.panels.move_return.take()
                    && let Some(parent) = self.panels.selected.clone()
                {
                    let next = if sources.len() == 1 {
                        FileDialog::Move {
                            source: sources.into_iter().next().unwrap(),
                            parent,
                        }
                    } else {
                        FileDialog::MoveBatch { sources, parent }
                    };
                    self.begin_dialog(next, window, cx);
                }
            }
            Err(error) => self.panels.dialog_error = format!("{error:#}"),
        }
        self.changed(cx);
    }

    pub(super) fn download_username(&mut self, cx: &mut Context<Self>) {
        if !self.panels.show_download || self.panels.downloading {
            return;
        }
        let name = self.panels.username.read(cx).value().trim().to_owned();
        if name.is_empty() {
            self.panels.dialog_error = "Enter a Minecraft username.".into();
            cx.notify();
            return;
        }
        self.panels.downloading = true;
        self.panels.dialog_error.clear();
        cx.spawn(async move |this, cx| {
            let download = crate::network::download_skin(name.clone()).await;
            let _ = this.update(cx, |this, cx| {
                this.panels.downloading = false;
                let r = download.and_then(|skin| {
                    if this.gallery_open
                        && let Some(dir) = this.gallery.current_folder.clone()
                    {
                        this.app.import_download_into(&name, &dir, skin)
                    } else {
                        this.app.import_download(&name, skin)
                    }
                });
                match r {
                    Ok(()) => {
                        this.panels.show_download = false;
                        this.app.status = format!("Imported {name}");
                    }
                    Err(error) => {
                        this.panels.dialog_error = format!("{error:#}");
                        this.app.status = this.panels.dialog_error.clone();
                    }
                }
                this.changed(cx);
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn panels_overlay(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.panels.modal_open() {
            // Applying a cape or finishing an asynchronous download removes the
            // focused input together with its dialog.
            if self.panels.modal_visible && !self.panels.focus.is_focused(window) {
                self.focus.focus(window, cx);
            }
            self.panels.modal_visible = false;
            return None;
        }
        if !self.panels.modal_visible {
            self.panels.modal_visible = true;
            match &self.panels.dialog {
                Some(FileDialog::Move { .. } | FileDialog::MoveBatch { .. }) => {
                    self.panels.move_focus.focus(window, cx)
                }
                Some(FileDialog::Project(request)) if request.confirmation().is_some() => {
                    self.panels.modal_focus.focus(window, cx)
                }
                Some(FileDialog::Project(_) | FileDialog::Folder(_) | FileDialog::Rename(_)) => {
                    self.panels.name.update(cx, |s, cx| s.focus(window, cx))
                }
                None if self.panels.show_download => {
                    self.panels.username.update(cx, |s, cx| s.focus(window, cx))
                }
                None if self.panels.show_capes => self
                    .panels
                    .cape_search
                    .update(cx, |s, cx| s.focus(window, cx)),
                _ => self.panels.modal_focus.focus(window, cx),
            }
        }
        // A dialog's error shows above its footer, next to the fields it is about.
        let (title, width, body, footer) = if let Some(dialog) = self.panels.dialog.clone() {
            self.file_dialog(dialog, cx)
        } else if self.panels.show_settings {
            ("Settings".into(), 665., self.settings(window, cx), None)
        } else if let Some(id) = self.panels.scene_settings_target.clone() {
            let (body, footer) = self.scene_settings(&id, window, cx);
            (
                format!(
                    "{} · {}",
                    self.app.tr("Scene settings"),
                    self.scene_name(&id)
                ),
                500.,
                body,
                Some(footer),
            )
        } else if self.panels.show_capes {
            let (body, footer) = self.cape_catalog(window, cx);
            ("Official capes".into(), 665., body, Some(footer))
        } else if self.panels.show_download {
            let busy = self.panels.downloading;
            let body = div().flex().flex_col().gap_3().child(
                chrome::field(Input::new(&self.panels.username)).aria_label("Minecraft username"),
            );
            let footer = chrome::dialog_footer().child(self.cancel_button(cx)).child(
                chrome::text_button(
                    "fetch",
                    chrome::Look::Primary,
                    self.app.tr(if busy {
                        "Downloading…"
                    } else {
                        "Download skin"
                    }),
                    busy,
                    cx,
                )
                .on_click(cx.listener(|this, _, _, cx| this.download_username(cx))),
            );
            (
                "Download player skin".into(),
                380.,
                body.into_any_element(),
                Some(footer.into_any_element()),
            )
        } else if self.panels.show_licenses {
            let body = div()
                .id("license-notices")
                .h(ui_size(360.))
                .max_h(relative(0.7))
                .overflow_y_scroll()
                .pr_2()
                .child(concat!(
                    "AE Skin 3D is licensed under GPL-3.0-or-later.\n",
                    "Source: https://github.com/karilaa-dev/ae-skin-3d\n\n",
                    "Minecraft cape artwork belongs to Mojang Studios / Microsoft and its respective creators.\n\n",
                    "Original program assets © Paril & whtdragon. Original splash © DezoLord.\n\n",
                    include_str!("../../assets/CREDITS.txt"),
                    "\n\nLucide and Feather icons\n\n",
                    include_str!("../../assets/icons/LICENSE-LUCIDE"),
                    "\n\n",
                    include_str!("../../LICENSE"),
                ));
            (
                "Licenses and credits".into(),
                620.,
                body.into_any_element(),
                None,
            )
        } else {
            return None;
        };
        let header = self.dialog_header(&title, |this, w, cx| this.close_panels(w, cx), cx);
        let mut panel = crate::ui::chrome::modal_card("library-dialog", cx)
            .track_focus(&self.panels.modal_focus)
            .role(Role::Dialog)
            .aria_label(title)
            .gap_3()
            .w(ui_size(width))
            .max_w(relative(0.93))
            .max_h(relative(0.89))
            .child(header)
            .child(body);
        if !self.panels.dialog_error.is_empty() {
            panel = panel.child(
                div()
                    .text_color(cx.theme().danger)
                    .child(self.panels.dialog_error.clone()),
            );
        }
        if let Some(footer) = footer {
            panel = panel.child(footer);
        }
        Some(
            crate::ui::chrome::modal_scrim("modal-scrim")
                .capture_key_down(cx.listener(|this, event: &KeyDownEvent, w, cx| {
                    if event.keystroke.key == "escape" {
                        this.close_panels(w, cx);
                        cx.stop_propagation();
                    }
                }))
                .child(panel)
                .into_any_element(),
        )
    }

    /// Cancel in every dialog footer closes the dialog without changes, like Esc.
    fn cancel_button(&self, cx: &Context<Self>) -> gpui_kit::base::Button {
        chrome::text_button(
            "cancel-dialog",
            chrome::Look::Outline,
            self.app.tr("Cancel"),
            false,
            cx,
        )
        .on_click(cx.listener(|this, _, w, cx| this.close_panels(w, cx)))
    }

    fn file_dialog(
        &self,
        dialog: FileDialog,
        cx: &mut Context<Self>,
    ) -> (String, f32, AnyElement, Option<AnyElement>) {
        let body = div().flex().flex_col().gap_3().min_h_0();
        let confirm = |look: chrome::Look, label: &str| {
            chrome::text_button("accept-library", look, self.app.tr(label), false, cx)
                .on_click(cx.listener(|this, _, w, cx| this.submit_file_dialog(w, cx)))
        };
        let footer = |look: chrome::Look, label: &str| {
            Some(
                chrome::dialog_footer()
                    .child(self.cancel_button(cx))
                    .child(confirm(look, label))
                    .into_any_element(),
            )
        };
        match dialog {
            FileDialog::Project(request) => {
                let (body, actions) = if let Some(label) = request.confirmation() {
                    (
                        body.child(
                            div()
                                .id("project-details")
                                .max_h(ui_size(200.))
                                .overflow_y_scroll()
                                .child(request.value),
                        ),
                        footer(chrome::Look::Danger, label),
                    )
                } else {
                    (
                        body.child(
                            chrome::field(Input::new(&self.panels.name)).aria_label(request.title),
                        ),
                        footer(chrome::Look::Primary, "Apply"),
                    )
                };
                (
                    self.app.tr(request.title),
                    410.,
                    body.into_any_element(),
                    actions,
                )
            }
            FileDialog::Folder(dir) => (
                "New folder".into(),
                410.,
                body.child(
                    div()
                        .truncate()
                        .text_color(cx.theme().muted_foreground)
                        .child(dir.display().to_string()),
                )
                .child(chrome::field(Input::new(&self.panels.name)).aria_label("Folder name"))
                .into_any_element(),
                footer(chrome::Look::Primary, "Create folder"),
            ),
            FileDialog::Rename(path) => (
                format!("Rename {}", entry_name(&path)),
                410.,
                body.child(chrome::field(Input::new(&self.panels.name)).aria_label("New name"))
                    .into_any_element(),
                footer(chrome::Look::Primary, "Rename"),
            ),
            FileDialog::Delete(path) => {
                let detail = if path.is_dir() {
                    "The folder and its contents will be moved to the trash."
                } else {
                    "The skin and its unsaved edits will be removed from the library."
                };
                (
                    format!("Delete {}?", entry_name(&path)),
                    410.,
                    body.child(self.app.tr(detail)).into_any_element(),
                    footer(chrome::Look::Danger, "Move to trash"),
                )
            }
            FileDialog::Move { source, parent } => {
                self.move_dialog(vec![source], parent, true, confirm, cx)
            }
            FileDialog::MoveBatch { sources, parent } => {
                self.move_dialog(sources, parent, false, confirm, cx)
            }
        }
    }

    fn move_dialog(
        &self,
        sources: Vec<PathBuf>,
        parent: PathBuf,
        allow_rename: bool,
        confirm: impl Fn(chrome::Look, &str) -> gpui_kit::base::Button,
        cx: &Context<Self>,
    ) -> (String, f32, AnyElement, Option<AnyElement>) {
        let body = div().flex().flex_col().gap_3().min_h_0();
        let root = self
            .app
            .library
            .iter()
            .filter(|r| parent.starts_with(r))
            .max_by_key(|p| p.components().count());
        let mut destinations = div()
            .id("move-destinations")
            .role(Role::Tree)
            .aria_label(self.app.tr("Destination folder"))
            .track_focus(&self.panels.move_focus)
            .on_key_down(cx.listener(Self::move_keys))
            .overflow_y_scroll()
            .max_h(ui_size(190.))
            .p(ui_size(4.))
            .border_1()
            .border_color(cx.theme().border)
            .rounded(ui_size(chrome::RADIUS))
            .flex()
            .flex_col();
        for (index, e) in self.destination_rows(&sources).into_iter().enumerate() {
            let p = e.path.clone();
            let srcs = sources.clone();
            let expanded = self.panels.move_expanded.contains(&p);
            let toggle = p.clone();
            let toggle_button = chrome::button(
                ("expand-destination", index),
                chrome::Look::Ghost,
                false,
                false,
                cx,
            )
            .size(ui_size(20.))
            .px_0()
            .accessibility_label(format!(
                "{} {}",
                self.app.tr(if expanded { "Collapse" } else { "Expand" }),
                e.name
            ))
            .child(self.explorer_icon(
                if expanded {
                    "chevron-down"
                } else {
                    "chevron-right"
                },
                cx.theme().muted_foreground,
                12.,
            ))
            .on_click(cx.listener(move |this, _, w, cx| {
                cx.stop_propagation();
                if !this.panels.move_expanded.remove(&toggle) {
                    this.panels.move_expanded.insert(toggle.clone());
                }
                this.panels.move_focus.focus(w, cx);
                cx.notify();
            }));
            destinations = destinations.child(
                chrome::list_row(("destination", index), p == parent, cx)
                    .role(Role::TreeItem)
                    .aria_label(e.name.clone())
                    .gap_1()
                    .pl(ui_size(4. + 12. * e.depth as f32))
                    .child(toggle_button)
                    .child(self.explorer_icon(
                        if expanded { "folder-open" } else { "folder" },
                        cx.theme().foreground,
                        chrome::ICON,
                    ))
                    .child(div().flex_1().min_w_0().truncate().child(e.name.clone()))
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.select_destination(srcs.clone(), p.clone(), allow_rename, w, cx)
                    })),
            );
        }
        let root_label = root.and_then(|r| r.file_name()).unwrap_or_default();
        let destination = root
            .and_then(|r| parent.strip_prefix(r).ok())
            .map(|p| Path::new(root_label).join(p))
            .unwrap_or_else(|| parent.clone());
        let up = parent
            .parent()
            .filter(|_| root.is_some_and(|r| r != &parent))
            .map(Path::to_owned);
        let srcs = sources.clone();
        let path_row = div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                chrome::text_button(
                    "move-up",
                    chrome::Look::Outline,
                    self.app.tr("Up"),
                    up.is_none(),
                    cx,
                )
                .on_click(cx.listener(move |this, _, w, cx| {
                    if let Some(p) = &up {
                        this.select_destination(srcs.clone(), p.clone(), allow_rename, w, cx);
                    }
                })),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(cx.theme().muted_foreground)
                    .child(destination.display().to_string()),
            );
        let new_folder = parent.clone();
        let srcs = sources.clone();
        let footer = chrome::dialog_footer()
            .child(
                chrome::text_button(
                    "move-new-folder",
                    chrome::Look::Outline,
                    self.app.tr("New folder…"),
                    false,
                    cx,
                )
                .on_click(cx.listener(move |this, _, w, cx| {
                    this.panels.move_return = Some(srcs.clone());
                    this.begin_dialog(FileDialog::Folder(new_folder.clone()), w, cx);
                })),
            )
            .child(div().flex_1())
            .child(self.cancel_button(cx))
            .child(confirm(chrome::Look::Primary, "Move here"));
        let title = if allow_rename && sources.len() == 1 {
            format!("Move {}", entry_name(&sources[0]))
        } else {
            format!("Move {} items", sources.len())
        };
        let mut content = body.child(path_row).child(destinations);
        if allow_rename {
            content = content
                .child(chrome::field(Input::new(&self.panels.name)).aria_label("Destination name"));
        }
        (
            title,
            460.,
            content.into_any_element(),
            Some(footer.into_any_element()),
        )
    }

    fn destination_rows(&self, sources: &[PathBuf]) -> Vec<&Entry> {
        self.panels
            .entries
            .iter()
            .filter(|entry| {
                entry.is_dir
                    && !sources.iter().any(|src| entry.path.starts_with(src))
                    && entry
                        .path
                        .ancestors()
                        .skip(1)
                        .take(entry.depth)
                        .all(|ancestor| self.panels.move_expanded.contains(ancestor))
            })
            .collect()
    }

    fn select_destination(
        &mut self,
        sources: Vec<PathBuf>,
        parent: PathBuf,
        allow_rename: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.panels
            .move_expanded
            .extend(parent.ancestors().map(Path::to_owned));
        self.panels.dialog = Some(if allow_rename && sources.len() == 1 {
            FileDialog::Move {
                source: sources.into_iter().next().unwrap(),
                parent,
            }
        } else {
            FileDialog::MoveBatch { sources, parent }
        });
        self.panels.dialog_error.clear();
        self.panels.move_focus.focus(window, cx);
        cx.notify();
    }

    fn move_keys(&mut self, event: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        if !self.panels.move_focus.is_focused(w) {
            return;
        }
        let (sources, parent, allow_rename) = match self.panels.dialog.clone() {
            Some(FileDialog::Move { source, parent }) => (vec![source], parent, true),
            Some(FileDialog::MoveBatch { sources, parent }) => (sources, parent, false),
            _ => return,
        };
        let rows = self.destination_rows(&sources);
        let Some(index) = rows.iter().position(|e| e.path == parent) else {
            return;
        };
        let key = event.keystroke.key.as_str();
        let next = match key {
            "up" => rows.get(index.saturating_sub(1)).map(|e| e.path.clone()),
            "down" => rows.get(index + 1).map(|e| e.path.clone()),
            "left" if self.panels.move_expanded.contains(&parent) => {
                self.panels.move_expanded.remove(&parent);
                None
            }
            "left" => parent
                .parent()
                .filter(|p| rows.iter().any(|e| e.path == *p))
                .map(Path::to_owned),
            "right" if self.panels.move_expanded.contains(&parent) => rows
                .get(index + 1)
                .filter(|e| e.path.parent() == Some(&parent))
                .map(|e| e.path.clone()),
            "right" => {
                self.panels.move_expanded.insert(parent);
                None
            }
            _ => return,
        };
        if let Some(next) = next {
            self.select_destination(sources, next, allow_rename, w, cx);
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn cape_catalog(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (AnyElement, AnyElement) {
        let query = self
            .panels
            .cape_search
            .read(cx)
            .value()
            .trim()
            .to_lowercase();
        let mut grid = div()
            .id("cape-gallery")
            .role(Role::ListBox)
            .aria_label(self.app.tr("Official capes"))
            // The cards share the dialog's width evenly, with the scrollbar gutter
            // that every scrolling dialog body keeps.
            .grid()
            .grid_cols(5)
            .gap_2()
            .pr_2()
            .overflow_y_scroll()
            .h((window.viewport_size().height * 0.5)
                .min(ui_size(380.).to_pixels(window.rem_size())))
            .min_h_0()
            .content_start();
        let mut count = 0;
        for (index, cape) in mcskin_library::OFFICIAL_CAPES
            .iter()
            .enumerate()
            .filter(|(_, c)| c.name.to_lowercase().contains(&query))
        {
            count += 1;
            let active = self.panels.selected_cape == Some(index);
            let thumb = window
                .use_asset::<Thumbnail>(&Thumbnail::Cape(index), cx)
                .flatten();
            let theme = cx.theme();
            let hover = chrome::hover_fill(theme);
            let ring = theme.ring;
            grid = grid.child(
                div()
                    .id(("official-cape", index))
                    .role(Role::ListBoxOption)
                    .aria_label(cape.name)
                    .aria_selected(active)
                    .cursor_pointer()
                    .rounded(ui_size(chrome::RADIUS))
                    .border_1()
                    .border_color(if active { theme.primary } else { theme.border })
                    .bg(if active {
                        chrome::pressed_fill(theme)
                    } else {
                        theme.background
                    })
                    .when(!active, |card| card.hover(move |s| s.bg(hover)))
                    .focus_visible(move |s| s.shadow(chrome::focus_ring(ring)))
                    .w_full()
                    .h(ui_size(112.))
                    .p_1()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_1()
                    .child(
                        div()
                            .w(ui_size(36.))
                            .h(ui_size(57.))
                            .when_some(thumb, |s, thumb| s.child(img(thumb).size_full())),
                    )
                    .child(
                        div()
                            .text_size(ui_size(chrome::SMALL_TEXT))
                            .text_center()
                            .when(active, |name| name.font_weight(FontWeight::MEDIUM))
                            .child(cape.name),
                    )
                    .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                        this.panels.selected_cape = Some(index);
                        if event.click_count() == 2 {
                            this.apply_cape(index, cx);
                        } else {
                            cx.notify();
                        }
                    })),
            );
        }
        let selected = self.panels.selected_cape.filter(|i| {
            mcskin_library::OFFICIAL_CAPES[*i]
                .name
                .to_lowercase()
                .contains(&query)
        });
        let footer = chrome::dialog_footer()
            .child(
                div()
                    .flex_1()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!(
                        "{count} / {} capes",
                        mcskin_library::OFFICIAL_CAPES.len()
                    )),
            )
            .child(self.cancel_button(cx))
            .child(
                chrome::text_button(
                    "use-cape",
                    chrome::Look::Primary,
                    self.app.tr("Use cape"),
                    selected.is_none(),
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(index) = selected {
                        this.apply_cape(index, cx);
                    }
                })),
            );
        let body = div()
            .flex()
            .flex_col()
            .min_h_0()
            .gap_3()
            .child(
                chrome::search_field(Input::new(&self.panels.cape_search), cx)
                    .aria_label("Search official capes"),
            )
            .child(grid);
        (body.into_any_element(), footer.into_any_element())
    }

    fn apply_cape(&mut self, index: usize, cx: &mut Context<Self>) {
        match self.app.use_official_cape(index) {
            Ok(()) => {
                self.panels.show_capes = false;
                self.panels.dialog_error.clear();
            }
            Err(e) => self.panels.dialog_error = format!("{e:#}"),
        }
        self.changed(cx);
    }
}

fn entry_name(p: &Path) -> String {
    (if p.is_dir() {
        p.file_name()
    } else {
        p.file_stem()
    })
    .unwrap_or_default()
    .to_string_lossy()
    .into_owned()
}
