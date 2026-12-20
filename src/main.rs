mod app;
mod aria2;
mod checksum;
mod model;
mod tray;
mod vlog;

use std::time::{Duration, Instant};

fn main() -> eframe::Result {
    app::mark_start();
    let args: Vec<String> = std::env::args().collect();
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
                return eframe::Result::Err(eframe::Error::AppCreation(std::io::Error::other("no checksum").into()));
            }
        }
    }
    if let Some(pos) = args.iter().position(|a| a == "--selftest") {
        let url = args.get(pos + 1).cloned().unwrap_or_default();
        let expected = args.get(pos + 2).cloned();
        std::process::exit(selftest(&url, expected));
    }

    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([980.0, 620.0])
            .with_title("qget"),
        ..Default::default()
    };
    eframe::run_native(
        "qget",
        opts,
        Box::new(|cc| Ok(Box::new(app::QgetApp::new(cc)))),
    )
}

/// Headless integration test: start aria2, download `url`, wait, optionally verify hash.
fn selftest(url: &str, expected: Option<String>) -> i32 {
    if url.is_empty() {
        eprintln!("usage: qget --selftest <url> [sha256]");
        return 2;
    }
    let dir = "/tmp/opencode/qget-test";
    let _ = std::fs::create_dir_all(dir);
    let mut settings = model::Settings::default();
    settings.download_dir = dir.to_string();

    let aria = match aria2::Aria2::start(&settings) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("FAIL start aria2: {e:#}");
            return 1;
        }
    };
    let gid = match aria.add_uri(url, dir, None) {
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
        let Ok(st) = aria.tell_status(&gid) else { continue };
        let status = st.get("status").and_then(|v| v.as_str()).unwrap_or("");
        if let Some(f) = st.get("files").and_then(|f| f.get(0)) {
            if let Some(p) = f.get("path").and_then(|p| p.as_str()) {
                path = p.to_string();
            }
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
