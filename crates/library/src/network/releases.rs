use super::{Network, response_bytes};
use crate::{UpdateAsset, update::native_asset_name};
use anyhow::{Context, Result};
use chrono::{DateTime, NaiveDate, Utc};
use reqwest::StatusCode;
use serde::Deserialize;
use std::cmp::Ordering;

const API: &str = "https://api.github.com/repos/karilaa-dev/ae-skin-3d/releases";
const RELEASES: &str = "https://github.com/karilaa-dev/ae-skin-3d/releases";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Channel {
    Stable,
    PreRelease,
    Nightly,
}

#[derive(Clone, Copy, Debug)]
pub struct CurrentBuild<'a> {
    pub version: &'a str,
    pub tag: Option<&'a str>,
    pub run: Option<u64>,
    pub utc: Option<&'a str>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Release {
    pub name: String,
    pub version: String,
    pub body: String,
    pub url: String,
    pub asset: Option<UpdateAsset>,
    channel: Channel,
    tag: String,
    build_run: Option<u64>,
    published_at: Option<DateTime<Utc>>,
}

impl Release {
    pub fn notes(&self) -> Option<&str> {
        let notes = if self.channel == Channel::Nightly {
            // Only show the changelog. Older nightlies contain just build and download links.
            let (_, rest) = self.body.split_once("<!-- ae-skin-nightly-changelog -->")?;
            let (changes, _) = rest.split_once("<!-- /ae-skin-nightly-changelog -->")?;
            changes.trim()
        } else {
            &self.body
        };
        (!notes.trim().is_empty()).then_some(notes)
    }

    pub fn is_newer_than(&self, current: CurrentBuild<'_>) -> bool {
        if self.channel == Channel::Nightly {
            return self
                .build_run
                .is_some_and(|run| run > current.run.unwrap_or(0));
        }
        if Some(self.tag.as_str()) == current.tag {
            return false;
        }
        let run_order = self.build_run.zip(current.run).map(|(a, b)| a.cmp(&b));
        if let (Some(remote), Some(local)) = (
            version_key(&self.tag),
            version_key(current.tag.unwrap_or(current.version)),
        ) {
            // A main build typically already carries the next release's base version. Its CI
            // run number orders it with a later tagged RC or final release of that same base.
            if current.tag.is_none()
                && remote.0 == local.0
                && let Some(order) = run_order
            {
                return order == Ordering::Greater;
            }
            return remote > local;
        }
        // Arbitrary tags have no version precedence. Prefer build order when identified,
        // then publication time relative to the installed build's timestamp.
        if let Some(order) = run_order {
            return order == Ordering::Greater;
        }
        if let Some((published, built)) = self.published_at.zip(
            current
                .utc
                .and_then(|date| date.parse::<DateTime<Utc>>().ok()),
        ) {
            return published > built;
        }
        current.tag.is_none() && current.run.is_none() && current.utc.is_none()
    }

    pub fn skip_id(&self) -> String {
        match self.channel {
            Channel::Nightly => {
                format!("nightly:{}", self.build_run.expect("nightlies have a run"))
            }
            Channel::Stable => format!("stable:{}", self.tag),
            Channel::PreRelease => format!("prerelease:{}", self.tag),
        }
    }

    pub fn was_skipped(&self, id: Option<&str>) -> bool {
        id.is_some_and(|id| {
            id == self.skip_id() || (self.channel == Channel::Stable && id == self.version)
        })
    }
}

// Historical four-part numeric versions order alongside SemVer versions, with an omitted revision of zero.
fn version_key(tag: &str) -> Option<([u64; 4], semver::Prerelease)> {
    let tag = tag.strip_prefix(['v', 'V']).unwrap_or(tag);
    if let Ok(version) = semver::Version::parse(tag) {
        return Some((
            [version.major, version.minor, version.patch, 0],
            version.pre,
        ));
    }
    let mut core = [0; 4];
    for (part, digit) in tag.split('.').enumerate() {
        if !digit.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        *core.get_mut(part)? = digit.parse().ok()?;
    }
    Some((core, semver::Prerelease::EMPTY))
}

