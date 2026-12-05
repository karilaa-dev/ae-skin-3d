//! Edit the fork's UTF-16 language catalogs alongside the skin workspace.
use crate::language::{Strings, catalog, english, save_catalog};
use anyhow::{Context as _, Result, ensure};
use gpui_kit::component::{
    ActiveTheme, Sizable,
    button::{Button, ButtonVariants},
    input::{Input, InputEvent, InputState},
};
use gpui_kit::{prelude::*, *};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

#[derive(Default)]
struct Catalogs(Vec<WeakEntity<CatalogWindow>>);
impl Global for Catalogs {}

fn dirty_catalog(cx: &App) -> Option<WeakEntity<CatalogWindow>> {
    cx.try_global::<Catalogs>()?
        .0
        .iter()
        .find(|catalog| catalog.read_with(cx, |this, _| this.dirty).unwrap_or(false))
        .cloned()
}

pub(crate) fn has_unsaved(cx: &App) -> bool {
    dirty_catalog(cx).is_some()
}

/// Save dirty catalogs for Quit or Update and restart. Canceling a picker keeps the app open.
pub(crate) fn save_all(cx: &App) -> Task<Result<bool>> {
    cx.spawn(async move |cx| {
        while let Some(catalog) = cx.update(|cx| dirty_catalog(cx)) {
            let (path, confirming) =
                catalog.read_with(cx, |this, _| (this.path.clone(), this.confirming))?;
            ensure!(!confirming, "Finish the open language catalog dialog first");
            let path = if let Some(path) = path {
                path
            } else {
                let picker = catalog.update_in(cx, |this, w, cx| {
                    w.activate_window();
                    this.confirming = true;
                    cx.prompt_for_new_path(Path::new("."), Some("Translation.lang"))
                })?;
                let response = picker.await;
                if catalog
                    .update(cx, |this, _| this.confirming = false)
                    .is_err()
                {
                    continue;
                }
                let Some(selected) = response.context("Language catalog picker closed")?? else {
                    return Ok(false);
                };
                selected
            };
            // Use the latest edited strings, including changes made before a picker closed.
            catalog.update(cx, |this, cx| {
                let result = this.persist(path);
                cx.notify();
                result
            })??;
        }
        Ok(true)
    })
}

#[cfg(target_os = "macos")]
pub(crate) fn close_catalog(view: AnyView, w: &mut Window, cx: &mut App) -> bool {
    let Ok(catalog) = view.downcast::<CatalogWindow>() else {
        return false;
    };
    catalog.update(cx, |this, cx| this.request(Change::Close, w, cx));
    true
}

pub(crate) fn open(cx: &mut App) -> Result<()> {
    let base = english()?;
    let options = WindowOptions {
        titlebar: Some(TitlebarOptions {
            title: Some("AE Skin 3D Language Editor".into()),
            ..Default::default()
        }),
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(740.), px(600.)),
            cx,
        ))),
        ..crate::assets::window_options()
    };
    let (_, view) = gpui_kit::open_window(options, cx, move |w, cx| {
        cx.new(|cx| CatalogWindow::new(base, w, cx))
    })?;
    let views = &mut cx.default_global::<Catalogs>().0;
    views.retain(|view| view.upgrade().is_some());
    views.push(view.downgrade());
    Ok(())
}

struct CatalogWindow {
    base: Strings,
    values: Strings,
    selected: String,
    search: Entity<InputState>,
    edit: Entity<InputState>,
    path: Option<PathBuf>,
    dirty: bool,
    confirming: bool,
    status: String,
    last_title: String,
}

#[derive(Clone, Copy)]
enum Change {
    New,
    Open,
    Close,
}

