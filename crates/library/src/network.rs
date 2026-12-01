use std::{io::Cursor, time::Duration};

use anyhow::{Context, Result, anyhow, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use reqwest::{Client, Url, redirect::Policy};
use serde::Deserialize;

const MAX_RESPONSE: usize = 1 << 20;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const RELEASE_API: &str = "https://api.github.com/repos/karilaa-dev/ae-skin-3d/releases/latest";
const RELEASES: &str = "https://github.com/karilaa-dev/ae-skin-3d/releases";

#[derive(Debug)]
pub struct DownloadedSkin {
    pub png: Vec<u8>,
    /// Persist this choice in the local database when creating the imported document.
    pub model_path: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Release {
    pub name: String,
    pub version: String,
    pub body: String,
    pub url: String,
    pub asset: Option<crate::UpdateAsset>,
}

impl Release {
    /// Releases of the fork use four-component .NET versions. Rust package
    /// versions usually have three components. Compare by component in both cases.
    pub fn newer_than(&self, current_version: &str) -> bool {
        match (version_parts(&self.version), version_parts(current_version)) {
            (Some(remote), Some(local)) => remote > local,
            _ => false,
        }
    }
}

fn version_parts(version: &str) -> Option<[u32; 4]> {
    let version = version.strip_prefix(['v', 'V']).unwrap_or(version);
    let mut parts = [0; 4];
    for (i, part) in version.split('.').enumerate() {
        if !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        *parts.get_mut(i)? = part.parse().ok()?;
    }
    Some(parts)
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
            .user_agent(concat!("MCSkin3D-Rust/", env!("CARGO_PKG_VERSION")))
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
        let mut response = self.client.get(url).send().await?;
        ensure!(
            response.status().is_success(),
            "Service returned HTTP {}",
            response.status()
        );
        if let Some(size) = response.content_length() {
            ensure!(size <= MAX_RESPONSE as u64, "Response is too large");
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            ensure!(
                chunk.len() <= MAX_RESPONSE - bytes.len(),
                "Response is too large"
            );
            bytes.extend_from_slice(&chunk);
        }
        Ok(bytes)
    }

    /// Inspect release notes. The old Windows updater ships a different
    /// application, so its .NET artifacts are never installed into this editor.
    pub async fn latest_release(&self) -> Result<Release> {
        let bytes = self
            .get(RELEASE_API)
            .await
            .context("Could not load native Rust releases on GitHub")?;
        let data: GitHubRelease = serde_json::from_slice(&bytes)?;
        ensure!(!data.draft && !data.prerelease, "No stable release found");
        ensure!(
            version_parts(&data.tag_name).is_some(),
            "Unsupported release tag"
        );
        let url = format!("{RELEASES}/tag/{}", data.tag_name);
        let asset = data
            .assets
            .into_iter()
            .find(|a| Some(a.name.as_str()) == crate::update::release_asset_name())
            .and_then(|a| {
                crate::UpdateAsset::from_github(
                    &data.tag_name,
                    &a.name,
                    a.browser_download_url,
                    a.size,
                    a.digest.as_deref(),
                )
            });
        let version = data.tag_name.trim_start_matches(['v', 'V']).to_owned();
        Ok(Release {
            name: data
                .name
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(data.tag_name),
            version,
            body: data.body.unwrap_or_default(),
            url,
            asset,
        })
    }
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

#[derive(Deserialize)]
struct GitHubRelease {
    name: Option<String>,
    tag_name: String,
    body: Option<String>,
    draft: bool,
    prerelease: bool,
    #[serde(default)]
    assets: Vec<GitHubAsset>,
}

#[derive(Deserialize)]
struct GitHubAsset {
    name: String,
    browser_download_url: String,
    size: u64,
    digest: Option<String>,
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
    fn profile_texture_and_four_component_releases() {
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
        assert!(version_parts("v2.10.0.0") > version_parts("2.9.10"));
        assert_eq!(version_parts("2.0.0"), version_parts("2.0.0.0"));
        assert_eq!(version_parts("2.0.0-alpha"), None);
    }
}
