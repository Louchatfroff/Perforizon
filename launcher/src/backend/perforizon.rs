use super::{Pinned, Release, ReleaseCatalog, ReleaseSource};

pub const REPO: &str = match option_env!("PERFORIZON_REPO") {
    Some(r) if !r.is_empty() => r,
    _ => "Louchatfroff/Perforizon",
};
const ASSET: &str = "Perforizon-windows-x64.zip";

pub(super) fn on() -> bool {
    !cfg!(test) && std::env::var_os(crate::dist::DIST_VAR).is_none()
}

pub(super) fn catalog() -> Result<ReleaseCatalog, String> {
    let url = format!(
        "{}/repos/{REPO}/releases?per_page=100",
        horizon_addresses::GITHUB_API
    );
    Ok(ReleaseCatalog {
        builds: parse(&super::get_bytes(&url)?)?,
        source: ReleaseSource::Network,
    })
}

fn parse(json: &[u8]) -> Result<Vec<Release>, String> {
    let list: Vec<serde_json::Value> =
        serde_json::from_slice(json).map_err(|e| format!("GitHub's releases list: {e}"))?;
    let mut out: Vec<Release> = list
        .iter()
        .filter(|r| r["draft"] != true && r["prerelease"] != true)
        .filter_map(|r| {
            let tag = r["tag_name"]
                .as_str()
                .filter(|t| super::is_game_tag(t) && crate::browser::safe_name(t).is_some())?;
            let asset = r["assets"]
                .as_array()?
                .iter()
                .find(|a| cfg!(windows) && a["name"] == ASSET)?;
            let text = |key: &str| r[key].as_str().unwrap_or_default().to_string();
            Some(Release {
                tag: tag.to_string(),
                name: text("name"),
                body: text("body"),
                date: text("published_at").chars().take(10).collect(),
                time: String::new(),
                asset: Some((
                    asset["browser_download_url"].as_str()?.to_string(),
                    asset["size"].as_u64().unwrap_or(0),
                )),
                withdrawn: false,
                prerelease: false,
                nightly: None,
                minecraft: None,
            })
        })
        .collect();
    out.sort_by(|a, b| super::compare_versions(&b.tag, &a.tag));
    Ok(out)
}

pub(super) fn pinned(tag: &str) -> Result<Pinned, String> {
    use horizon_release_sign::{SIGNATURE, SUMS};
    let base = format!(
        "{}/{REPO}/releases/download/{{tag}}/{{file}}",
        horizon_addresses::GITHUB
    );
    let fetch = |file| super::get_bytes(&horizon_release_sign::dist::fill(&base, tag, file));
    let signature = fetch(SIGNATURE)?;
    let sha256 = signed_sha256(
        tag,
        &fetch(SUMS)?,
        &String::from_utf8_lossy(&signature),
        &horizon_release_sign::trusted_keys_for(REPO),
    )?;
    Ok(Pinned {
        bases: vec![base],
        tag: tag.to_string(),
        name: ASSET.to_string(),
        sha256,
        size: None,
    })
}

fn signed_sha256(
    tag: &str,
    sums: &[u8],
    signature: &str,
    keys: &[horizon_release_sign::PublicKey],
) -> Result<String, String> {
    horizon_release_sign::verify(tag, sums, signature, keys)?
        .into_iter()
        .find(|(name, _)| name == ASSET)
        .map(|(_, sha256)| sha256)
        .ok_or_else(|| format!("{tag}: {ASSET} is not in its signed checksums."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn only_published_game_releases_with_the_asset_are_offered_newest_first() {
        let release = |tag: &str, asset: &str, draft: bool| {
            serde_json::json!({"tag_name": tag, "draft": draft, "published_at": "2026-11-03T10:00:00Z",
                "assets": [{"name": asset, "size": 5, "browser_download_url": "https://x.example/a.zip"}]})
        };
        let json = serde_json::json!([
            release("v0.1.0", ASSET, false),
            release("v0.2.0", ASSET, false),
            release("v0.3.0", ASSET, true),
            release("v0.4.0", "other.zip", false),
            release("launcher@9.0.0", ASSET, false),
        ]);
        let found = parse(json.to_string().as_bytes()).unwrap();
        let tags: Vec<_> = found.iter().map(|r| r.tag.as_str()).collect();
        assert_eq!(tags, ["v0.2.0", "v0.1.0"]);
        assert_eq!(found[0].date, "2026-11-03");
    }

    #[test]
    fn a_build_needs_a_signature_from_a_trusted_key() {
        let keys = horizon_release_sign::trusted_keys_for(REPO);
        assert!(!keys.is_empty());
        let sums = format!("{}  {ASSET}\n", "a".repeat(64));
        assert!(signed_sha256("v0.1.0", sums.as_bytes(), "", &keys).is_err());
    }
}
