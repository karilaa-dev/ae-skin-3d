use super::{dialog_options, errors};
use crate::session::SessionSetup;
use anyhow::Result;
use gpui_kit::component::{
    ActiveTheme, Disableable,
    button::{Button, ButtonVariants},
};
use gpui_kit::{prelude::*, *};
use mcskin_storage::{AppPaths, EditorLayout};
use std::path::PathBuf;

pub(super) async fn configure(
    cx: &mut AsyncApp,
) -> Result<(SessionSetup, Option<AnyWindowHandle>)> {
    let setup = cx
        .background_spawn(async { errors::guard(|| SessionSetup::read(AppPaths::discover()?)) })
        .await?;
    if !setup.needs_library() {
        return Ok((setup, None));
    }

    let (chosen, selections) = async_channel::bounded(1);
    let (window, form) = cx.update(|cx| {
        let opened = gpui_kit::open_window(dialog_options(cx), cx, |w, cx| {
            w.set_window_title("Choose skin folders");
            cx.new(|cx| {
                let focus = cx.focus_handle();
                focus.focus(w, cx);
                FolderPrompt {
                    chosen,
                    focus,
                    folders: Vec::new(),
                    page: SetupPage::Folders,
                    layout: EditorLayout::default(),
                    busy: false,
                    error: None,
                }
            })
        })?;
        cx.activate(true);
        anyhow::Ok(opened)
    })?;
    loop {
        let (folders, layout) = selections.recv().await?;
        let paths = setup.paths.clone();
        match cx
            .background_spawn(async move {
                errors::guard(|| SessionSetup::choose(paths, &folders, layout))
            })
            .await
        {
            Ok(ready) => return Ok((ready, Some(window))),
            // Folder errors are fixed on the first page, so return there to show them.
            Err(error) => form.update(cx, |form, cx| {
                form.error = Some(format!("{error:#}"));
                form.page = SetupPage::Folders;
                form.busy = false;
                cx.notify();
            }),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum SetupPage {
    Folders,
    Layout,
}

struct FolderPrompt {
    chosen: async_channel::Sender<(Vec<PathBuf>, EditorLayout)>,
    focus: FocusHandle,
    folders: Vec<PathBuf>,
    page: SetupPage,
    layout: EditorLayout,
    busy: bool,
    error: Option<String>,
}

impl FolderPrompt {
    fn pick_folders(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.error = None;
        cx.notify();
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: true,
            prompt: Some("Add folders".into()),
        });
        cx.spawn(async move |this, cx| {
            let result: Result<Option<Vec<PathBuf>>> = async { Ok(picked.await??) }.await;
            let _ = this.update(cx, |form, cx| {
                match result {
                    Ok(paths) => {
                        for path in paths.into_iter().flatten() {
                            if !form.folders.contains(&path) {
                                form.folders.push(path);
                            }
                        }
                    }
                    Err(error) => {
                        form.error = Some(format!("Could not open the folder picker: {error:#}"));
                    }
                }
                form.busy = false;
                cx.notify();
            });
        })
        .detach();
    }

    fn open_library(&mut self, cx: &mut Context<Self>) {
        if !self.busy && !self.folders.is_empty() {
            self.busy = true;
            self.error = None;
            let _ = self.chosen.try_send((self.folders.clone(), self.layout));
            cx.notify();
        }
    }
}

impl Render for FolderPrompt {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (title, body) = match self.page {
            SetupPage::Folders => ("Choose skin folders", self.folders_page(cx)),
            SetupPage::Layout => ("Choose a layout", self.layout_page(cx)),
        };
        w.set_window_title(title);
        div()
            .size_full()
            .p_6()
            .flex()
            .flex_col()
            .gap_3()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .key_context("Startup")
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .justify_between()
                    .child(div().text_xl().child(title))
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(match self.page {
                                SetupPage::Folders => "Step 1 of 2",
                                SetupPage::Layout => "Step 2 of 2",
                            }),
                    ),
            )
            .child(body)
            .into_any_element()
    }
}

