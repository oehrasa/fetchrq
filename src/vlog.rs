//! Append-only, signed verification log.
//!
//! Every download whose SHA-256 matched is appended as one JSON line, signed
//! with a local ed25519 key and chained to the previous entry (`prev` holds the
//! hash of the previous canonical entry). Editing, reordering or removing an
//! entry breaks the chain or a signature, so `verify_log` detects tampering.

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct LogEntry {
    pub ts: String,
    pub url: String,
    pub file: String,
    pub size: u64,
    pub sha256: String,
    pub prev: String,
    pub sig: String,
}

fn canonical(e: &LogEntry) -> String {
    format!(
        "{}|{}|{}|{}|{}|{}",
        e.ts, e.url, e.file, e.size, e.sha256, e.prev
    )
}

pub fn hex(d: &[u8]) -> String {
    d.iter().map(|b| format!("{b:02x}")).collect()
}

fn chain_hash(e: &LogEntry) -> String {
    hex(&Sha256::digest(canonical(e).as_bytes()))
}

fn key_path(dir: &Path) -> PathBuf {
    dir.join("signing.key")
}

fn load_or_create_key(dir: &Path) -> Result<SigningKey, String> {
    let path = key_path(dir);
    match fs::read(&path) {
        Ok(v) if v.len() == 32 => Ok(SigningKey::from_bytes(v.as_slice().try_into().unwrap())),
        _ => {
            let mut b = [0u8; 32];
            fs::File::open("/dev/urandom")
                .and_then(|mut f| f.read_exact(&mut b))
                .map_err(|e| e.to_string())?;
            fs::write(&path, b).map_err(|e| e.to_string())?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
            }
            Ok(SigningKey::from_bytes(&b))
        }
    }
}

pub fn public_key(dir: &Path) -> Result<String, String> {
    let key = load_or_create_key(dir)?;
    let vk = VerifyingKey::from(&key);
    Ok(hex(vk.as_bytes()))
}

pub fn log_path(dir: &Path) -> PathBuf {
    dir.join("verification.log.jsonl")
}

fn read_entries(dir: &Path) -> Result<Vec<LogEntry>, String> {
    let path = log_path(dir);
    if !path.exists() {
        return Ok(Vec::new());
    }
    let text = fs::read_to_string(&path).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for (n, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        out.push(
            serde_json::from_str(line)
                .map_err(|e| format!("entry {}: invalid JSON: {e}", n + 1))?,
        );
    }
    Ok(out)
}

pub fn append_verified(
    dir: &Path,
    url: &str,
    file: &str,
    size: u64,
    sha256: &str,
) -> Result<(), String> {
    let key = load_or_create_key(dir)?;
    let prev = read_entries(dir)?
        .last()
        .map(chain_hash)
        .unwrap_or_else(|| "0".repeat(64));
    let mut e = LogEntry {
        ts: chrono::Local::now().to_rfc3339(),
        url: url.to_string(),
        file: file.to_string(),
        size,
        sha256: sha256.to_string(),
        prev,
        sig: String::new(),
    };
    e.sig = hex(&key.sign(canonical(&e).as_bytes()).to_bytes());
    let mut f = OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path(dir))
        .map_err(|e| e.to_string())?;
    writeln!(
        f,
        "{}",
        serde_json::to_string(&e).map_err(|e| e.to_string())?
    )
    .map_err(|e| e.to_string())
}

/// Walk the chain and check every signature. Returns the number of entries.
pub fn verify_log(dir: &Path) -> Result<usize, String> {
    let key = load_or_create_key(dir)?;
    let vk = VerifyingKey::from(&key);
    let entries = read_entries(dir)?;
    let mut expected_prev = "0".repeat(64);
    for (n, e) in entries.iter().enumerate() {
        if e.prev != expected_prev {
            return Err(format!("entry {}: chain broken (prev mismatch)", n + 1));
        }
        let sig_bytes: [u8; 64] = e
            .sig
            .as_bytes()
            .chunks(2)
            .map(|c| u8::from_str_radix(std::str::from_utf8(c).unwrap_or("zz"), 16).unwrap_or(0))
            .collect::<Vec<u8>>()
            .try_into()
            .map_err(|_| format!("entry {}: bad signature length", n + 1))?;
        let sig = Signature::from_bytes(&sig_bytes);
        vk.verify_strict(canonical(e).as_bytes(), &sig)
            .map_err(|_| format!("entry {}: bad signature", n + 1))?;
        expected_prev = chain_hash(e);
    }
    Ok(entries.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmpdir() -> PathBuf {
        let d = std::env::temp_dir().join(format!("fetchrq-vlog-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn append_verify_and_tamper() {
        let d = tmpdir();
        append_verified(&d, "https://x/a.iso", "/tmp/a.iso", 10, &"a".repeat(64)).unwrap();
        append_verified(&d, "https://x/b.iso", "/tmp/b.iso", 20, &"b".repeat(64)).unwrap();
        assert_eq!(verify_log(&d).unwrap(), 2);

        // tamper with the first entry's sha256 -> signature must fail
        let p = log_path(&d);
        let text = fs::read_to_string(&p)
            .unwrap()
            .replacen(&"a".repeat(64), &"c".repeat(64), 1);
        fs::write(&p, text).unwrap();
        assert!(verify_log(&d).is_err());

        let _ = fs::remove_dir_all(&d);
    }
}
