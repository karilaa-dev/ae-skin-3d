use anyhow::{Context, Result};
use mcskin_library::{CurrentBuild, DownloadedSkin, Network, Release};
use mcskin_storage::UpdateChannel;
use std::sync::OnceLock;
use tokio::runtime::{Builder, Runtime};

pub(crate) fn runtime() -> Result<&'static Runtime> {
    static RUNTIME: OnceLock<Runtime> = OnceLock::new();
    if let Some(runtime) = RUNTIME.get() {
        return Ok(runtime);
    }
    let runtime = Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    Ok(RUNTIME.get_or_init(|| runtime))
}

pub async fn download_skin(name: String) -> Result<DownloadedSkin> {
    runtime()?
        .spawn(async move { Network::new()?.download_skin(&name).await })
        .await
        .context("Minecraft download task stopped")?
}

pub async fn latest_release(
    channel: UpdateChannel,
    installed: CurrentBuild<'static>,
) -> Result<Option<Release>> {
    runtime()?
        .spawn(async move {
            let network = Network::new()?;
            match channel {
                UpdateChannel::Stable => network.latest_stable_release().await,
                UpdateChannel::PreRelease => network.latest_prerelease_release(installed).await,
                UpdateChannel::Nightly => network.latest_nightly_release().await,
            }
        })
        .await
        .context("Release check stopped")?
}
