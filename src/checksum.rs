//! Discover an expected SHA-256 for a download URL from standard sources only:
//!
//! 1. official release APIs (GitHub) first - asset URL and digest in one step,
//! 2. standard checksum files next to the file (`SHA256SUMS`,
//!    `<filename>.sha256`, ...), matched by filename.
//!
//! Deliberately no HTML scraping: if neither source yields a hash, fetchrq says
//! so (the item stays unverified) instead of guessing. (The Firefox connector
//! may heuristically scrape a page, but only with explicit user permission, and
//! passes the result in; this module itself stays strict.)

fn normalize_hex(h: &str) -> Option<String> {
    let h = h.trim().trim_start_matches("sha256:").to_lowercase();
    (h.len() == 64 && h.chars().all(|c| c.is_ascii_hexdigit())).then_some(h)
}

/// Parse a checksum file body and return the hash for `filename`.
/// Handles `hash  name`, `hash *name` and `SHA256 (name) = hash`.
pub fn parse_sum_file(text: &str, filename: &str) -> Option<String> {
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(rest) = line.strip_prefix("SHA256 (") {
            if let Some((name, hash)) = rest.split_once(") = ")
                && name.trim_end() == filename
            {
                return normalize_hex(hash);
            }
            continue;
        }
        let mut it = line.splitn(2, char::is_whitespace);
        let hash = it.next().unwrap_or("");
        let name = it.next().unwrap_or("").trim_start_matches('*').trim();
        if name == filename
            && let Some(h) = normalize_hex(hash)
        {
            return Some(h);
        }
    }
    None
}

pub fn filename_of(url: &str) -> String {
    let base = url.split(['?', '#']).next().unwrap_or(url);
    base.rsplit('/').next().unwrap_or("").to_string()
}

pub fn dir_of(url: &str) -> String {
    let base = url.split(['?', '#']).next().unwrap_or(url);
    match base.rfind('/') {
        Some(i) => base[..=i].to_string(),
        None => String::new(),
    }
}

/// `(owner, repo)` when the URL is a GitHub release asset.
pub fn github_repo(url: &str) -> Option<(String, String)> {
    let rest = url.split("github.com/").nth(1)?;
    let mut parts = rest.split('/');
    let owner = parts.next()?.to_string();
    let repo = parts.next()?.to_string();
    if owner.is_empty() || repo.is_empty() {
        return None;
    }
    Some((owner, repo))
}

/// Network access behind a trait so discovery logic is testable offline.
pub trait TextFetcher: Send + Sync {
    fn fetch(&self, url: &str) -> Option<String>;
}

pub struct HttpFetcher;

impl TextFetcher for HttpFetcher {
    fn fetch(&self, url: &str) -> Option<String> {
        fetch_text(url)
    }
}

fn fetch_text(url: &str) -> Option<String> {
    let agent = ureq::Agent::new_with_defaults();
    let resp = agent.get(url).call().ok()?;
    // Bound the read instead of pulling an unbounded body into memory first.
    let mut body = resp.into_body();
    let text = body.with_config().limit(4_000_000).read_to_string().ok()?;
    Some(text)
}

fn resolve_github(
    f: &dyn TextFetcher,
    owner: &str,
    repo: &str,
    filename: &str,
) -> Option<(String, String)> {
    let api = format!("https://api.github.com/repos/{owner}/{repo}/releases");
    let body = f.fetch(&api)?;
    let releases: serde_json::Value = serde_json::from_str(&body).ok()?;
    for rel in releases.as_array()? {
        let assets = rel.get("assets")?.as_array()?;
        // 1a. the asset itself may carry a digest
        for a in assets {
            if a.get("name").and_then(|n| n.as_str()) == Some(filename)
                && let Some(d) = a.get("digest").and_then(|d| d.as_str())
                && let Some(h) = normalize_hex(d)
            {
                return Some((h, format!("GitHub Releases API digest for {filename}")));
            }
        }
        // 1b. otherwise a published .sha256 asset next to it
        for a in assets {
            let n = a.get("name").and_then(|n| n.as_str()).unwrap_or("");
            if (n == format!("{filename}.sha256")
                || n.eq_ignore_ascii_case("SHA256SUMS")
                || n.eq_ignore_ascii_case("sha256sums.txt"))
                && let Some(u) = a.get("browser_download_url").and_then(|u| u.as_str())
                && let Some(t) = f.fetch(u)
                && let Some(h) = parse_sum_file(&t, filename)
            {
                return Some((h, format!("GitHub release asset {n}")));
            }
        }
    }
    None
}

