use std::path::PathBuf;

use serde_json::{Value, json};

#[derive(Clone, Debug, PartialEq)]
pub struct LocalPrefs {
    pub font_size: f32,
    pub zoom: u32,
    pub desktop_notifications: bool,
    pub notification_sounds: bool,
    pub reduced_motion: bool,
    pub animate_emoji: bool,
    pub saturation: u32,
    pub minimize_to_tray: bool,
    pub beta_channel: bool,
    pub ui: std::collections::BTreeMap<String, u64>,
    pub trusted_domains: std::collections::BTreeSet<String>,
    pub trusted_protocols: std::collections::BTreeSet<String>,
    pub collapsed_in_inbox: std::collections::BTreeSet<u64>,
    pub keybinds: Vec<crate::types::keybind::Keybind>,
    pub registered_games: std::collections::BTreeSet<String>,
    pub clips_directory: Option<PathBuf>,
    /// Chat background picture, copied into the config folder. Local only.
    pub background_image: Option<PathBuf>,
    /// Colour theme built in the custom theme editor. Local only, never synced.
    pub custom_theme: Option<phoenix_theme::client_theme::CustomTheme>,
}

impl Default for LocalPrefs {
    fn default() -> Self {
        Self {
            font_size: 16.,
            zoom: 100,
            desktop_notifications: true,
            notification_sounds: true,
            reduced_motion: false,
            animate_emoji: true,
            saturation: 100,
            minimize_to_tray: true,
            beta_channel: false,
            ui: Default::default(),
            trusted_domains: Default::default(),
            trusted_protocols: Default::default(),
            collapsed_in_inbox: Default::default(),
            keybinds: Vec::new(),
            registered_games: Default::default(),
            clips_directory: None,
            background_image: None,
            custom_theme: None,
        }
    }
}

fn config_path() -> Option<PathBuf> {
    phoenix_base::paths::config_file("settings.json")
}

pub const PROTECTED_WRITES: &str = "protected-writes";

