use crate::engine::DownloadStatus;
use crate::model::Settings;
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// `(size, ETag, Last-Modified)` from a HEAD request.
pub type RemoteMeta = (Option<u64>, Option<String>, Option<String>);

/// Ask the server for the size/ETag/Last-Modified of a URL. Used to verify a
/// resumed download still refers to the same file.
pub fn head_remote(url: &str) -> Result<RemoteMeta, String> {
    // Bound the wait: HEAD must never freeze the caller for long.
    let agent = ureq::Agent::new_with_config(
        ureq::Agent::config_builder()
            .timeout_global(Some(std::time::Duration::from_secs(8)))
            .build(),
    );
    let resp = agent.head(url).call().map_err(|e| e.to_string())?;
    let h = resp.headers();
    let get = |name: &str| {
        h.get(name)
            .and_then(|v| v.to_str().ok())
            .map(|s| s.to_string())
    };
    Ok((
        get("content-length").and_then(|s| s.parse::<u64>().ok()),
        get("etag"),
        get("last-modified"),
    ))
}

pub struct Aria2 {
    child: Child,
    port: u16,
    secret: String,
    agent: ureq::Agent,
}

impl Aria2 {
    pub fn start(settings: &Settings) -> Result<Self> {
        // Pick a free ephemeral port instead of a fixed one, so parallel
        // instances never fight over 6800.
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .and_then(|l| l.local_addr())
            .map(|a| a.port())
            .unwrap_or(6800);
        let secret = format!(
            "fetchrq{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0)
        );
        let session = crate::model::config_dir().join("aria2.session");
        crate::model::rotate_if_big(
            &crate::model::config_dir().join("aria2.log"),
            5 * 1024 * 1024,
        );
        let limit = if settings.speed_limit_kb > 0 {
            format!("{}K", settings.speed_limit_kb)
        } else {
            "0".into()
        };
        let mut cmd = Command::new("aria2c");
        cmd.args([
            "--enable-rpc",
            "--rpc-listen-all=false",
            "--rpc-allow-origin-all=false",
            "--rpc-listen-port",
            &port.to_string(),
            "--rpc-secret",
            &secret,
            "--continue=true",
            "--max-concurrent-downloads=2",
            "--file-allocation=falloc",
            "--disk-cache=32M",
            "--auto-file-renaming=false",
            "--allow-overwrite=false",
            "--summary-interval=0",
            "--connect-timeout=15",
            "--timeout=30",
            // Die together with fetchrq, even if it is killed with SIGTERM.
            "--stop-with-process",
            &std::process::id().to_string(),
            "--max-connection-per-server",
            &settings.connections.to_string(),
            "--split",
            &settings.split.to_string(),
            "--max-tries",
            &settings.max_tries.to_string(),
            "--retry-wait",
            &settings.retry_wait.to_string(),
            "--max-overall-download-limit",
            &limit,
            "--save-session",
            session.to_str().unwrap_or("/tmp/aria2.session"),
            "--save-session-interval=30",
        ]);
        if settings.debug_log {
            let log = crate::model::config_dir().join("aria2.log");
            cmd.args([
                "--log-level=debug",
                "--log",
                log.to_str().unwrap_or("/tmp/aria2.log"),
            ]);
        }
        let child = cmd
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .context("failed to start aria2c (is aria2 installed?)")?;
        let me = Self {
            child,
            port,
            secret,
            agent: ureq::Agent::new_with_defaults(),
        };
        // wait for the RPC server to come up
        for _ in 0..50 {
            if me.call("aria2.getVersion", json!([])).is_ok() {
                return Ok(me);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        bail!("aria2 RPC did not start on port {port}");
    }

    pub fn call(&self, method: &str, params: Value) -> Result<Value> {
        let mut p = vec![json!(format!("token:{}", self.secret))];
        if let Some(arr) = params.as_array() {
            p.extend(arr.iter().cloned());
        }
        let body = json!({"jsonrpc": "2.0", "id": "fetchrq", "method": method, "params": p});
        let resp = self
            .agent
            .post(&format!("http://127.0.0.1:{}/jsonrpc", self.port))
            .header("Content-Type", "application/json")
            .send(body.to_string())
            .context("aria2 RPC request failed")?;
        let text = resp.into_body().read_to_string()?;
        let v: Value = serde_json::from_str(&text)?;
        if let Some(e) = v.get("error") {
            bail!("aria2 error: {e}");
        }
        Ok(v.get("result").cloned().unwrap_or(Value::Null))
    }

    pub fn add_uri(&self, url: &str, dir: &str, checksum: Option<&str>) -> Result<String> {
        let mut opts = json!({"dir": dir, "continue": "true"});
        if let Some(c) = checksum {
            opts["checksum"] = json!(format!("sha-256={c}"));
        }
        let r = self.call("aria2.addUri", json!([[url], opts]))?;
        Ok(r.as_str().unwrap_or_default().to_string())
    }

    pub fn tell_status(&self, gid: &str) -> Result<DownloadStatus> {
        let v = self.call("aria2.tellStatus", json!([gid]))?;
        Ok(parse_status(&v))
    }
    pub fn pause(&self, gid: &str) -> Result<()> {
        self.call("aria2.pause", json!([gid]))?;
        Ok(())
    }
    pub fn unpause(&self, gid: &str) -> Result<()> {
        self.call("aria2.unpause", json!([gid]))?;
        Ok(())
    }
    pub fn remove(&self, gid: &str) -> Result<()> {
        self.call("aria2.remove", json!([gid]))?;
        Ok(())
    }
    pub fn pause_all(&self) -> Result<()> {
        self.call("aria2.pauseAll", json!([]))?;
        Ok(())
    }
    pub fn unpause_all(&self) -> Result<()> {
        self.call("aria2.unpauseAll", json!([]))?;
        Ok(())
    }
    pub fn set_speed_limit(&self, kb: u32) -> Result<()> {
        let v = if kb > 0 { format!("{kb}K") } else { "0".into() };
        self.call(
            "aria2.changeGlobalOption",
            json!([{ "max-overall-download-limit": v }]),
        )?;
        Ok(())
    }
}

impl Drop for Aria2 {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

// ---- engine traits (the UI only sees these) -------------------------------
impl crate::engine::EngineControl for Aria2 {
    fn add_uri(&self, url: &str, dir: &str, checksum: Option<&str>) -> Result<String> {
        Aria2::add_uri(self, url, dir, checksum)
    }
    fn pause(&self, gid: &str) -> Result<()> {
        Aria2::pause(self, gid)
    }
    fn unpause(&self, gid: &str) -> Result<()> {
        Aria2::unpause(self, gid)
    }
    fn remove(&self, gid: &str) -> Result<()> {
        Aria2::remove(self, gid)
    }
    fn pause_all(&self) -> Result<()> {
        Aria2::pause_all(self)
    }
    fn unpause_all(&self) -> Result<()> {
        Aria2::unpause_all(self)
    }
    fn set_speed_limit(&self, kb_per_s: u32) -> Result<()> {
        Aria2::set_speed_limit(self, kb_per_s)
    }
}

impl crate::engine::EngineStatus for Aria2 {
    fn tell_status(&self, gid: &str) -> Result<DownloadStatus> {
        Aria2::tell_status(self, gid)
    }
    fn tell_status_many(&self, gids: &[String]) -> Result<Vec<DownloadStatus>> {
        if gids.is_empty() {
            return Ok(Vec::new());
        }
        let calls: Vec<Value> = gids
            .iter()
            .map(|g| {
                serde_json::json!([{
                    "methodName": "aria2.tellStatus",
                    "params": [format!("token:{}", self.secret), g]
                }])
            })
            .collect();
        let r = Aria2::call(self, "system.multicall", serde_json::json!([calls]))?;
        Ok(r.as_array()
            .map(|a| {
                a.iter()
                    .map(|v| {
                        // multicall wraps each result as `[value]`, or returns a
                        // plain error object for an unknown gid.
                        if v.is_array() {
                            parse_status(v.get(0).unwrap_or(&Value::Null))
                        } else {
                            DownloadStatus::default()
                        }
                    })
                    .collect()
            })
            .unwrap_or_default())
    }
}

/// Convert an aria2 tellStatus JSON object into the typed status the UI uses.
fn parse_status(v: &Value) -> DownloadStatus {
    fn text(v: &Value, key: &str) -> String {
        v.get(key)
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string()
    }
    fn num(v: &Value, key: &str) -> u64 {
        v.get(key)
            .and_then(|x| x.as_str())
            .and_then(|x| x.parse::<u64>().ok())
            .unwrap_or(0)
    }
    let opt = |key: &str| {
        v.get(key)
            .and_then(|x| x.as_str())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
    };
    DownloadStatus {
        status: text(v, "status"),
        connections: v
            .get("connections")
            .and_then(|x| x.as_str())
            .and_then(|x| x.parse::<u64>().ok()),
        download_speed: num(v, "downloadSpeed"),
        completed_length: num(v, "completedLength"),
        total_length: num(v, "totalLength"),
        error_code: opt("errorCode"),
        error_message: opt("errorMessage"),
        file_path: v
            .get("files")
            .and_then(|f| f.get(0))
            .and_then(|f| f.get("path"))
            .and_then(|p| p.as_str())
            .map(|p| p.to_string()),
    }
}
