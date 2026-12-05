use anyhow::{Context, Result};
use mcskin_library::{CurrentBuild, DownloadedSkin, Network, Release};
use mcskin_storage::UpdateChannel;
use std::sync::{OnceLock, mpsc};
use tokio::runtime::{Builder, Handle};

pub(crate) fn runtime() -> Result<&'static Handle> {
    static HANDLE: OnceLock<Result<Handle, String>> = OnceLock::new();
    let res = HANDLE.get_or_init(|| {
        let (tx, rx) = mpsc::sync_channel(1);
        std::thread::spawn(
            move || match Builder::new_current_thread().enable_all().build() {
                Ok(rt) => {
                    let _ = tx.send(Ok(rt.handle().clone()));
                    rt.block_on(std::future::pending::<()>());
                }
                Err(err) => _ = tx.send(Err(err.to_string())),
            },
        );
        rx.recv()
            .unwrap_or_else(|_| Err("Network thread exited".into()))
    });
    res.as_ref().map_err(|err| anyhow::anyhow!("{err}"))
}

fn client() -> Result<Network> {
    static CLIENT: OnceLock<Result<Network, String>> = OnceLock::new();
    CLIENT
        .get_or_init(|| Network::new().map_err(|e| format!("{e:#}")))
        .clone()
        .map_err(|err| anyhow::anyhow!("{err}"))
}

pub async fn download_skin(name: String) -> Result<DownloadedSkin> {
    let network = client()?;
    runtime()?
        .spawn(async move { network.download_skin(&name).await })
        .await
        .context("Minecraft download task stopped")?
}

pub async fn latest_release(
    channel: UpdateChannel,
    installed: CurrentBuild<'static>,
) -> Result<Option<Release>> {
    let network = client()?;
    runtime()?
        .spawn(async move {
            match channel {
                UpdateChannel::Stable => network.latest_stable_release().await,
                UpdateChannel::PreRelease => network.latest_prerelease_release(installed).await,
                UpdateChannel::Nightly => network.latest_nightly_release().await,
            }
        })
        .await
        .context("Release check stopped")?
}
