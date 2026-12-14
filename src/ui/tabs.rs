use super::*;
use crate::session::CloseTabs;
use gpui_kit::component::menu::{ContextMenuExt, PopupMenu, PopupMenuItem};
use mcskin_editor::DocId;

impl EditorWindow {
    pub(super) fn tab_bar(&mut self, floating: bool, cx: &mut Context<Self>) -> AnyElement {
        let ids = self.app.tab_ids();
        let active = ids
            .iter()
            .copied()
            .enumerate()
            .find(|(_, id)| Some(*id) == self.app.active)
            .map(|(index, id)| (id, index));
        if active != self.revealed_tab {
            if let Some((_, index)) = active {
                self.tab_scroll.scroll_to_item(index);
            }
            self.revealed_tab = active;
        }
        let theme = cx.theme();
        let mut tabs = div()
            .id("document-tabs")
            .role(Role::TabList)
            .aria_label(self.app.tr("Skin tabs"))
            .flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_x_scroll()
            .track_scroll(&self.tab_scroll);
        for id in ids {
            let doc = &self.app.documents[&id];
            let preview = self.app.preview_tab() == Some(id);
            let selected = self.app.active == Some(id);
            let dirty = self.app.dirty(id);
            let name = doc.path.file_name().unwrap_or_default().to_string_lossy();
            let mut description = name.to_string();
            for (show, state) in [
                (doc.pinned, "pinned"),
                (preview, "preview"),
                (dirty, "unsaved changes"),
            ] {
                if show {
                    description.push_str(", ");
                    description.push_str(&self.app.tr(state));
                }
            }
            let group = SharedString::from(format!("document-tab-{id}"));
            // An unsaved tab shows a dot that turns into its close button on hover.
            let close = div()
                .id(("close-tab", id))
                .relative()
                .size(ui_size(18.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_sm()
                .cursor_pointer()
                .aria_label(self.app.tr("Close tab"))
                .hover(|button| button.bg(theme.muted))
                .child(
                    div()
                        .flex()
                        .when(dirty, |icon| {
                            icon.invisible()
                                .group_hover(group.clone(), |icon| icon.visible())
                        })
                        .child(crate::assets::icon(
                            "x",
                            self.app.settings.icons,
                            theme.muted_foreground,
                            12.,
                        )),
                )
                .when(dirty, |close| {
                    close.child(
                        div()
                            .absolute()
                            .size(ui_size(7.))
                            .rounded_full()
                            .bg(if selected {
                                theme.foreground
                            } else {
                                theme.muted_foreground
                            })
                            .group_hover(group.clone(), |dot| dot.invisible()),
                    )
                })
                .on_click(cx.listener(move |this, _, w, cx| {
                    cx.stop_propagation();
                    this.close_tabs(id, CloseTabs::This, w, cx);
                }));
            tabs = tabs.child(
                div()
                    .id(("tab", id))
                    .role(Role::Tab)
                    .aria_selected(selected)
                    .focusable()
                    .tab_stop(true)
                    .focus_visible(|tab| tab.bg(theme.muted))
                    .group(group)
                    .relative()
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_shrink_0()
                    .h_full()
                    .cursor_pointer()
                    .pl_3()
                    .pr_2()
                    .border_r_1()
                    .border_color(theme.border)
                    .text_color(if selected {
                        theme.foreground
                    } else {
                        theme.muted_foreground
                    })
                    .when(selected, |tab| {
                        tab.bg(theme.background)
                            .font_weight(FontWeight::MEDIUM)
                            .child(
                                div()
                                    .absolute()
                                    .left_0()
                                    .right_0()
                                    .bottom_0()
                                    .h(px(2.))
                                    .bg(theme.primary),
                            )
                    })
                    .when(!selected, |tab| {
                        tab.hover(|tab| tab.bg(chrome::hover_fill(theme)))
                    })
                    .aria_label(description)
                    .tooltip(chrome::tip(doc.path.display().to_string().into()))
                    .when(
                        self.app
                            .editor
                            .document(id)
                            .is_some_and(|d| d.project().is_some()),
                        |tab| {
                            let dest = doc.path.clone();
                            let target = dest.clone();
                            let bg = theme.drop_target;
                            let icon = crate::panels::Thumbnail::open_icon(&doc.path, cx)
                                .map(|thumb| {
                                    img(thumb)
                                        .size(ui_size(16.))
                                        .flex_shrink_0()
                                        .bg(theme.muted)
                                        .into_any_element()
                                })
                                .unwrap_or_else(|| self.glyph("project", theme.primary, 14.));
                            tab.child(icon)
                                .drag_over::<ExternalPaths>(move |s, _, _, _| s.bg(bg))
                                .drag_over::<crate::panels::DraggedPath>(move |s, _, _, _| s.bg(bg))
                                .on_drop(cx.listener(move |this, files: &ExternalPaths, _, cx| {
                                    this.drop_project_images(&dest, files.paths(), false, cx)
                                }))
                                .on_drop(cx.listener(
                                    move |this, file: &crate::panels::DraggedPath, _, cx| {
                                        this.drop_project_images(
                                            &target,
                                            std::slice::from_ref(&file.path),
                                            false,
                                            cx,
                                        )
                                    },
                                ))
                        },
                    )
                    .when(doc.pinned, |tab| {
                        tab.child(
                            svg()
                                .path("icons/pin.svg")
                                .size(ui_size(13.))
                                .text_color(theme.muted_foreground),
                        )
                    })
                    .child(
                        div()
                            .max_w(ui_size(200.))
                            .truncate()
                            .when(preview, |name| name.italic())
                            .child(name.into_owned()),
                    )
                    .child(close)
                    .on_click(cx.listener(move |this, event: &ClickEvent, w, cx| {
                        if event.click_count() >= 2 {
                            this.app.keep_tab(id);
                        }
                        let r = this.app.activate(id);
                        this.report(r);
                        this.focus.focus(w, cx);
                        this.changed(cx);
                    }))
                    .context_menu(self.tab_menu(id, cx)),
            );
        }
        div()
            .flex()
            .items_center()
            .w_full()
            .flex_shrink_0()
            .h(ui_size(36.))
            .border_b_1()
            .border_color(theme.border)
            .bg(theme.background)
            .child(tabs)
            .when(floating, |bar| {
                bar.child(
                    div()
                        .flex_shrink_0()
                        .px_2()
                        .child(self.document_actions(cx)),
                )
            })
            .into_any_element()
    }

    fn tab_menu(
        &self,
        id: DocId,
        cx: &Context<Self>,
    ) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + use<> {
        let owner = cx.weak_entity();
        move |mut menu, _, cx| {
            let Some(editor) = owner.upgrade() else {
                return menu;
            };
            let session = &editor.read(cx).app;
            let Some(doc) = session.documents.get(&id) else {
                return menu;
            };
            if session
                .editor
                .document(id)
                .is_some_and(|d| d.project().is_none())
            {
                let owner = owner.clone();
                let path = doc.path.clone();
                menu = menu
                    .item(
                        PopupMenuItem::new(session.tr("Create project from skin")).on_click(
                            move |_, w, cx| {
                                let _ = owner.update(cx, |this, cx| {
                                    let result = this.app.create_project(&path);
                                    this.report(result);
                                    this.focus.focus(w, cx);
                                    this.changed(cx);
                                });
                            },
                        ),
                    )
                    .separator();
            }
            for (label, action) in [
                ("Close", CloseTabs::This),
                ("Close Others", CloseTabs::Others),
                ("Close to the Right", CloseTabs::ToRight),
                ("Close Saved", CloseTabs::Saved),
                ("Close All", CloseTabs::All),
            ] {
                let owner = owner.clone();
                menu = menu.item(
                    PopupMenuItem::new(session.tr(label))
                        .disabled(session.tabs_to_close(id, action).is_empty())
                        .on_click(move |_, w, cx| {
                            let _ = owner.update(cx, |this, cx| this.close_tabs(id, action, w, cx));
                        }),
                );
            }
            let session_item = |label, apply: fn(&mut crate::session::Session, DocId)| {
                let owner = owner.clone();
                PopupMenuItem::new(session.tr(label)).on_click(move |_, _, cx| {
                    let _ = owner.update(cx, |this, cx| {
                        apply(&mut this.app, id);
                        cx.notify();
                    });
                })
            };
            menu = menu.separator();
            if session.preview_tab() == Some(id) {
                menu = menu.item(session_item("Keep Open", crate::session::Session::keep_tab));
            }
            menu.item(session_item(
                if doc.pinned { "Unpin Tab" } else { "Pin Tab" },
                crate::session::Session::toggle_pin,
            ))
        }
    }

    fn close_tabs(
        &mut self,
        tab: DocId,
        action: CloseTabs,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.app.editor.end();
        let ids = self.app.tabs_to_close(tab, action);
        let dirty: Vec<_> = ids
            .iter()
            .filter(|&&id| self.app.dirty(id))
            .copied()
            .collect();
        if dirty.is_empty() {
            let result = self.app.close_documents(&ids);
            self.report(result);
            self.changed(cx);
            return;
        }
        let files = dirty
            .iter()
            .map(|id| self.app.documents[id].path.display().to_string())
            .collect::<Vec<_>>()
            .join("\n");
        let prompt = if dirty.len() == 1 {
            "Save changes before closing this skin?"
        } else {
            "Save changes before closing these skins?"
        };
        let reply = w.prompt(
            PromptLevel::Warning,
            prompt,
            Some(&files),
            &["Save", "Discard", "Cancel"],
            cx,
        );
        cx.spawn_in(w, async move |this, cx| {
            let choice = reply.await.unwrap_or(2);
            let _ = this.update(cx, |this, cx| {
                let result = match choice {
                    0 => dirty
                        .iter()
                        .try_for_each(|&id| this.app.save_document(id))
                        .and_then(|_| this.app.close_documents(&ids)),
                    1 => this.app.close_documents(&ids),
                    _ => Ok(()),
                };
                this.report(result);
                this.changed(cx);
            });
        })
        .detach();
    }
}
