//! Reads the live Windows Phone Link Start Menu companion card (`StartMenuCompanion.json`).
use serde_json::Value;
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq)]
pub struct PhoneCompanion {
    pub name: String,
    pub connected: bool,
    pub bluetooth: bool,
    pub battery: String,
    pub screen_url: String,
    pub features: Vec<(String, String)>,
    pub recent: Vec<(String, String, String)>,
}

fn companion_path() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from)?;
    let p = base
        .join("Packages")
        .join("Microsoft.YourPhone_8wekyb3d8bbwe")
        .join("LocalState")
        .join("StartMenu")
        .join("StartMenuCompanion.json");
    p.is_file().then_some(p)
}

fn walk(v: &Value, out_texts: &mut Vec<String>, out_tips: &mut Vec<String>, out_actions: &mut Vec<(String, String)>) {
    match v {
        Value::Object(map) => {
            if map.get("type").and_then(Value::as_str) == Some("TextBlock") {
                if let Some(t) = map.get("text").and_then(Value::as_str) {
                    if !t.trim().is_empty() {
                        out_texts.push(t.trim().to_string());
                    }
                }
            }
            if let Some(tip) = map.get("tooltip").and_then(Value::as_str) {
                if !tip.trim().is_empty() {
                    out_tips.push(tip.trim().to_string());
                }
            }
            if let Some(act) = map.get("selectAction").and_then(Value::as_object) {
                let title = act.get("title").and_then(Value::as_str).unwrap_or("").trim().to_string();
                let url = act.get("url").and_then(Value::as_str).unwrap_or("").trim().to_string();
                if !url.is_empty() {
                    out_actions.push((title, url));
                }
            }
            for (k, val) in map {
                if k != "url" {
                    walk(val, out_texts, out_tips, out_actions);
                }
            }
        }
        Value::Array(arr) => {
            for item in arr {
                walk(item, out_texts, out_tips, out_actions);
            }
        }
        _ => {}
    }
}

pub fn read() -> Option<PhoneCompanion> {
    let path = companion_path()?;
    let raw = std::fs::read_to_string(path).ok()?;
    let root: Value = serde_json::from_str(&raw).ok()?;

    let mut texts = Vec::new();
    let mut tips = Vec::new();
    let mut actions = Vec::new();
    walk(&root, &mut texts, &mut tips, &mut actions);

    let speak = root.get("speak").and_then(Value::as_str).unwrap_or("");
    let name = texts
        .first()
        .cloned()
        .or_else(|| speak.split(" - ").next().map(|s| s.trim().to_string()))
        .unwrap_or_else(|| "Phone".to_string());

    let connected = tips.iter().any(|t| t.to_ascii_lowercase().contains("connected"))
        || speak.to_ascii_lowercase().contains("connected");
    let bluetooth = tips.iter().any(|t| t.to_ascii_lowercase().contains("bluetooth"));
    let battery = texts
        .iter()
        .find(|t| t.ends_with('%') && t.len() <= 4)
        .cloned()
        .unwrap_or_default();

    let screen_url = actions
        .iter()
        .find(|(t, u)| u.contains("remoting") || t.to_ascii_lowercase().contains("phone screen"))
        .map(|(_, u)| u.clone())
        .unwrap_or_else(|| "ms-phone:".to_string());

    let mut features = Vec::new();
    for label in ["Messages", "Calls", "Photos", "Send files"] {
        let key = label.to_ascii_lowercase();
        if let Some((_, u)) = actions.iter().find(|(t, u)| {
            t.to_ascii_lowercase().starts_with(&key)
                || (key == "calls" && u.contains("calling"))
                || (key == "messages" && u.contains("messages"))
                || (key == "photos" && u.contains("photos"))
                || (key == "send files" && u.contains("filetransfer"))
        }) {
            features.push((label.to_string(), u.clone()));
        }
    }

    let mut recent = Vec::new();
    if let Some(pos) = texts.iter().position(|t| t == "Recent") {
        let mut i = pos + 1;
        while i < texts.len() && recent.len() < 4 {
            let title = texts[i].clone();
            let sub = texts.get(i + 1).cloned().unwrap_or_default();
            let url = actions
                .iter()
                .find(|(t, _)| t.contains(&title))
                .map(|(_, u)| u.clone())
                .unwrap_or_else(|| "ms-phone:calling".to_string());
            recent.push((title, sub, url));
            i += 2;
        }
    }

    Some(PhoneCompanion {
        name,
        connected,
        bluetooth,
        battery,
        screen_url,
        features,
        recent,
    })
}
