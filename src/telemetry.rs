//! Local-only usage log (JSONL). Off by default. Never records pixels, note text,
//! window titles or paths; callers pass only counts, timings and enums.

use serde_json::{Map, Value, json};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{OnceLock, mpsc};

enum Msg {
    Line(String),
    Flush(mpsc::Sender<()>),
}

pub struct Telemetry {
    enabled: AtomicBool,
    max_bytes: AtomicU64,
    session: String,
    tx: mpsc::Sender<Msg>,
}

static GLOBAL: OnceLock<Telemetry> = OnceLock::new();

/// MB -> bytes without overflow on absurd config values.
fn mb_to_bytes(mb: u64) -> u64 {
    mb.saturating_mul(1024 * 1024)
}

pub fn init(dir: PathBuf, enabled: bool, max_mb: u64) {
    let _ = GLOBAL.set(Telemetry::new(dir, enabled, mb_to_bytes(max_mb)));
}

/// Record an event on the global instance; no-op before `init` or when disabled.
pub fn event(name: &str, fields: Value) {
    if let Some(t) = GLOBAL.get() {
        t.event(name, fields);
    }
}

/// Block until queued events are written (used on quit).
pub fn flush() {
    if let Some(t) = GLOBAL.get() {
        t.flush();
    }
}

pub fn set_enabled(on: bool, max_mb: u64) {
    if let Some(t) = GLOBAL.get() {
        t.enabled.store(on, Ordering::Relaxed);
        t.max_bytes.store(mb_to_bytes(max_mb), Ordering::Relaxed);
    }
}

/// Fields for a note: length only, never the text.
pub fn note_fields(text: &str) -> Value {
    json!({ "chars": text.chars().count() })
}

impl Telemetry {
    pub fn new(dir: PathBuf, enabled: bool, max_bytes: u64) -> Self {
        let (tx, rx) = mpsc::channel::<Msg>();
        std::thread::spawn(move || writer(dir, rx));
        Telemetry {
            enabled: AtomicBool::new(enabled),
            max_bytes: AtomicU64::new(max_bytes),
            session: format!("{:x}", chrono::Utc::now().timestamp_micros()),
            tx,
        }
    }

    pub fn event(&self, name: &str, fields: Value) {
        if !self.enabled.load(Ordering::Relaxed) {
            return;
        }
        let mut obj = Map::new();
        obj.insert("ts".into(), json!(chrono::Utc::now().to_rfc3339()));
        obj.insert("session".into(), json!(self.session));
        obj.insert("event".into(), json!(name));
        if let Value::Object(m) = fields {
            for (k, v) in m {
                obj.insert(k, v);
            }
        }
        // Prefix the limit so the writer can rotate without sharing state: "<max>\t<json>".
        let line = format!("{}\t{}", self.max_bytes.load(Ordering::Relaxed), Value::Object(obj));
        let _ = self.tx.send(Msg::Line(line));
    }

    /// Block until everything queued so far is on disk.
    pub fn flush(&self) {
        let (ack_tx, ack_rx) = mpsc::channel();
        if self.tx.send(Msg::Flush(ack_tx)).is_ok() {
            let _ = ack_rx.recv();
        }
    }
}

fn open(dir: &PathBuf) -> Option<File> {
    std::fs::create_dir_all(dir).ok()?;
    OpenOptions::new().create(true).append(true).open(dir.join("usage.jsonl")).ok()
}

fn writer(dir: PathBuf, rx: mpsc::Receiver<Msg>) {
    let mut file: Option<File> = None;
    for msg in rx {
        match msg {
            Msg::Flush(ack) => {
                if let Some(f) = file.as_mut() {
                    let _ = f.flush();
                }
                let _ = ack.send(());
            }
            Msg::Line(raw) => {
                let (max, json) = raw.split_once('\t').unwrap_or(("0", &raw));
                let max: u64 = max.parse().unwrap_or(0);
                if file.is_none() {
                    file = open(&dir);
                }
                let Some(f) = file.as_mut() else { continue };
                let size = f.metadata().map(|m| m.len()).unwrap_or(0);
                if max > 0 && size + json.len() as u64 + 1 > max {
                    drop(file.take());
                    // If the rename fails (locked or blocked backup name) drop the full log rather
                    // than let it grow without bound.
                    if std::fs::rename(dir.join("usage.jsonl"), dir.join("usage.1.jsonl")).is_err() {
                        let _ = std::fs::remove_file(dir.join("usage.jsonl"));
                    }
                    file = open(&dir);
                }
                if let Some(f) = file.as_mut() {
                    let _ = writeln!(f, "{json}");
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let t = Telemetry::new(dir.path().to_path_buf(), false, 1 << 20);
        t.event("capture", json!({"mode": "region"}));
        t.flush();
        assert!(!dir.path().join("usage.jsonl").exists());
    }

    #[test]
    fn enabled_writes_valid_jsonl() {
        let dir = tempfile::tempdir().unwrap();
        let t = Telemetry::new(dir.path().to_path_buf(), true, 1 << 20);
        t.event("capture", json!({"mode": "region", "ms": 12}));
        t.event("done", json!({}));
        t.flush();
        let text = std::fs::read_to_string(dir.path().join("usage.jsonl")).unwrap();
        let lines: Vec<Value> = text.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0]["event"], "capture");
        assert_eq!(lines[0]["mode"], "region");
        assert!(lines[0]["ts"].is_string() && lines[0]["session"].is_string());
    }

    #[test]
    fn rotates_past_limit() {
        let dir = tempfile::tempdir().unwrap();
        let t = Telemetry::new(dir.path().to_path_buf(), true, 300);
        for i in 0..20 {
            t.event("tick", json!({ "i": i }));
        }
        t.flush();
        assert!(dir.path().join("usage.1.jsonl").exists());
        assert!(std::fs::metadata(dir.path().join("usage.jsonl")).unwrap().len() <= 300);
    }

    #[test]
    fn huge_mb_limit_saturates() {
        assert_eq!(mb_to_bytes(10), 10 * 1024 * 1024);
        assert_eq!(mb_to_bytes(u64::MAX), u64::MAX);
    }

    #[test]
    fn failed_rename_still_bounds_the_file() {
        let dir = tempfile::tempdir().unwrap();
        // A directory in the way makes the rotation rename fail.
        std::fs::create_dir(dir.path().join("usage.1.jsonl")).unwrap();
        let t = Telemetry::new(dir.path().to_path_buf(), true, 300);
        for i in 0..40 {
            t.event("tick", json!({ "i": i }));
        }
        t.flush();
        assert!(std::fs::metadata(dir.path().join("usage.jsonl")).unwrap().len() <= 300);
    }

    #[test]
    fn note_text_never_logged() {
        let dir = tempfile::tempdir().unwrap();
        let t = Telemetry::new(dir.path().to_path_buf(), true, 1 << 20);
        t.event("note", note_fields("my secret password"));
        t.flush();
        let text = std::fs::read_to_string(dir.path().join("usage.jsonl")).unwrap();
        assert!(!text.contains("secret"));
        assert!(text.contains("\"chars\":18"));
    }
}
