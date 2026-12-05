use anyhow::{Context, Result, bail, ensure};
use std::{
    fs,
    io::{self, Read, Write},
    path::Path,
    process::{Child, ChildStdin},
    thread,
    time::{Duration, Instant},
};

const WINDOW_READY: &str = "window-ready";
const INSTALL: u8 = 1;

/// A visible helper waiting for the editor to save and approve the restart.
pub(super) struct PendingHelper {
    child: Option<Child>,
    visible: bool,
}

impl PendingHelper {
    pub(super) async fn start(child: Child, job: &Path) -> Result<Self> {
        let mut pending = Self {
            child: Some(child),
            visible: false,
        };
        let child = pending.child.as_mut().expect("just started helper");
        let ready = job.join(WINDOW_READY);
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            if let Some(status) = child.try_wait()? {
                bail!("The update helper exited before opening its window ({status})");
            }
            match fs::remove_file(&ready) {
                Ok(()) => {
                    pending.visible = true;
                    return Ok(pending);
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
            ensure!(
                Instant::now() < deadline,
                "The update helper did not open its window"
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    pub(super) fn commit(mut self) -> Result<ChildStdin> {
        let mut pipe = self
            .child
            .as_mut()
            .and_then(|child| child.stdin.take())
            .context("Update helper pipe unavailable")?;
        pipe.write_all(&[INSTALL])
            .context("The update helper stopped before installation")?;
        self.child.take();
        Ok(pipe)
    }
}

impl Drop for PendingHelper {
    fn drop(&mut self) {
        let Some(mut child) = self.child.take() else {
            return;
        };
        // An unapproved helper treats EOF as cancellation. Stop a stalled startup
        // before the editor removes its staging directory.
        drop(child.stdin.take());
        if !self.visible {
            let _ = child.kill();
        }
        thread::spawn(move || {
            for _ in 0..20 {
                if matches!(child.try_wait(), Ok(Some(_))) {
                    return;
                }
                thread::sleep(Duration::from_millis(100));
            }
            let _ = child.kill();
            let _ = child.wait();
        });
    }
}

/// Runs on the installer thread only after AppKit has displayed the progress bar.
pub(super) fn wait_for_commit(job: &Path) -> Result<bool> {
    fs::File::create_new(job.join(WINDOW_READY))?;
    let mut command = [0];
    if io::stdin().lock().read(&mut command)? == 0 {
        return Ok(false);
    }
    ensure!(command == [INSTALL], "Unexpected update helper command");
    Ok(true)
}
