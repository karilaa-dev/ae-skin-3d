use std::{io::Cursor, time::Duration};

use anyhow::{Context, Result, anyhow, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use reqwest::{Client, Url, redirect::Policy};
use serde::Deserialize;

const MAX_RESPONSE: usize = 1 << 20;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
pub(crate) mod releases;
pub use releases::{CurrentBuild, Release};

#[derive(Debug)]
pub struct DownloadedSkin {
    pub png: Vec<u8>,
    /// Persist this choice in the local database when creating the imported document.
    pub model_path: String,
}

/// Cloneable connection pool. Call the async methods on a Tokio runtime.
#[derive(Clone)]
pub struct Network {
    client: Client,
}

impl Network {
    pub fn new() -> Result<Self> {
        let client = Client::builder()
            .redirect(Policy::none())
            .https_only(true)
            .user_agent(concat!("ae-skin-3d/", env!("CARGO_PKG_VERSION")))
            .timeout(REQUEST_TIMEOUT)
            .build()?;
        Ok(Self { client })
    }

    pub async fn download_skin(&self, username: &str) -> Result<DownloadedSkin> {
        ensure!(
            !username.is_empty()
                && username.len() <= 16
                && username
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'_'),
            "A Minecraft username must contain 1 to 16 letters, numbers, or underscores"
        );
        tokio::time::timeout(REQUEST_TIMEOUT, self.fetch_skin(username))
            .await
            .context("Minecraft skin download timed out")?
    }

    async fn fetch_skin(&self, username: &str) -> Result<DownloadedSkin> {
        let url = format!("https://api.mojang.com/users/profiles/minecraft/{username}");
        let profile: Profile = serde_json::from_slice(&self.get(&url).await?)?;
        ensure!(
            profile.id.len() == 32 && hex(&profile.id),
            "Invalid Minecraft profile ID"
        );
        let url = format!(
            "https://sessionserver.mojang.com/session/minecraft/profile/{}",
            profile.id
        );
        let session: Session = serde_json::from_slice(&self.get(&url).await?)?;
        let skin = skin_property(session)?;
        let url = texture_url(&skin.url)?;
        let png = self.get(url.as_str()).await?;
        let height = validate_player_png(&png)?;
        let slim = skin
            .metadata
            .and_then(|m| m.model)
            .is_some_and(|model| model.eq_ignore_ascii_case("slim"));
        let name = if slim { "Alex" } else { "Steve" };
        let suffix = if height == 32 { " (Minimal)" } else { "" };
        Ok(DownloadedSkin {
            png,
            model_path: format!("Players/{name}{suffix}"),
        })
    }

    async fn get(&self, url: &str) -> Result<Vec<u8>> {
        response_bytes(self.client.get(url).send().await?).await
    }
}

/// Fetch an image embedded in release notes, including redirected GitHub attachments.
pub async fn release_image(url: Url) -> Result<Vec<u8>> {
    let response = Client::builder()
        .https_only(true)
        .redirect(Policy::limited(5))
        .user_agent(concat!("ae-skin-3d/", env!("CARGO_PKG_VERSION")))
        .timeout(REQUEST_TIMEOUT)
        .build()?
        .get(url)
        .send()
        .await?;
    bounded_response_bytes(response, 8 << 20).await
}

async fn response_bytes(response: reqwest::Response) -> Result<Vec<u8>> {
    bounded_response_bytes(response, MAX_RESPONSE).await
}

