//! Notification history (personal build): every notification Phoenix showed or rang, with
//! where it came from, who sent it and what it said, newest first. Kept in the config
//! folder so it survives a restart, and listed in the Inbox under Notifications.

use std::collections::VecDeque;
use std::sync::Mutex;

use serde_json::{Value, json};

use super::Target;

/// Entries kept, oldest dropped first.
pub const MAX: usize = 300;
const FILE: &str = "notification_history.json";

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// Unix time in seconds.
    pub at: i64,
    /// Sender and place, as the notification showed it ("Name (#channel, Server)").
    pub title: String,
    pub body: String,
    pub target: Target,
    /// Message id, to skip a second entry when the sound and the notification both fire.
    pub message: Option<u64>,
}

static LOG: Mutex<Option<VecDeque<Entry>>> = Mutex::new(None);
static REVISION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn with<R>(f: impl FnOnce(&mut VecDeque<Entry>) -> R) -> R {
    let mut g = LOG.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let log = g.get_or_insert_with(load);
    f(log)
}

/// Changes whenever the history changes, so a view can tell it needs a repaint.
pub fn revision() -> u64 {
    REVISION.load(std::sync::atomic::Ordering::Relaxed)
}

/// Adds an entry unless the same message is already recorded.
pub fn record(title: &str, body: &str, target: Target, message: Option<u64>) {
    let entry = Entry { at: chrono::Utc::now().timestamp(), title: title.to_owned(), body: body.to_owned(), target, message };
    let changed = with(|log| push(log, entry));
    if changed {
        REVISION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        save();
    }
}

fn push(log: &mut VecDeque<Entry>, e: Entry) -> bool {
    if e.message.is_some() && log.iter().take(50).any(|x| x.message == e.message) {
        return false;
    }
    log.push_front(e);
    log.truncate(MAX);
    true
}

/// Newest first.
pub fn entries() -> Vec<Entry> {
    with(|log| log.iter().cloned().collect())
}

pub fn clear() {
    with(VecDeque::clear);
    REVISION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    save();
}

fn target_json(t: Target) -> Value {
    match t {
        Target::Channel(c) => json!(["channel", c]),
        Target::Message(c, m) => json!(["message", c, m]),
        Target::Voice(c) => json!(["voice", c]),
        Target::Event(g, e) => json!(["event", g, e]),
        Target::Pending(u) => json!(["pending", u]),
        Target::Dm(u) => json!(["dm", u]),
    }
}

fn target_from(v: &Value) -> Option<Target> {
    let a = v.as_array()?;
    let n = |i: usize| a.get(i).and_then(Value::as_u64);
    Some(match a.first()?.as_str()? {
        "channel" => Target::Channel(n(1)?),
        "message" => Target::Message(n(1)?, n(2)?),
        "voice" => Target::Voice(n(1)?),
        "event" => Target::Event(n(1)?, n(2)?),
        "pending" => Target::Pending(n(1)?),
        "dm" => Target::Dm(n(1)?),
        _ => return None,
    })
}

pub fn to_json(log: &VecDeque<Entry>) -> Value {
    Value::Array(
        log.iter()
            .map(|e| json!({"at": e.at, "title": e.title, "body": e.body, "target": target_json(e.target), "message": e.message}))
            .collect(),
    )
}

pub fn from_json(v: &Value) -> VecDeque<Entry> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|e| {
                    Some(Entry {
                        at: e.get("at")?.as_i64()?,
                        title: e.get("title")?.as_str()?.to_owned(),
                        body: e.get("body").and_then(Value::as_str).unwrap_or_default().to_owned(),
                        target: target_from(e.get("target")?)?,
                        message: e.get("message").and_then(Value::as_u64),
                    })
                })
                .take(MAX)
                .collect()
        })
        .unwrap_or_default()
}

fn load() -> VecDeque<Entry> {
    if crate::paths::is_sandboxed() {
        return VecDeque::new();
    }
    phoenix_base::paths::config_file(FILE)
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .map(|v| from_json(&v))
        .unwrap_or_default()
}

fn save() {
    if crate::paths::is_sandboxed() {
        return;
    }
    let Some(path) = phoenix_base::paths::config_file(FILE) else { return };
    let data = with(|log| to_json(log).to_string());
    // Off the caller's thread: notifications arrive on the gateway path.
    std::thread::spawn(move || {
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, data).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(at: i64, message: Option<u64>) -> Entry {
        Entry { at, title: format!("t{at}"), body: "b".into(), target: Target::Message(1, message.unwrap_or(0)), message }
    }

    #[test]
    fn newest_first_capped_and_deduplicated_by_message() {
        let mut log = VecDeque::new();
        assert!(push(&mut log, e(1, Some(10))));
        assert!(push(&mut log, e(2, Some(11))));
        assert!(!push(&mut log, e(3, Some(10))), "sound and notification of one message");
        assert!(push(&mut log, e(4, None)));
        assert!(push(&mut log, e(5, None)), "entries without a message are always kept");
        assert_eq!(log.iter().map(|x| x.at).collect::<Vec<_>>(), [5, 4, 2, 1]);
        for i in 0..MAX as i64 + 20 {
            push(&mut log, e(100 + i, None));
        }
        assert_eq!(log.len(), MAX);
        assert_eq!(log.front().unwrap().at, 100 + MAX as i64 + 19);
    }

    #[test]
    fn round_trips_every_target() {
        let targets = [Target::Channel(1), Target::Message(2, 3), Target::Voice(4), Target::Event(5, 6), Target::Pending(7), Target::Dm(8)];
        let log: VecDeque<Entry> = targets.iter().enumerate().map(|(i, &t)| Entry { at: i as i64, title: "a".into(), body: "b".into(), target: t, message: Some(i as u64) }).collect();
        assert_eq!(from_json(&to_json(&log)), log);
        assert!(from_json(&json!([{"at": 1, "title": "x", "target": ["nope", 1]}])).is_empty());
    }
}