impl CatalogWindow {
    fn new(base: Strings, w: &mut Window, cx: &mut Context<Self>) -> Self {
        let value = base["#Name"].clone();
        let edit = cx.new(|cx| InputState::new(w, cx).default_value(value));
        let search = cx.new(|cx| InputState::new(w, cx).placeholder("Find key or text…"));
        cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify()
            }
        })
        .detach();
        cx.subscribe(&edit, |this, field, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let text = field.read(cx).value().to_string();
                if this.values.get(&this.selected) != Some(&text) {
                    this.values.insert(this.selected.clone(), text);
                    this.dirty = true;
                    cx.notify();
                }
            }
        })
        .detach();
        let weak = cx.weak_entity();
        w.on_window_should_close(cx, move |w, cx| {
            weak.update(cx, |this, cx| {
                if this.dirty {
                    this.request(Change::Close, w, cx);
                    false
                } else {
                    true
                }
            })
            .unwrap_or(true)
        });
        Self {
            values: base.clone(),
            base,
            selected: "#Name".into(),
            edit,
            search,
            path: None,
            dirty: false,
            confirming: false,
            status: String::new(),
            last_title: String::new(),
        }
    }

    fn select(&mut self, key: String, w: &mut Window, cx: &mut Context<Self>) {
        let value = self.values.get(&key).cloned().unwrap_or_default();
        self.selected = key;
        self.edit.update(cx, |s, cx| s.set_value(value, w, cx));
        cx.notify();
    }

    fn request(&mut self, change: Change, w: &mut Window, cx: &mut Context<Self>) {
        if !self.dirty {
            self.change(change, w, cx);
            return;
        }
        if self.confirming {
            return;
        }
        self.confirming = true;
        let answer = w.prompt(
            PromptLevel::Warning,
            "Save changes to this language catalog?",
            None,
            &["Save", "Discard", "Cancel"],
            cx,
        );
        cx.spawn_in(w, async move |this, cx| {
            let response = answer.await.unwrap_or(2);
            let _ = this.update_in(cx, |this, w, cx| {
                this.confirming = false;
                match response {
                    0 => this.save(false, Some(change), w, cx),
                    1 => this.change(change, w, cx),
                    _ => {}
                }
            });
        })
        .detach();
    }

    fn change(&mut self, change: Change, w: &mut Window, cx: &mut Context<Self>) {
        match change {
            Change::Close => w.remove_window(),
            Change::New => {
                self.values = self.base.clone();
                self.path = None;
                self.values.insert("#Name".into(), "New language".into());
                self.dirty = true;
                self.select("#Name".into(), w, cx);
            }
            Change::Open => {
                let paths = cx.prompt_for_paths(PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: Some("Open language catalog".into()),
                });
                cx.spawn_in(w, async move |this, cx| {
                    let read: Result<_> = async {
                        let Some(path) = paths.await??.and_then(|p| p.into_iter().next()) else {
                            return Ok(None);
                        };
                        let contents = catalog(&fs::read(&path)?)?;
                        Ok(Some((path, contents)))
                    }
                    .await;
                    let _ = this.update_in(cx, |this, w, cx| match read {
                        Ok(Some((path, contents))) => {
                            this.values = contents;
                            this.path = Some(path);
                            this.dirty = false;
                            this.status.clear();
                            this.select("#Name".into(), w, cx);
                        }
                        Err(e) => {
                            this.status = format!("{e:#}");
                            cx.notify();
                        }
                        _ => {}
                    });
                })
                .detach();
            }
        }
    }

    fn persist(&mut self, path: PathBuf) -> Result<()> {
        save_catalog(&path, &self.values)?;
        self.dirty = false;
        self.status = format!("Saved {}", path.display());
        self.path = Some(path);
        Ok(())
    }

    fn write(
        &mut self,
        path: PathBuf,
        then: Option<Change>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.persist(path) {
            Ok(()) => {
                if let Some(change) = then {
                    self.change(change, w, cx);
                }
            }
            Err(error) => self.status = format!("{error:#}"),
        }
        cx.notify();
    }

    fn save(
        &mut self,
        save_as: bool,
        then: Option<Change>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.confirming {
            return;
        }
        if let Some(path) = self.path.clone().filter(|_| !save_as) {
            self.write(path, then, w, cx);
            return;
        }
        let parent = self
            .path
            .as_deref()
            .and_then(Path::parent)
            .unwrap_or(Path::new("."));
        self.confirming = true;
        let path = cx.prompt_for_new_path(parent, Some("Translation.lang"));
        cx.spawn_in(w, async move |this, cx| {
            let selection: Result<_> = path.await.map_err(anyhow::Error::from).and_then(|r| r);
            let _ = this.update_in(cx, |this, w, cx| {
                this.confirming = false;
                match selection {
                    Ok(Some(path)) => this.write(path, then, w, cx),
                    Err(e) => {
                        this.status = format!("{e:#}");
                        cx.notify();
                    }
                    _ => {}
                }
            });
        })
        .detach();
    }
}