impl FolderPrompt {
    fn folders_page(&self, cx: &mut Context<Self>) -> Div {
        let rows = div()
            .id("selected-library-folders")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .children(self.folders.iter().enumerate().map(|(index, path)| {
                let folder = path.clone();
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(path.display().to_string()))
                    .child(
                        Button::new(("remove-library-folder", index))
                            .ghost()
                            .label("Remove")
                            .disabled(self.busy)
                            .on_click(cx.listener(move |form, _, _, cx| {
                                form.folders.retain(|path| path != &folder);
                                form.error = None;
                                cx.notify();
                            })),
                    )
            }));
        let buttons = div()
            .flex()
            .gap_2()
            .child(
                Button::new("choose-skin-folders")
                    .when(self.folders.is_empty(), |button| button.primary())
                    .label("Add folders…")
                    .track_focus(&self.focus)
                    .disabled(self.busy)
                    .on_click(cx.listener(|s, _, _, cx| s.pick_folders(cx))),
            )
            .child(div().flex_1())
            .child(
                Button::new("quit-library-setup")
                    .label("Quit")
                    .on_click(|_, w, _| w.remove_window()),
            )
            .child(
                Button::new("setup-next")
                    .when(!self.folders.is_empty(), |button| button.primary())
                    // Next and Open editor share a position and width across both pages.
                    .min_w(rems(6.))
                    .label("Next")
                    .disabled(self.busy || self.folders.is_empty())
                    .on_click(cx.listener(|form, _, _, cx| {
                        form.page = SetupPage::Layout;
                        form.error = None;
                        cx.notify();
                    })),
            );
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap_3()
            .child("Add the folders where you keep your Minecraft skins. Empty folders work too.")
            .child(rows)
            .when_some(self.error.clone(), |view, error| {
                view.child(div().text_color(cx.theme().danger).child(error))
            })
            .child(buttons)
    }

    fn layout_page(&self, cx: &mut Context<Self>) -> Div {
        let mut cards = div().flex().items_start().gap_3();
        for (layout, name, about) in [
            (
                EditorLayout::Toolbars,
                "Toolbars",
                "Tools and their settings in two bars above the canvas.",
            ),
            (
                EditorLayout::Floating,
                "Floating canvas",
                "Tools float over the canvas, near where you paint.",
            ),
        ] {
            let selected = self.layout == layout;
            let theme = cx.theme();
            let ring = theme.ring;
            cards = cards.child(
                // A headless button, so the card takes focus and answers Enter and Space.
                gpui_kit::base::Button::new(name)
                    .role(Role::RadioButton)
                    .accessibility_label(name)
                    .aria_toggled(if selected {
                        Toggled::True
                    } else {
                        Toggled::False
                    })
                    .flex_1()
                    .min_w_0()
                    .flex_col()
                    .items_stretch()
                    .justify_start()
                    // The headless button sets a tight line height for one-line labels.
                    .line_height(phi())
                    .gap_2()
                    .p_2()
                    .rounded_lg()
                    .border_2()
                    .border_color(if selected {
                        theme.primary
                    } else {
                        theme.border
                    })
                    .cursor_pointer()
                    .when(!selected, |card| card.hover(|card| card.bg(theme.muted)))
                    // The ring sits inside the 2px border, which keeps showing the selection.
                    .focus_visible(move |card| card.shadow(crate::ui::chrome::focus_band(ring, 4.)))
                    .child(layout_preview(layout, cx))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(name))
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child(about),
                    )
                    .on_click(cx.listener(move |form, _, _, cx| {
                        form.layout = layout;
                        cx.notify();
                    })),
            );
        }
        let buttons = div()
            .flex()
            .gap_2()
            .child(
                Button::new("setup-back")
                    .label("Back")
                    .disabled(self.busy)
                    .on_click(cx.listener(|form, _, _, cx| {
                        form.page = SetupPage::Folders;
                        cx.notify();
                    })),
            )
            .child(div().flex_1())
            .child(
                Button::new("open-library")
                    .primary()
                    .min_w(rems(6.))
                    .label("Open editor")
                    .disabled(self.busy)
                    .on_click(cx.listener(|s, _, _, cx| s.open_library(cx))),
            );
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap_3()
            .child(
                div()
                    .text_color(cx.theme().muted_foreground)
                    .child("You can switch later in Settings → Appearance."),
            )
            // The cards give way before the buttons, which stay where Next was on the
            // first page in the fixed-size setup window.
            .child(cards.min_h_0().overflow_hidden())
            .child(div().flex_1())
            .child(buttons)
    }
}

