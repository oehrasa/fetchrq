//! Discover an expected SHA-256 for a download URL from standard sources only:
//!
//! 1. official release APIs (GitHub) first - asset URL and digest in one step,
//! 2. standard checksum files next to the file (`SHA256SUMS`,
//!    `<filename>.sha256`, ...), matched by filename.
//!
//! Deliberately no HTML scraping: if neither source yields a hash, qget says
//! so (the item stays unverified) instead of guessing.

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
            if let Some((name, hash)) = rest.split_once(") = ") {
                if name.trim_end() == filename {
                    return normalize_hex(hash);
                }
            }
            continue;
        }
        let mut it = line.splitn(2, char::is_whitespace);
        let hash = it.next().unwrap_or("");
        let name = it.next().unwrap_or("").trim_start_matches('*').trim();
        if name == filename {
            if let Some(h) = normalize_hex(hash) {
                return Some(h);
            }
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

fn fetch_text(url: &str) -> Option<String> {
    let agent = ureq::Agent::new_with_defaults();
    let resp = agent.get(url).call().ok()?;
    let body = resp.into_body().read_to_string().ok()?;
    if body.len() > 4_000_000 {
        return None;
    }
    Some(body)
}

fn resolve_github(owner: &str, repo: &str, filename: &str) -> Option<(String, String)> {
    let api = format!("https://api.github.com/repos/{owner}/{repo}/releases");
    let body = fetch_text(&api)?;
    let releases: serde_json::Value = serde_json::from_str(&body).ok()?;
    for rel in releases.as_array()? {
        let assets = rel.get("assets")?.as_array()?;
        // 1a. the asset itself may carry a digest
        for a in assets {
            if a.get("name").and_then(|n| n.as_str()) == Some(filename) {
                if let Some(d) = a.get("digest").and_then(|d| d.as_str()) {
                    if let Some(h) = normalize_hex(d) {
                        return Some((h, format!("GitHub Releases API digest for {filename}")));
                    }
                }
            }
        }
        // 1b. otherwise a published .sha256 asset next to it
        for a in assets {
            let n = a.get("name").and_then(|n| n.as_str()).unwrap_or("");
            if n == format!("{filename}.sha256") || n.eq_ignore_ascii_case("SHA256SUMS") || n.eq_ignore_ascii_case("sha256sums.txt") {
                if let Some(u) = a.get("browser_download_url").and_then(|u| u.as_str()) {
                    if let Some(t) = fetch_text(u) {
                        if let Some(h) = parse_sum_file(&t, filename) {
                            return Some((h, format!("GitHub release asset {n}")));
                        }
                    }
                }
            }
        }
    }
    None
}

/// Try to discover a SHA-256 for `url`. Returns `(hash, source description)`.
pub fn resolve(url: &str) -> Option<(String, String)> {
    let name = filename_of(url);
    if name.is_empty() {
        return None;
    }
    if let Some((owner, repo)) = github_repo(url) {
        if let Some(r) = resolve_github(&owner, &repo, &name) {
            return Some(r);
        }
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
        if let Some(text) = fetch_text(&u) {
            if let Some(h) = parse_sum_file(&text, &name) {
                return Some((h, u));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_common_formats() {
        let f = "linuxmint-27-cinnamon-64bit.iso";
        let h = "ec7a7bf20016d2fcc571f3ab677a153086d190c2a956fd15d85e822f48aabbec";
        assert_eq!(parse_sum_file(&format!("{h}  {f}\n"), f).as_deref(), Some(h));
        assert_eq!(parse_sum_file(&format!("{h} *{f}\n"), f).as_deref(), Some(h));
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
        assert_eq!(github_repo("https://github.com/o/r/releases/download/v1/f.iso"), Some(("o".into(), "r".into())));
        assert_eq!(github_repo("https://example.com/o/r"), None);
    }
}
