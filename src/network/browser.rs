use anyhow::Result;
use mcskin_library::{DownloadedSkin, Network};

pub async fn download_skin(name: String) -> Result<DownloadedSkin> {
    Network::new()?.download_skin(&name).await
}