impl LocalPrefs {
    pub fn protected_writes(&self) -> bool {
        self.flag(PROTECTED_WRITES, false)
    }
    pub fn streamer_hides_info(&self) -> bool {
        self.flag("streamer", false) && self.flag("st-info", true)
    }
    pub fn notifications_on(&self) -> bool {
        self.desktop_notifications && !(self.flag("streamer", false) && self.flag("st-notifs", true))
    }
    pub fn flag(&self, id: &str, default: bool) -> bool {
        self.ui.get(id).map(|v| *v != 0).unwrap_or(default)
    }
    pub fn pick(&self, id: &str, default: usize) -> usize {
        self.ui.get(id).map(|v| *v as usize).unwrap_or(default)
    }
    pub fn from_json(v: &Value) -> Self {
        let d = Self::default();
        let f = |k: &str| v.get(k).and_then(Value::as_f64);
        let b = |k: &str, def: bool| v.get(k).and_then(Value::as_bool).unwrap_or(def);
        Self {
            clips_directory: v.get("clips_directory").and_then(Value::as_str).map(PathBuf::from).filter(|p| p.is_absolute()),
            font_size: f("font_size").map(|x| (x as f32).clamp(12., 24.)).unwrap_or(d.font_size),
            zoom: f("zoom").map(|x| (x as u32).clamp(50, 200)).unwrap_or(d.zoom),
            desktop_notifications: b("desktop_notifications", d.desktop_notifications),
            notification_sounds: b("notification_sounds", d.notification_sounds),
            reduced_motion: b("reduced_motion", d.reduced_motion),
            animate_emoji: b("animate_emoji", d.animate_emoji),
            saturation: f("saturation").map(|x| (x as u32).min(100)).unwrap_or(d.saturation),
            minimize_to_tray: b("minimize_to_tray", d.minimize_to_tray),
            beta_channel: b("beta_channel", d.beta_channel),
            ui: v
                .get("ui")
                .and_then(Value::as_object)
                .map(|o| o.iter().filter_map(|(k, v)| Some((k.clone(), v.as_u64()?))).collect())
                .unwrap_or_default(),
            registered_games: strings(v, "registered_games"),
            trusted_domains: strings(v, "trusted_domains"),
            trusted_protocols: strings(v, "trusted_protocols"),
            collapsed_in_inbox: v
                .get("collapsed_in_inbox")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(|x| x.as_u64().or_else(|| x.as_str().and_then(|s| s.parse().ok()))).collect())
                .unwrap_or_default(),
            background_image: v.get("background_image").and_then(Value::as_str).map(PathBuf::from).filter(|p| p.is_absolute()),
            custom_theme: v.get("custom_theme").and_then(|t| {
                let colors: Vec<u32> = t.get("colors")?.as_array()?.iter().filter_map(|c| u32::try_from(c.as_u64()?).ok()).map(|c| c & 0xFF_FFFF).collect();
                if colors.is_empty() {
                    return None;
                }
                let angle = t.get("angle").and_then(Value::as_f64).unwrap_or(180.) as f32;
                let base_mix = t.get("base_mix").and_then(Value::as_f64).unwrap_or(50.) as f32;
                Some(phoenix_theme::client_theme::CustomTheme { colors, angle: angle.rem_euclid(360.), base_mix: base_mix.clamp(0., 100.) })
            }),
            keybinds: v.get("keybinds").and_then(Value::as_array).map(|a| a.iter().filter_map(crate::types::keybind::Keybind::from_json).collect()).unwrap_or_default(),
        }
    }
    pub fn to_json(&self) -> Value {
        json!({
            "clips_directory": self.clips_directory,
            "font_size": self.font_size,
            "zoom": self.zoom,
            "desktop_notifications": self.desktop_notifications,
            "notification_sounds": self.notification_sounds,
            "reduced_motion": self.reduced_motion,
            "animate_emoji": self.animate_emoji,
            "saturation": self.saturation,
            "minimize_to_tray": self.minimize_to_tray,
            "beta_channel": self.beta_channel,
            "ui": self.ui,
            "registered_games": self.registered_games,
            "trusted_domains": self.trusted_domains,
            "trusted_protocols": self.trusted_protocols,
            "collapsed_in_inbox": self.collapsed_in_inbox,
            "background_image": self.background_image,
            "custom_theme": self.custom_theme.as_ref().map(|t| json!({"colors": t.colors, "angle": t.angle, "base_mix": t.base_mix})),
            "keybinds": self.keybinds.iter().map(crate::types::keybind::Keybind::to_json).collect::<Vec<_>>(),
        })
    }
    pub fn load() -> Self {
        config_path()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .map(|v| Self::from_json(&v))
            .unwrap_or_default()
    }
    pub fn save(&self) {
        let Some(p) = config_path() else { return };
        let data = serde_json::to_vec_pretty(&self.to_json()).unwrap_or_default();
        std::thread::spawn(move || write_prefs(&p, &data));
    }
    pub fn save_blocking(&self) {
        let Some(p) = config_path() else { return };
        write_prefs(&p, &serde_json::to_vec_pretty(&self.to_json()).unwrap_or_default());
    }
}

fn strings(v: &Value, key: &str) -> std::collections::BTreeSet<String> {
    v.get(key).and_then(Value::as_array).map(|a| a.iter().filter_map(|s| s.as_str().map(str::to_owned)).collect()).unwrap_or_default()
}

fn write_prefs(p: &std::path::Path, data: &[u8]) {
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tmp = p.with_extension("json.tmp");
    if std::fs::write(&tmp, data).is_ok() {
        let _ = std::fs::rename(tmp, p);
    }
}

#[cfg(test)]
mod personal_tests {
    use super::*;

    #[test]
    fn custom_theme_and_background_round_trip() {
        let mut p = LocalPrefs::default();
        p.custom_theme = Some(phoenix_theme::client_theme::CustomTheme { colors: vec![0xff7eb3, 0x7afcff], angle: 135., base_mix: 60. });
        p.background_image = Some(std::env::temp_dir().join("bg.png"));
        let back = LocalPrefs::from_json(&p.to_json());
        assert_eq!(back.custom_theme, p.custom_theme);
        assert_eq!(back.background_image, p.background_image);
    }

    #[test]
    fn bad_custom_theme_is_ignored() {
        let v = json!({"custom_theme": {"colors": []}, "background_image": "relative/path.png"});
        let p = LocalPrefs::from_json(&v);
        assert!(p.custom_theme.is_none());
        assert!(p.background_image.is_none());
    }
}