async fn bounded_response_bytes(mut response: reqwest::Response, limit: usize) -> Result<Vec<u8>> {
    ensure!(
        response.status().is_success() && response.status() != reqwest::StatusCode::NO_CONTENT,
        "Service returned HTTP {}",
        response.status()
    );
    let initial = match response.content_length() {
        Some(size) => {
            ensure!(size <= limit as u64, "Response is too large");
            size as usize
        }
        None => 0,
    };
    let mut bytes = Vec::with_capacity(initial);
    while let Some(chunk) = response.chunk().await? {
        ensure!(chunk.len() <= limit - bytes.len(), "Response is too large");
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

fn hex(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn texture_url(input: &str) -> Result<Url> {
    let url = Url::parse(input).context("Invalid Minecraft texture URL")?;
    ensure!(
        matches!(url.scheme(), "http" | "https")
            && url.host_str() == Some("textures.minecraft.net")
            && url.port().is_none()
            && url.username().is_empty()
            && url.password().is_none()
            && url.fragment().is_none()
            && url.query().is_none(),
        "Unsupported Minecraft texture address"
    );
    let hash = url
        .path()
        .strip_prefix("/texture/")
        .context("Invalid Minecraft texture path")?;
    ensure!(
        hash.len() <= 64 && hex(hash),
        "Invalid Minecraft texture hash"
    );
    Ok(Url::parse(&format!(
        "https://textures.minecraft.net/texture/{hash}"
    ))?)
}

fn validate_player_png(png: &[u8]) -> Result<u32> {
    let decoder = image::codecs::png::PngDecoder::new(Cursor::new(png))
        .context("Invalid Minecraft skin PNG")?;
    let (width, height) = image::ImageDecoder::dimensions(&decoder);
    ensure!(
        width == 64 && matches!(height, 32 | 64),
        "A Minecraft skin must be 64×32 or 64×64 pixels"
    );
    let mut buf = vec![0u8; image::ImageDecoder::total_bytes(&decoder) as usize];
    image::ImageDecoder::read_image(decoder, &mut buf).context("Invalid Minecraft skin pixels")?;
    Ok(height)
}

#[derive(Deserialize)]
struct Profile {
    id: String,
}
#[derive(Deserialize)]
struct Session {
    properties: Vec<Property>,
}
#[derive(Deserialize)]
struct Property {
    name: String,
    value: String,
}
#[derive(Deserialize)]
struct Textures {
    textures: TextureSet,
}
#[derive(Deserialize)]
struct TextureSet {
    #[serde(rename = "SKIN")]
    skin: Option<SkinTexture>,
}
#[derive(Deserialize)]
struct SkinTexture {
    url: String,
    metadata: Option<ModelInfo>,
}
#[derive(Deserialize)]
struct ModelInfo {
    model: Option<String>,
}

fn skin_property(session: Session) -> Result<SkinTexture> {
    let property = session
        .properties
        .into_iter()
        .find(|p| p.name == "textures")
        .ok_or_else(|| anyhow!("The Minecraft profile has no texture information"))?;
    let data = STANDARD
        .decode(property.value)
        .context("Invalid Minecraft texture data")?;
    let textures: Textures = serde_json::from_slice(&data)?;
    match textures.textures.skin {
        Some(texture) => Ok(texture),
        None => bail!("This Minecraft profile does not have a custom skin"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upgrades_legacy_http_and_rejects_other_hosts_and_malformed_texture_paths() {
        assert_eq!(
            texture_url("http://textures.minecraft.net/texture/ab01")
                .unwrap()
                .as_str(),
            "https://textures.minecraft.net/texture/ab01"
        );
        for url in [
            "https://example.com/texture/ab01",
            "https://textures.minecraft.net/texture/ab01?a=1",
            "https://textures.minecraft.net:80/texture/ab01",
            "https://textures.minecraft.net/texture/z",
            "https://u:p@textures.minecraft.net/texture/ab01",
        ] {
            assert!(texture_url(url).is_err());
        }
    }

    #[test]
    fn profile_texture() {
        let value = STANDARD.encode(br#"{"textures":{"SKIN":{"url":"http://textures.minecraft.net/texture/aa","metadata":{"model":"slim"}}}}"#);
        let result = skin_property(Session {
            properties: vec![Property {
                name: "textures".into(),
                value,
            }],
        })
        .unwrap();
        assert_eq!(result.metadata.unwrap().model.as_deref(), Some("slim"));
        assert_eq!(validate_player_png(crate::STARTER_SKIN).unwrap(), 64);
    }
}
