//! Local IPC for the browser connector.
//!
//! fetchrq listens on `$XDG_RUNTIME_DIR/fetchrq.sock` (mode 0600, per-user), speaking
//! newline-delimited JSON. The Firefox native-messaging host (`fetchrq --nmhost`)
//! forwards browser requests here.

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::mpsc::Sender;

/// Cap on a single request line, so a local client cannot make the reader grow
/// memory without bound.
const MAX_REQUEST_BYTES: u64 = 64 * 1024;

pub enum IpcMsg {
    Add {
        url: String,
        checksum: Option<String>,
        filename: Option<String>,
        reply: Sender<Value>,
    },
}

pub fn socket_path() -> PathBuf {
    // Prefer the user-private runtime dir. Never fall back to a shared /tmp:
    // a predictable socket in a world-writable directory is a hijack target.
    match std::env::var("XDG_RUNTIME_DIR") {
        Ok(dir) if !dir.is_empty() => PathBuf::from(dir).join("fetchrq.sock"),
        _ => crate::model::config_dir().join("fetchrq.sock"),
    }
}

pub struct IpcServer {
    pub path: PathBuf,
}

impl Drop for IpcServer {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

impl IpcServer {
    pub fn start(tx: Sender<IpcMsg>) -> Option<Self> {
        Self::start_at(socket_path(), tx)
    }

    pub fn start_at(path: PathBuf, tx: Sender<IpcMsg>) -> Option<Self> {
        // A stale socket (no listener) must be removed before binding.
        if path.exists() && UnixStream::connect(&path).is_err() {
            let _ = std::fs::remove_file(&path);
        }
        let listener = UnixListener::bind(&path).ok()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        }
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let tx = tx.clone();
                std::thread::spawn(move || handle(stream, tx));
            }
        });
        Some(Self { path })
    }
}

fn handle(stream: UnixStream, tx: Sender<IpcMsg>) {
    let Ok(reader_stream) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(reader_stream);
    let mut writer = stream;
    let mut line = String::new();
    if reader
        .by_ref()
        .take(MAX_REQUEST_BYTES)
        .read_line(&mut line)
        .is_err()
    {
        return;
    }
    let Ok(req) = serde_json::from_str::<Value>(&line) else {
        return;
    };
    let cmd = req.get("cmd").and_then(|c| c.as_str()).unwrap_or("");
    let resp = match cmd {
        "ping" => json!({"ok": true, "app": "fetchrq"}),
        "add" => {
            let (rtx, rrx) = std::sync::mpsc::channel();
            let msg = IpcMsg::Add {
                url: req
                    .get("url")
                    .and_then(|u| u.as_str())
                    .unwrap_or("")
                    .to_string(),
                checksum: req
                    .get("checksum")
                    .and_then(|c| c.as_str())
                    .map(str::to_string),
                filename: req
                    .get("filename")
                    .and_then(|c| c.as_str())
                    .map(str::to_string),
                reply: rtx,
            };
            if tx.send(msg).is_err() {
                json!({"ok": false, "error": "fetchrq app not available"})
            } else {
                rrx.recv_timeout(std::time::Duration::from_secs(10))
                    .unwrap_or_else(
                        |_| json!({"ok": false, "error": "timeout waiting for fetchrq"}),
                    )
            }
        }
        "head" => {
            let url = req.get("url").and_then(|u| u.as_str()).unwrap_or("");
            match crate::aria2::head_remote(url) {
                Ok((size, etag, lm)) => {
                    json!({"ok": true, "size": size, "etag": etag, "last_modified": lm})
                }
                Err(e) => json!({"ok": false, "error": e}),
            }
        }
        _ => json!({"ok": false, "error": "unknown command"}),
    };
    let _ = writeln!(writer, "{resp}");
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;

    fn roundtrip(path: &std::path::Path, req: &str) -> String {
        let mut c = UnixStream::connect(path).unwrap();
        writeln!(c, "{req}").unwrap();
        let mut line = String::new();
        BufReader::new(c).read_line(&mut line).unwrap();
        line
    }

    #[test]
    fn ping_over_socket() {
        let (tx, _rx) = std::sync::mpsc::channel();
        let path = std::env::temp_dir().join(format!("fetchrq-ipc-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let srv = IpcServer::start_at(path.clone(), tx).unwrap();
        let reply = roundtrip(&path, r#"{"cmd":"ping"}"#);
        assert!(
            reply.contains(r#""ok":true"#) || reply.contains(r#""ok": true"#),
            "{reply}"
        );
        drop(srv);
    }

    #[test]
    fn add_is_forwarded_to_the_app() {
        let (tx, rx) = std::sync::mpsc::channel();
        let path =
            std::env::temp_dir().join(format!("fetchrq-ipc-add-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let srv = IpcServer::start_at(path.clone(), tx).unwrap();
        let path2 = path.clone();
        let t = std::thread::spawn(move || {
            roundtrip(
                &path2,
                r#"{"cmd":"add","url":"https://x/f.iso","checksum":"abc"}"#,
            )
        });
        match rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap() {
            IpcMsg::Add {
                url,
                checksum,
                reply,
                ..
            } => {
                assert_eq!(url, "https://x/f.iso");
                assert_eq!(checksum.as_deref(), Some("abc"));
                reply
                    .send(serde_json::json!({"ok": true, "id": 7}))
                    .unwrap();
            }
        }
        let reply = t.join().unwrap();
        assert!(reply.contains("7"), "{reply}");
        drop(srv);
    }
}