/// A miniature editor window showing where each layout puts its bars.
fn layout_preview(layout: EditorLayout, cx: &App) -> Div {
    let theme = cx.theme();
    let (line, panel, ink) = (theme.border, theme.muted, theme.muted_foreground);
    let sky = rgb(0x87ceeb);
    let bar = |h: f32| {
        div()
            .h(px(h))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(2.))
            .px(px(4.))
            .border_b_1()
            .border_color(line)
    };
    let dots = |n: usize, size: f32| {
        div()
            .flex()
            .gap(px(2.))
            .children((0..n).map(move |_| div().size(px(size)).rounded(px(1.)).bg(ink)))
    };
    let pill = || {
        div()
            .flex()
            .items_center()
            .gap(px(2.))
            .p(px(2.))
            .rounded(px(3.))
            .bg(theme.background)
            .border_1()
            .border_color(line)
    };
    let sidebar = div()
        .w(px(46.))
        .flex_shrink_0()
        .border_r_1()
        .border_color(line)
        .flex()
        .flex_col()
        .gap(px(3.))
        .p(px(4.))
        .children((0..5).map(|i| {
            div()
                .h(px(3.))
                .w(relative(if i % 2 == 0 { 0.8 } else { 0.6 }))
                .rounded(px(1.))
                .bg(line)
        }))
        .child(div().flex_1())
        .child(div().h(px(26.)).rounded(px(2.)).bg(line));
    let mut main = div().flex_1().min_w_0().flex().flex_col();
    match layout {
        EditorLayout::Toolbars => {
            main = main
                .child(bar(8.))
                .child(
                    bar(11.)
                        .child(dots(9, 5.))
                        .child(div().flex_1())
                        .child(dots(4, 5.)),
                )
                .child(
                    bar(10.)
                        .child(dots(3, 4.))
                        .child(div().flex_1())
                        .child(dots(2, 4.)),
                )
                .child(
                    div().flex_1().relative().bg(sky).child(
                        pill()
                            .absolute()
                            .bottom(px(4.))
                            .right(px(4.))
                            .child(dots(2, 4.)),
                    ),
                );
        }
        EditorLayout::Floating => {
            let centered = |pill: Div| {
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .flex()
                    .justify_center()
                    .child(pill)
            };
            main = main.bg(panel).child(bar(8.).bg(theme.background)).child(
                div()
                    .flex_1()
                    .relative()
                    .m(px(3.))
                    .rounded(px(4.))
                    .bg(sky)
                    .child(
                        pill()
                            .absolute()
                            .top(px(4.))
                            .left(px(4.))
                            .child(dots(2, 4.)),
                    )
                    .child(centered(pill().child(dots(4, 4.))).top(px(4.)))
                    .child(
                        pill()
                            .absolute()
                            .top(px(18.))
                            .right(px(4.))
                            .flex_col()
                            .child(div().flex().flex_col().gap(px(2.)).children(
                                (0..4).map(|_| div().size(px(4.)).rounded(px(1.)).bg(ink)),
                            )),
                    )
                    .child(centered(pill().child(dots(3, 4.))).bottom(px(16.)))
                    .child(centered(pill().child(dots(9, 5.))).bottom(px(4.))),
            );
        }
    }
    div()
        .h(px(96.))
        .flex_shrink_0()
        .flex()
        .flex_col()
        .rounded(px(5.))
        .overflow_hidden()
        .border_1()
        .border_color(line)
        .bg(theme.background)
        .child(
            div()
                .h(px(6.))
                .flex_shrink_0()
                .border_b_1()
                .border_color(line),
        )
        .child(div().flex().flex_1().min_h_0().child(sidebar).child(main))
}