#[derive(Deserialize)]
struct GitHubRelease {
    name: Option<String>,
    tag_name: String,
    body: Option<String>,
    draft: bool,
    prerelease: bool,
    published_at: Option<DateTime<Utc>>,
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

pub(crate) fn safe_tag(tag: &str) -> bool {
    tag.starts_with(|c: char| c.is_ascii_alphanumeric())
        && tag
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".+-_".contains(&b))
}

impl GitHubRelease {
    fn channel(&self) -> Option<Channel> {
        if self.draft || !safe_tag(&self.tag_name) {
            return None;
        }
        if self.tag_name.eq_ignore_ascii_case("nightly") {
            return (self.tag_name == "nightly" && self.prerelease).then_some(Channel::Nightly);
        }
        let nightly_name = |label: &str| {
            label
                .split(|c: char| !c.is_ascii_alphanumeric())
                .any(|part| part.eq_ignore_ascii_case("nightly"))
        };
        let nightly_title = self
            .name
            .as_deref()
            .and_then(|n| {
                n.trim_start()
                    .split(|c: char| !c.is_ascii_alphanumeric())
                    .next()
            })
            .is_some_and(|word| word.eq_ignore_ascii_case("nightly"));
        if nightly_name(&self.tag_name) || nightly_title {
            return None;
        }
        if self.prerelease {
            return Some(Channel::PreRelease);
        }
        version_key(&self.tag_name)
            .filter(|(_, pre)| pre.is_empty())
            .map(|_| Channel::Stable)
    }

    fn release(self, channel: Channel) -> Option<Release> {
        if self.channel() != Some(channel) {
            return None;
        }
        let tag = self.tag_name;
        let mut body = self.body.unwrap_or_default();
        let native = native_asset_name();
        let name = self
            .name
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| tag.clone());
        let (build_run, version, expected) = if channel == Channel::Nightly {
            let nightly = nightly_build(&name, &body)?;
            let version = match nightly.date {
                Some(date) => format!("Nightly {} · {date}", nightly.run),
                None => format!("Nightly {}", nightly.run),
            };
            (
                Some(nightly.run),
                version,
                native.map(|n| nightly.filenames(n)).unwrap_or_default(),
            )
        } else {
            let run = body.lines().find_map(build_marker);
            if run.is_some() {
                body = body
                    .lines()
                    .filter(|line| build_marker(line).is_none())
                    .collect::<Vec<_>>()
                    .join("\n")
                    .trim_matches('\n')
                    .to_owned();
            }
            let display = if version_key(&tag).is_some() {
                tag.trim_start_matches(['V', 'v'])
            } else {
                &tag
            };
            (
                run,
                display.to_owned(),
                native.into_iter().map(str::to_owned).collect(),
            )
        };
        let asset = expected.into_iter().find_map(|expected| {
            let asset = self.assets.iter().find(|a| a.name == expected)?;
            UpdateAsset::from_github(
                &tag,
                &expected,
                &asset.name,
                asset.browser_download_url.clone(),
                asset.size,
                asset.digest.as_deref(),
            )
        });
        let url = format!("{RELEASES}/tag/{tag}");
        Some(Release {
            name,
            version,
            body,
            url,
            asset,
            channel,
            tag,
            build_run,
            published_at: self.published_at,
        })
    }
}

fn build_marker(line: &str) -> Option<u64> {
    positive_number(
        line.trim()
            .strip_prefix("<!-- ae-skin-build-run: ")?
            .strip_suffix(" -->")?,
    )
}

fn positive_number(text: &str) -> Option<u64> {
    if !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse::<u64>().ok().filter(|&n| n > 0)
}

struct Nightly {
    run: u64,
    attempt: u64,
    date: Option<NaiveDate>,
}

impl Nightly {
    fn filenames(&self, native: &str) -> Vec<String> {
        let prefix = format!("nightly-{}-{}-", self.run, self.attempt);
        if let Some(date) = self.date {
            let (stem, ext) = native.split_at(native.rfind('.').unwrap_or(native.len()));
            vec![
                format!("{stem}-nightly-{}.{}-{date}{ext}", self.run, self.attempt),
                format!("{prefix}{stem}-{date}{ext}"),
            ]
        } else {
            vec![format!("{prefix}{native}")]
        }
    }
}

