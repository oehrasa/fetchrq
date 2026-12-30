mod app;
mod aria2;
mod checksum;
mod engine;
mod ipc;
mod model;
mod precheck;
mod services;
mod tray;
mod vlog;

#[cfg(test)]
mod perf;

use std::time::{Duration, Instant};

fn main() -> eframe::Result {
    app::mark_start();
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!(
            "fetchrq - verified download manager\n\nUsage:\n  fetchrq                          open the GUI\n  fetchrq --add <url> [sha256]     send a download to the running instance\n                                (add --no-launch to never open the GUI)\n  fetchrq --resolve <url>         discover a published checksum\n  fetchrq --selftest <url> [sha256]  headless engine test\n  fetchrq --nmhost                Firefox native messaging host"
        );
        return eframe::Result::Ok(());
    }
    if let Some(pos) = args.iter().position(|a| a == "--add") {
        let (url, checksum) = parse_add_args(&args, pos);
        if url.is_empty() {
            eprintln!("usage: fetchrq --add <url> [sha256]");
            std::process::exit(2);
        }
        let req = serde_json::json!({"cmd": "add", "url": url, "checksum": checksum}).to_string();
        let launch = !args.iter().any(|a| a == "--no-launch");
        println!("{}", forward_to_app(&req, launch));
        return eframe::Result::Ok(());
    }
    if args.iter().any(|a| a == "--nmhost") {
        std::process::exit(nmhost());
    }
    if let Some(pos) = args.iter().position(|a| a == "--resolve") {
        let url = args.get(pos + 1).cloned().unwrap_or_default();
        match checksum::resolve(&url) {
            Some((h, src)) => {
                println!("sha256={h}");
                println!("source={src}");
                return eframe::Result::Ok(());
            }
            None => {
                eprintln!("no published checksum found for {url}");
                return eframe::Result::Err(eframe::Error::AppCreation(
                    std::io::Error::other("no checksum").into(),
                ));
            }
        }
    }
    if let Some(pos) = args.iter().position(|a| a == "--selftest") {
        let url = args.get(pos + 1).cloned().unwrap_or_default();
        let expected = args.get(pos + 2).cloned();
        std::process::exit(selftest(&url, expected));
    }

    let saved = model::load_settings();
    let size = saved
        .window_size
        .map(|s| [s[0].max(800.0), s[1].max(500.0)])
        .unwrap_or([980.0, 620.0]);
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size(size)
            .with_title("fetchrq"),
        ..Default::default()
    };
    eframe::run_native(
        "fetchrq",
        opts,
        Box::new(|cc| Ok(Box::new(app::FetchrqApp::new(cc)))),
    )
}

/// Firefox native-messaging host: stdin/stdout carry `u32 LE length + JSON`.
fn nmhost() -> i32 {
    use std::io::{Read, Write};
    let mut stdin = std::io::stdin();
    loop {
        let mut len = [0u8; 4];
        if stdin.read_exact(&mut len).is_err() {
            return 0;
        }
        let n = u32::from_ne_bytes(len) as usize;
        if n == 0 || n > 1024 * 1024 {
            return 1;
        }
        let mut buf = vec![0u8; n];
        if stdin.read_exact(&mut buf).is_err() {
            return 1;
        }
        let req = String::from_utf8_lossy(&buf).to_string();
        let resp = forward_to_app(&req, true);
        let out = resp.as_bytes();
        let mut stdout = std::io::stdout();
        let _ = stdout.write_all(&(out.len() as u32).to_ne_bytes());
        let _ = stdout.write_all(out);
        let _ = stdout.flush();
    }
}

/// Parse the positional arguments following `--add`: `(url, checksum)`. The
/// checksum is the next non-flag argument, so a trailing `--no-launch` is never
/// mistaken for a hash.
fn parse_add_args(args: &[String], pos: usize) -> (String, Option<String>) {
    let url = args.get(pos + 1).cloned().unwrap_or_default();
    let checksum = args
        .iter()
        .skip(pos + 2)
        .find(|a| !a.starts_with("--"))
        .cloned();
    (url, checksum)
}

