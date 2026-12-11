//! GPUI delivers Finder/Open With events independently of the process command line.
use super::errors;
use crate::{
    session::Session,
    ui::{self, EditorWindow},
};
use async_channel::Receiver;
use gpui::{AnyWindowHandle, App, AppContext, Application, PromptLevel, WeakEntity};
use std::path::PathBuf;
use url::Url;

fn local_skins(urls: Vec<String>) -> Vec<PathBuf> {
    urls.into_iter()
        .filter_map(|text| {
            let url = Url::parse(&text).ok()?;
            let path = url.to_file_path().ok()?;
            (path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
                || path
                    .file_name()
                    .is_some_and(|n| n == mcskin_library::PROJECT_FILE)
                || mcskin_library::is_project(&path))
            .then_some(path)
        })
        .collect()
}

pub(super) fn subscribe(app: &Application) -> Receiver<Vec<PathBuf>> {
    let (send, pending) = async_channel::unbounded();
    app.on_open_urls(move |urls| {
        let files = local_skins(urls);
        if !files.is_empty() {
            let _ = send.try_send(files);
        }
    });
    pending
}

pub(super) fn listen(
    mut editor: (AnyWindowHandle, WeakEntity<EditorWindow>),
    pending: Receiver<Vec<PathBuf>>,
    cx: &App,
) {
    cx.spawn(async move |cx| {
        while let Ok(paths) = pending.recv().await {
            if editor
                .1
                .update(cx, |this, cx| {
                    for path in &paths {
                        let open = this.app.load_path(path);
                        this.report(open);
                    }
                    this.changed(cx);
                })
                .is_ok()
            {
                let _ = cx.update_window(editor.0, |_, window, cx| {
                    window.activate_window();
                    cx.activate(true);
                });
                continue;
            }
            // The language editor can keep the process alive after the skin editor closes.
            // Recreate the editor in that case. Subsequent open events stay queued here.
            let reopened = cx
                .background_executor()
                .spawn(async move {
                    errors::guard(|| {
                        let mut session = Session::load()?;
                        for path in paths {
                            session.load_path(&path)?;
                        }
                        Ok(session)
                    })
                })
                .await;
            let result = cx.update(|cx| reopened.and_then(|session| ui::open_editor(session, cx)));
            match result {
                Ok(view) => editor = view,
                Err(error) => {
                    let detail = errors::report(&error);
                    cx.update(|cx| {
                        if let Some(window) =
                            cx.active_window().or_else(|| cx.windows().first().copied())
                        {
                            let _ = cx.update_window(window, |_, window, cx| {
                                window.prompt(
                                    PromptLevel::Critical,
                                    "Could not open the skin editor",
                                    Some(&detail),
                                    &["Close"],
                                    cx,
                                )
                            });
                        }
                    });
                }
            }
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_open_filters_and_decodes_png_paths_in_order() {
        let folder = tempfile::tempdir().unwrap();
        let a = folder.path().join("José's cape #1.PNG");
        let b = folder.path().join("Alex.png");
        let urls = vec![
            Url::from_file_path(&a).unwrap().into(),
            "https://example.org/remote.png".into(),
            "file:///catalog.lang".into(),
            "invalid".into(),
            Url::from_file_path(&b).unwrap().into(),
        ];
        assert_eq!(local_skins(urls), [a, b]);
    }
}