fn nightly_build(title: &str, body: &str) -> Option<Nightly> {
    if title == "Nightly" {
        // The old publisher uploads the replacement before deleting old assets. Only its notes
        // identify the active build. The release timestamp and ordering of assets are unreliable.
        for platform in [native_asset_name(), Some("SHA256SUMS.txt")]
            .into_iter()
            .flatten()
        {
            let prefix = format!("- [{platform}]({RELEASES}/download/nightly/nightly-");
            if let Some(identity) = body.lines().find_map(|line| {
                line.strip_prefix(&prefix)?
                    .strip_suffix(')')?
                    .strip_suffix(platform)?
                    .strip_suffix('-')
            }) {
                let (run, attempt) = identity.split_once('-')?;
                return Some(Nightly {
                    run: positive_number(run)?,
                    attempt: positive_number(attempt)?,
                    date: None,
                });
            }
        }
        return None;
    }
    let (identity, date) = title.strip_prefix("Nightly ")?.split_once(" · ")?;
    let date = date.parse::<NaiveDate>().ok()?;
    let (run, attempt) = identity.split_once('.')?;
    Some(Nightly {
        run: positive_number(run)?,
        attempt: positive_number(attempt)?,
        date: Some(date),
    })
}

impl Network {
    pub async fn latest_stable_release(&self) -> Result<Option<Release>> {
        self.tagged_release("latest", Channel::Stable).await
    }

    pub async fn latest_nightly_release(&self) -> Result<Option<Release>> {
        self.tagged_release("tags/nightly", Channel::Nightly).await
    }

    async fn tagged_release(&self, endpoint: &str, channel: Channel) -> Result<Option<Release>> {
        let response = self
            .client
            .get(format!("{API}/{endpoint}"))
            .send()
            .await
            .context("Could not load releases on GitHub")?;
        if response.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        let data: GitHubRelease = serde_json::from_slice(&response_bytes(response).await?)?;
        Ok(data.release(channel))
    }