/// Try to discover a SHA-256 for `url`. Returns `(hash, source description)`.
pub fn resolve(url: &str) -> Option<(String, String)> {
    resolve_with(&HttpFetcher, url)
}

/// Same as [`resolve`], but with an injected fetcher (tests use fixtures).
pub fn resolve_with(f: &dyn TextFetcher, url: &str) -> Option<(String, String)> {
    let name = filename_of(url);
    if name.is_empty() {
        return None;
    }
    if let Some((owner, repo)) = github_repo(url)
        && let Some(r) = resolve_github(f, &owner, &repo, &name)
    {
        return Some(r);
    }
    let dir = dir_of(url);
    let candidates = [
        "SHA256SUMS".to_string(),
        "sha256sums.txt".to_string(),
        "sha256sum.txt".to_string(),
        format!("{name}.sha256"),
        format!("{name}.sha256sum"),
    ];
    for cand in candidates {
        let u = format!("{dir}{cand}");
        if let Some(text) = f.fetch(&u)
            && let Some(h) = parse_sum_file(&text, &name)
        {
            return Some((h, u));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    struct MapFetcher(HashMap<String, String>);
    impl TextFetcher for MapFetcher {
        fn fetch(&self, url: &str) -> Option<String> {
            self.0.get(url).cloned()
        }
    }
    fn map(pairs: &[(&str, &str)]) -> MapFetcher {
        MapFetcher(
            pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        )
    }

    const H1: &str = "1111111111111111111111111111111111111111111111111111111111111111";
    const H2: &str = "2222222222222222222222222222222222222222222222222222222222222222";
    const GH: &str = "https://github.com/o/r/releases/download/v1/file.iso";

    #[test]
    fn parser_edge_cases() {
        let f = "file.iso";
        assert_eq!(
            parse_sum_file(&format!("{}  {f}\r\n", H1.to_uppercase()), f).as_deref(),
            Some(H1)
        );
        assert_eq!(
            parse_sum_file(&format!("sha256:{H1}  {f}\n"), f).as_deref(),
            Some(H1)
        );
        assert_eq!(
            parse_sum_file(&format!("  {H1} *{f}\n"), f).as_deref(),
            Some(H1)
        );
        assert_eq!(
            parse_sum_file(&format!("{H1}  my file.iso\n"), "my file.iso").as_deref(),
            Some(H1)
        );
        assert_eq!(parse_sum_file(&format!("{H1}  other.iso\n"), f), None);
        assert_eq!(parse_sum_file(&format!("{}  {f}\n", &H1[..63]), f), None);
        assert_eq!(parse_sum_file(&format!("{H1}zz  {f}\n"), f), None);
        assert_eq!(
            parse_sum_file(&format!("{H1}  {f}\n{H2}  {f}\n"), f).as_deref(),
            Some(H1)
        );
    }

    #[test]
    fn github_digest_wins_over_sum_files() {
        let api = "https://api.github.com/repos/o/r/releases";
        let f = map(&[
            (
                api,
                &format!(r#"[{{"assets":[{{"name":"file.iso","digest":"sha256:{H1}"}}]}}]"#),
            ),
            (
                "https://github.com/o/r/releases/download/v1/SHA256SUMS",
                &format!("{H2}  file.iso\n"),
            ),
        ]);
        assert_eq!(resolve_with(&f, GH).unwrap().0, H1);
    }

    #[test]
    fn github_sha256_asset_when_no_digest() {
        let api = "https://api.github.com/repos/o/r/releases";
        // Deliberately not the same-dir candidate URL, so only the release-asset
        // branch (resolve_github -> f.fetch) can produce this answer.
        let asset = "https://github.com/o/r/releases/download/v1/checksums/file.iso.sha256";
        let f = map(&[
            (
                api,
                &format!(
                    r#"[{{"assets":[{{"name":"file.iso","browser_download_url":"{GH}"}},{{"name":"file.iso.sha256","browser_download_url":"{asset}"}}]}}]"#
                ),
            ),
            (asset, &format!("{H1}  file.iso\n")),
        ]);
        assert_eq!(resolve_with(&f, GH).unwrap().0, H1);
    }

    #[test]
    fn falls_back_to_same_dir_sum_file() {
        let f = map(&[(
            "https://example.com/dir/SHA256SUMS",
            &format!("{H2}  file.iso\n"),
        )]);
        let r = resolve_with(&f, "https://example.com/dir/file.iso").unwrap();
        assert_eq!(r.0, H2);
        assert!(r.1.ends_with("SHA256SUMS"));
    }

    #[test]
    fn no_false_match_when_sum_lists_other_file() {
        let f = map(&[(
            "https://example.com/dir/SHA256SUMS",
            &format!("{H2}  other.iso\n"),
        )]);
        assert_eq!(resolve_with(&f, "https://example.com/dir/file.iso"), None);
    }

    #[test]
    fn github_api_garbage_falls_back() {
        let api = "https://api.github.com/repos/o/r/releases";
        let f = map(&[
            (api, "<html>rate limited</html>"),
            (
                "https://github.com/o/r/releases/download/v1/file.iso.sha256",
                &format!("{H1}  file.iso\n"),
            ),
        ]);
        assert_eq!(resolve_with(&f, GH).unwrap().0, H1);
    }

    // Live checks (opt-in): cargo test -- --ignored
    #[test]
    #[ignore]
    fn live_systemrescue() {
        let r = resolve(
            "https://fastly-cdn.system-rescue.org/releases/13.04/systemrescue-13.04-amd64.iso",
        );
        assert_eq!(
            r.unwrap().0,
            "0bceef177de6a39b7088a2625ab9100b953470d02948a03fe81f5ee9dba68938"
        );
    }

    #[test]
    #[ignore]
    fn live_github_digest() {
        let r = resolve(
            "https://github.com/anefzaoui/misterdownloadmanager/releases/download/v0.6.0/MisterDownloadManager-0.6.0-linux-x86_64.deb",
        );
        assert!(r.is_some());
    }

    #[test]
    fn parse_common_formats() {
        let f = "linuxmint-27-cinnamon-64bit.iso";
        let h = "ec7a7bf20016d2fcc571f3ab677a153086d190c2a956fd15d85e822f48aabbec";
        assert_eq!(
            parse_sum_file(&format!("{h}  {f}\n"), f).as_deref(),
            Some(h)
        );
        assert_eq!(
            parse_sum_file(&format!("{h} *{f}\n"), f).as_deref(),
            Some(h)
        );
        assert_eq!(
            parse_sum_file(&format!("SHA256 ({f}) = {}\n", h.to_uppercase()), f).as_deref(),
            Some(h)
        );
        // wrong file / comment / junk
        assert_eq!(parse_sum_file(&format!("{h}  other.iso\n"), f), None);
        assert_eq!(parse_sum_file(&format!("# {h}  {f}\n"), f), None);
        assert_eq!(parse_sum_file("not-a-hash  x\n", "x"), None);
    }

    #[test]
    fn url_helpers() {
        assert_eq!(filename_of("https://a/b/file.iso?x=1"), "file.iso");
        assert_eq!(dir_of("https://a/b/file.iso?x=1"), "https://a/b/");
        assert_eq!(
            github_repo("https://github.com/o/r/releases/download/v1/f.iso"),
            Some(("o".into(), "r".into()))
        );
        assert_eq!(github_repo("https://example.com/o/r"), None);
    }
}
