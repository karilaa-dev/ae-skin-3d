//! Keep library discovery, PNG decoding, and native filesystem notifications off the UI thread.
mod worker;
use crate::{session::Session, ui::EditorWindow};
use gpui::Context;
use std::path::PathBuf;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
pub(crate) use worker::Changes;
use worker::{Command, run};

pub(crate) struct LibraryWatch {
    commands: mpsc::Sender<Command>,
    alive: Arc<AtomicBool>,
    roots: Vec<PathBuf>,
}

impl LibraryWatch {
    pub(crate) fn start(app: &Session, cx: &mut Context<EditorWindow>) -> Self {
        let (commands, receiver) = mpsc::channel();
        let (output, updates) = async_channel::bounded::<Changes>(4);
        let alive = Arc::new(AtomicBool::new(true));
        let worker_alive = alive.clone();
        let db_file = app.paths.database.clone();
        let events = commands.clone();
        let initial = app.library.clone();
        let worker_roots = initial.clone();
        std::thread::spawn(move || {
            if let Err(error) = run(&db_file, events, receiver, &output, &worker_alive) {
                let _ = output.send_blocking(Changes {
                    roots: worker_roots,
                    error: Some(format!("Skin library: {error:#}")),
                    ..Default::default()
                });
            }
        });
        cx.spawn(async move |this, cx| {
            while let Ok(change) = updates.recv().await {
                if this
                    .update(cx, |this, cx| {
                        if change.roots == this.app.library {
                            this.app.apply_index(change);
                            this.changed(cx);
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        let _ = commands.send(Command::Roots(initial.clone()));
        Self {
            commands,
            alive,
            roots: initial,
        }
    }

    pub(crate) fn update_roots(&mut self, roots: &[PathBuf]) {
        if self.roots != roots {
            self.roots = roots.to_vec();
            let _ = self.commands.send(Command::Roots(self.roots.clone()));
        }
    }
}

impl Drop for LibraryWatch {
    fn drop(&mut self) {
        self.alive.store(false, Ordering::Release);
        let _ = self.commands.send(Command::Stop);
    }
}