    pub async fn latest_prerelease_release(
        &self,
        current: CurrentBuild<'_>,
    ) -> Result<Option<Release>> {
        // GitHub has no latest-prerelease endpoint. Keep pagination on our fixed repository URL.
        let mut latest: Option<Release> = None;
        for page in 1u32..=20 {
            let response = self
                .client
                .get(API)
                .query(&[("per_page", 100), ("page", page)])
                .send()
                .await
                .context("Could not load releases on GitHub")?;
            if response.status() == StatusCode::NOT_FOUND {
                return Ok(None);
            }
            let has_next = response
                .headers()
                .get(reqwest::header::LINK)
                .and_then(|v| v.to_str().ok())
                .is_some_and(|link| {
                    link.split(',')
                        .any(|part| part.trim().ends_with(r#"rel="next""#))
                });
            let rows: Vec<GitHubRelease> =
                serde_json::from_slice(&response_bytes(response).await?)?;
            latest = newest_prerelease(rows, current, latest);
            if !has_next {
                break;
            }
        }
        Ok(latest)
    }
}

fn newest_prerelease(
    rows: Vec<GitHubRelease>,
    current: CurrentBuild<'_>,
    latest: Option<Release>,
) -> Option<Release> {
    rows.into_iter()
        .filter_map(|row| row.release(Channel::PreRelease))
        .filter(|candidate| candidate.is_newer_than(current))
        .chain(latest)
        .max_by_key(|candidate| (candidate.published_at, candidate.build_run))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOCAL: CurrentBuild = CurrentBuild {
        version: "2.2.0",
        tag: None,
        run: None,
        utc: None,
    };

    fn release(tag: &str, prerelease: bool, day: u8) -> GitHubRelease {
        serde_json::from_value(serde_json::json!({
            "name": tag, "tag_name": tag, "prerelease": prerelease, "draft": false,
            "published_at": format!("2026-01-{day:02}T00:00:00Z"),
        }))
        .unwrap()
    }

    fn asset(tag: &str, filename: &str) -> GitHubAsset {
        GitHubAsset {
            browser_download_url: format!("{RELEASES}/download/{tag}/{filename}"),
            name: filename.into(),
            size: 123,
            digest: Some(format!("sha256:{}", "a".repeat(64))),
        }
    }

    #[test]
    fn versions_order_rc_identifiers_legacy_revisions_and_the_final_release() {
        assert!(version_key("v2.10.0.0") > version_key("2.9.10"));
        assert_eq!(version_key("2.0.0"), version_key("2.0.0.0"));
        assert!(version_key("2.2.0-rc.10") > version_key("2.2.0-rc.2"));
        assert!(version_key("2.2.0") > version_key("2.2.0-rc.10"));
        assert_eq!(version_key("2.2.0+build.1"), version_key("v2.2.0"));
        assert_eq!(version_key("preview-5"), None);
        let stable = release("v3.0.0", false, 1)
            .release(Channel::Stable)
            .unwrap();
        assert!(stable.is_newer_than(LOCAL));
        assert!(stable.was_skipped(Some("3.0.0")));
        assert!(!stable.was_skipped(Some("prerelease:v3.0.0")));
        assert!(!stable.is_newer_than(CurrentBuild {
            version: "3.0.0",
            ..LOCAL
        }));
    }

    #[test]
    fn prerelease_search_filters_drafts_nightlies_and_downgrades_across_pages() {
        let mut draft = release("v9.0.0-rc.1", true, 25);
        draft.draft = true;
        let mut nightly_title = release("preview-a", true, 25);
        nightly_title.name = Some("Nightly build".into());
        let first = vec![
            release("nightly", true, 25),
            release("nightly-2026-01-25", true, 25),
            release("v3.0.0-nightly.15", true, 25),
            nightly_title,
            draft,
            release("v4.0.0", false, 25),
            release("v3.0.0-rc.2", true, 1),
        ];
        let latest = newest_prerelease(first, LOCAL, None);
        let second = vec![release("v2.1.0-rc.7", true, 24)];
        let result = newest_prerelease(second, LOCAL, latest).unwrap();
        assert_eq!(result.tag, "v3.0.0-rc.2");
        assert!(!result.was_skipped(Some("3.0.0-rc.2")));
        assert!(result.was_skipped(Some("prerelease:v3.0.0-rc.2")));
        assert!(
            release("v3.0.0-rc.1", false, 1)
                .release(Channel::Stable)
                .is_none()
        );
        assert!(
            release("../releases", true, 1)
                .release(Channel::PreRelease)
                .is_none()
        );
    }

    #[test]
    fn a_newer_tagged_rc_can_follow_a_nightly_at_the_same_base_version() {
        let mut gh = release("v2.2.0-rc.1", true, 1);
        gh.name = Some("Improved nightly update settings".into());
        gh.body = Some("<!-- ae-skin-build-run: 52 -->".into());
        let rc = gh.release(Channel::PreRelease).unwrap();
        assert!(rc.is_newer_than(CurrentBuild {
            run: Some(51),
            ..LOCAL
        }));
        assert!(!rc.is_newer_than(CurrentBuild {
            run: Some(53),
            ..LOCAL
        }));
        assert!(!rc.is_newer_than(CurrentBuild {
            tag: Some("v2.2.0"),
            run: Some(51),
            ..LOCAL
        }));
    }

    #[test]
    fn named_previews_compare_by_build_or_publication_and_keep_their_tag() {
        let named = || release("visual-preview", true, 15);
        let mut ci = named();
        ci.body = Some("<!-- ae-skin-build-run: 72 -->\n\n    code sample\n\n**Preview**".into());
        let ci = ci.release(Channel::PreRelease).unwrap();
        assert_eq!(ci.version, "visual-preview");
        assert_eq!(ci.notes(), Some("    code sample\n\n**Preview**"));
        assert!(ci.is_newer_than(CurrentBuild {
            run: Some(71),
            ..LOCAL
        }));
        assert!(!ci.is_newer_than(CurrentBuild {
            run: Some(73),
            ..LOCAL
        }));
        let manual = named().release(Channel::PreRelease).unwrap();
        assert!(manual.is_newer_than(LOCAL));
        assert!(manual.is_newer_than(CurrentBuild {
            utc: Some("2026-01-14T13:50:29Z"),
            ..LOCAL
        }));
        assert!(!manual.is_newer_than(CurrentBuild {
            utc: Some("2026-01-16T00:00:00Z"),
            ..LOCAL
        }));
        assert!(!manual.is_newer_than(CurrentBuild {
            tag: Some("visual-preview"),
            ..LOCAL
        }));
    }

    #[test]
    fn nightly_selects_the_published_set_and_compares_run_not_attempt_or_day() {
        let Some(native) = native_asset_name() else {
            return;
        };
        let mut gh = release("nightly", true, 22);
        gh.name = Some("Nightly 83.2 · 2026-01-22".into());
        let build = nightly_build(gh.name.as_deref().unwrap(), "").unwrap();
        assert_eq!(
            build.filenames("ae-skin-3d-linux-x86_64.AppImage")[0],
            "ae-skin-3d-linux-x86_64-nightly-83.2-2026-01-22.AppImage"
        );
        assert_eq!(
            build.filenames("ae-skin-3d-macos-aarch64.dmg"),
            [
                "ae-skin-3d-macos-aarch64-nightly-83.2-2026-01-22.dmg",
                "nightly-83-2-ae-skin-3d-macos-aarch64-2026-01-22.dmg",
            ]
        );
        assert_eq!(
            build.filenames("ae-skin-3d-windows-x86_64.exe"),
            [
                "ae-skin-3d-windows-x86_64-nightly-83.2-2026-01-22.exe",
                "nightly-83-2-ae-skin-3d-windows-x86_64-2026-01-22.exe",
            ]
        );
        let names = build.filenames(native);
        let filename = &names[0];
        let legacy_name = &names[1];
        let mut migrated = release("nightly", true, 22);
        migrated.name = gh.name.clone();
        migrated.assets = vec![asset("nightly", legacy_name)];
        assert_eq!(
            migrated
                .release(Channel::Nightly)
                .unwrap()
                .asset
                .unwrap()
                .name,
            *legacy_name
        );
        gh.assets = vec![
            asset("nightly", &filename.replace("83.2-", "84.1-")),
            asset("nightly", legacy_name),
            asset("nightly", filename),
        ];
        let release = gh.release(Channel::Nightly).unwrap();
        assert_eq!(&release.asset.as_ref().unwrap().name, filename);
        assert_eq!(release.version, "Nightly 83 · 2026-01-22");
        assert!(release.was_skipped(Some("nightly:83")));
        assert!(!release.was_skipped(Some("nightly:82")));
        assert!(release.is_newer_than(CurrentBuild {
            run: Some(82),
            ..LOCAL
        }));
        assert!(!release.is_newer_than(CurrentBuild {
            run: Some(83),
            ..LOCAL
        }));
        assert!(!release.is_newer_than(CurrentBuild {
            run: Some(84),
            ..LOCAL
        }));
    }

    #[test]
    fn nightly_dialog_only_shows_the_published_changelog() {
        let changes = "### Changes since the previous nightly\n\n- [`abc1234`](https://github.com/example/app/commit/abc1234) Add a preview";
        let mut gh = release("nightly", true, 22);
        gh.name = Some("Nightly 83.2 · 2026-01-22".into());
        gh.body = Some(format!(
            "<!-- ae-skin-nightly-changelog -->\r\n{changes}\r\n<!-- /ae-skin-nightly-changelog -->\r\n\r\nBuilt from a commit.\r\n### Downloads"
        ));
        let mut nightly = gh.release(Channel::Nightly).unwrap();
        assert_eq!(nightly.notes(), Some(changes));
        nightly.body = "<!-- ae-skin-nightly-changelog -->\n### Downloads".into();
        assert_eq!(nightly.notes(), None);
        nightly.body =
            "<!-- ae-skin-nightly-changelog -->\n<!-- /ae-skin-nightly-changelog -->".into();
        assert_eq!(nightly.notes(), None);
    }

    #[test]
    fn legacy_nightly_reads_only_the_published_notes_links() {
        let Some(native) = native_asset_name() else {
            return;
        };
        let mut gh = release("nightly", true, 22);
        gh.name = Some("Nightly".into());
        let filename = format!("nightly-81-1-{native}");
        let url = format!("{RELEASES}/download/nightly/{filename}");
        gh.body = Some(format!("- [{native}]({url})\n"));
        gh.assets = vec![
            asset("nightly", &format!("nightly-82-1-{native}")),
            asset("nightly", &filename),
        ];
        let selected = gh.release(Channel::Nightly).unwrap();
        assert_eq!(selected.notes(), None);
        assert_eq!(selected.asset.unwrap().name, filename);
        assert!(nightly_build("Nightly", "unpublished assets").is_none());
        assert!(nightly_build("Nightly 82.1 · 2026-02-31", "").is_none());
    }
}