fn forward_to_app(req: &str, launch_if_needed: bool) -> String {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;

    let path = ipc::socket_path();
    let mut stream = match UnixStream::connect(&path) {
        Ok(s) => s,
        Err(_) => {
            // Start fetchrq if it isn't running, then wait briefly for its socket.
            if launch_if_needed && let Ok(exe) = std::env::current_exe() {
                let _ = std::process::Command::new(exe)
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .spawn();
            }
            let mut found = None;
            for _ in 0..50 {
                std::thread::sleep(std::time::Duration::from_millis(100));
                if let Ok(s) = UnixStream::connect(&path) {
                    found = Some(s);
                    break;
                }
            }
            match found {
                Some(s) => s,
                None => return r#"{"ok":false,"error":"fetchrq is not running"}"#.to_string(),
            }
        }
    };
    if writeln!(stream, "{req}").is_err() {
        return r#"{"ok":false,"error":"cannot send to fetchrq"}"#.to_string();
    }
    let mut line = String::new();
    let _ = BufReader::new(stream).read_line(&mut line);
    if line.trim().is_empty() {
        r#"{"ok":false,"error":"no reply from fetchrq"}"#.to_string()
    } else {
        line.trim().to_string()
    }
}

/// Headless integration test: start aria2, download `url`, wait, optionally verify hash.
fn selftest(url: &str, expected: Option<String>) -> i32 {
    if url.is_empty() {
        eprintln!("usage: fetchrq --selftest <url> [sha256]");
        return 2;
    }
    let dir = std::env::temp_dir().join("fetchrq-test");
    let _ = std::fs::create_dir_all(&dir);
    let dir = dir.to_string_lossy().to_string();
    let settings = model::Settings {
        download_dir: dir.clone(),
        ..Default::default()
    };

    let aria = match aria2::Aria2::start(&settings) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("FAIL start aria2: {e:#}");
            return 1;
        }
    };
    let gid = match aria.add_uri(url, &dir, None) {
        Ok(g) => g,
        Err(e) => {
            eprintln!("FAIL addUri: {e:#}");
            return 1;
        }
    };
    println!("added gid={gid}");
    let deadline = Instant::now() + Duration::from_secs(300);
    let mut path = String::new();
    loop {
        if Instant::now() > deadline {
            eprintln!("FAIL timeout");
            return 1;
        }
        std::thread::sleep(Duration::from_millis(300));
        let Ok(st) = aria.tell_status(&gid) else {
            continue;
        };
        let status = st.status.as_str();
        if let Some(p) = &st.file_path {
            path = p.clone();
        }
        match status {
            "complete" => break,
            "error" => {
                eprintln!("FAIL aria2 error status");
                return 1;
            }
            _ => {}
        }
    }
    let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    println!("downloaded {path} ({size} bytes)");
    if let Some(exp) = expected {
        match model::sha256_file(&path) {
            Ok(h) if h == exp.to_lowercase() => println!("CHECKSUM OK"),
            Ok(h) => {
                eprintln!("CHECKSUM FAIL: got {h} expected {exp}");
                return 1;
            }
            Err(e) => {
                eprintln!("FAIL hash: {e}");
                return 1;
            }
        }
    }
    println!("SELFTEST PASS");
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn add_args_never_treat_flags_as_checksum() {
        let a = args(&["fetchrq", "--add", "https://x/f.iso", "--no-launch"]);
        assert_eq!(parse_add_args(&a, 1), ("https://x/f.iso".into(), None));

        let a = args(&["fetchrq", "--add", "https://x/f.iso", "abc123"]);
        assert_eq!(
            parse_add_args(&a, 1),
            ("https://x/f.iso".into(), Some("abc123".into()))
        );

        let a = args(&["fetchrq", "--add", "https://x/f.iso"]);
        assert_eq!(parse_add_args(&a, 1), ("https://x/f.iso".into(), None));
    }
}