impl Render for CatalogWindow {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let name = self
            .path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy())
            .unwrap_or("New language".into());
        let title = format!(
            "{name}{} — AE Skin 3D Language Editor",
            if self.dirty { " *" } else { "" }
        );
        if self.last_title != title {
            w.set_window_title(&title);
            self.last_title = title;
        }
        let query = self.search.read(cx).value().to_lowercase();
        let keys: BTreeSet<_> = self
            .base
            .keys()
            .chain(self.values.keys())
            .cloned()
            .collect();
        let mut rows = div()
            .id("catalog-keys")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .border_1()
            .border_color(cx.theme().border);
        for (i, key) in keys.into_iter().enumerate() {
            let value = self
                .values
                .get(&key)
                .map(String::as_str)
                .unwrap_or_default();
            let english = self.base.get(&key).map(String::as_str).unwrap_or_default();
            if !query.is_empty()
                && ![key.as_str(), value, english]
                    .iter()
                    .any(|s| s.to_lowercase().contains(&query))
            {
                continue;
            }
            let selected = key == self.selected;
            rows = rows.child(
                div()
                    .id(("catalog-key", i))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .cursor_pointer()
                    .when(selected, |s| {
                        s.bg(cx.theme().accent)
                            .text_color(cx.theme().accent_foreground)
                    })
                    .child(div().w(relative(0.44)).truncate().child(key.clone()))
                    .child(div().flex_1().truncate().child(value.to_owned()))
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.select(key.clone(), w, cx);
                        this.edit.update(cx, |s, cx| s.focus(w, cx));
                    })),
            );
        }
        let btn = |id: &'static str,
                   label: &'static str,
                   f: fn(&mut Self, &mut Window, &mut Context<Self>)| {
            Button::new(id)
                .small()
                .label(label)
                .on_click(cx.listener(move |this, _, w, cx| f(this, w, cx)))
        };
        let toolbar = div()
            .flex()
            .gap_2()
            .items_center()
            .child(btn("catalog-new", "New", |t, w, cx| {
                t.request(Change::New, w, cx)
            }))
            .child(btn("catalog-open", "Open…", |t, w, cx| {
                t.request(Change::Open, w, cx)
            }))
            .child(
                btn("catalog-save", "Save", |t, w, cx| {
                    t.save(false, None, w, cx)
                })
                .primary(),
            )
            .child(btn("catalog-save-as", "Save as…", |t, w, cx| {
                t.save(true, None, w, cx)
            }));
        div()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .text_sm()
            .flex()
            .flex_col()
            .p_3()
            .gap_2()
            .child(toolbar)
            .child(crate::ui::chrome::field(Input::new(&self.search)))
            .child(rows)
            .child(self.selected.clone())
            .child(
                div()
                    .text_color(cx.theme().muted_foreground)
                    .child(self.base.get(&self.selected).cloned().unwrap_or_default()),
            )
            .child(crate::ui::chrome::field(Input::new(&self.edit)))
            .child(self.status.clone())
    }
}
