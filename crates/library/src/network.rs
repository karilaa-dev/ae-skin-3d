use std::{io::Cursor, time::Duration};

use anyhow::{Context, Result, anyhow, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use futures_util::StreamExt;
use reqwest::{Client, Url};
use serde::Deserialize;

const MAX_RESPONSE: usize = 1 << 20;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
#[cfg(not(target_family = "wasm"))]
pub(crate) mod releases;
#[cfg(not(target_family = "wasm"))]
pub use releases::{CurrentBuild, Release};

#[derive(Debug)]
pub struct DownloadedSkin {
    pub png: Vec<u8>,
    /// Persist this choice in the local database when creating the imported document.
    pub model_path: String,
}

/// HTTP client for Mojang profiles and skin textures.
#[derive(Clone)]
pub struct Network {
    client: Client,
}

impl Network {
    pub fn new() -> Result<Self> {
        #[cfg(target_family = "wasm")]
        let client = Client::new();
        #[cfg(not(target_family = "wasm"))]
        let client = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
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
        #[cfg(not(target_family = "wasm"))]
        {
            tokio::time::timeout(REQUEST_TIMEOUT, self.fetch_skin(username))
                .await
                .context("Minecraft skin download timed out")?
        }
        #[cfg(target_family = "wasm")]
        self.fetch_skin(username).await
    }

    #[cfg(not(target_family = "wasm"))]
    async fn profile(&self, username: &str) -> Result<Session> {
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
        Ok(serde_json::from_slice(&self.get(&url).await?)?)
    }

    #[cfg(target_family = "wasm")]
    async fn profile(&self, username: &str) -> Result<Session> {
        // Mojang's profile APIs do not permit cross-origin reads. PlayerDB serves
        // their original texture properties with CORS; the PNG still comes from Mojang.
        #[derive(Deserialize)]
        struct Lookup {
            data: PlayerData,
        }
        #[derive(Deserialize)]
        struct PlayerData {
            player: Player,
        }
        #[derive(Deserialize)]
        struct Player {
            username: String,
            #[serde(flatten)]
            session: Session,
        }
        let url = format!("https://playerdb.co/api/player/minecraft/{username}");
        let response = self.request(&url).await?;
        if matches!(response.status().as_u16(), 400 | 404) {
            bail!("Minecraft player {username} was not found");
        }
        let lookup: Lookup = serde_json::from_slice(&response_bytes(response).await?)
            .context("Invalid Minecraft profile response")?;
        ensure!(
            lookup.data.player.username.eq_ignore_ascii_case(username),
            "Minecraft profile name does not match the requested player"
        );
        Ok(lookup.data.player.session)
    }

    async fn fetch_skin(&self, username: &str) -> Result<DownloadedSkin> {
        let session = self.profile(username).await?;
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

    async fn request(&self, url: &str) -> Result<reqwest::Response> {
        let request = self.client.get(url);
        #[cfg(target_family = "wasm")]
        let request = request.fetch_credentials_omit().timeout(REQUEST_TIMEOUT);
        Ok(request.send().await?)
    }

    async fn get(&self, url: &str) -> Result<Vec<u8>> {
        response_bytes(self.request(url).await?).await
    }
}

async fn response_bytes(response: reqwest::Response) -> Result<Vec<u8>> {
    ensure!(
        response.status().is_success(),
        "Service returned HTTP {}",
        response.status()
    );
    if let Some(size) = response.content_length() {
        ensure!(size <= MAX_RESPONSE as u64, "Response is too large");
    }
    let mut bytes = Vec::new();
    let mut chunks = response.bytes_stream();
    while let Some(chunk) = chunks.next().await {
        let chunk = chunk?;
        ensure!(
            chunk.len() <= MAX_RESPONSE - bytes.len(),
            "Response is too large"
        );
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
    let reader = || image::ImageReader::with_format(Cursor::new(png), image::ImageFormat::Png);
    let (width, height) = reader()
        .into_dimensions()
        .context("Invalid Minecraft skin PNG")?;
    ensure!(
        width == 64 && matches!(height, 32 | 64),
        "A Minecraft skin must be 64×32 or 64×64 pixels"
    );
    reader().decode().context("Invalid Minecraft skin pixels")?;
    Ok(height)
}

#[cfg(not(target_family = "wasm"))]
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
