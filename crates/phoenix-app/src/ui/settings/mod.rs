pub mod account;
pub mod nested;
pub use phoenix_settings_ui::sessions;
pub use phoenix_settings_ui::art;
pub mod authorized_apps;
pub mod connections;
use phoenix_settings_ui::rewards;
pub use phoenix_settings_ui::billing;
use phoenix_settings_ui::boost;
mod gift;
use phoenix_settings_ui::games;
mod game_media;
mod nitro;
mod pages;
pub mod personal;
pub mod subscriptions;
pub mod synced_map;
pub mod game_draft;
pub mod widget_add;
pub mod effects;
pub use phoenix_settings_ui::emoticons;
pub(crate) mod profile_editor;
pub mod collectible_picker;
pub mod collectibles;
pub use phoenix_settings_ui::profile_activity;
pub mod profile_widgets;
pub(crate) mod view;
pub(crate) mod voice;

use gpui::{Context, actions};

use crate::app::PhoenixApp;

pub use view::render;

actions!(phoenix_settings, [OpenSettings]);

pub use crate::theme::AppTheme;
pub use phoenix_backend::types::synced::{SyncedSettings, SettingsPatch};

pub use phoenix_backend::types::local_prefs::{LocalPrefs, PROTECTED_WRITES};

pub const LOCAL_THEME: &str = "theme-local";

pub const LOCAL_CLIENT_THEME: &str = "client-theme-local";

/// `LOCAL_CLIENT_THEME` value that selects the local custom theme (`LocalPrefs::custom_theme`).
pub const LOCAL_CUSTOM_THEME: u64 = 10_000;
/// Hides Nitro, Shop, Quests and gift entry points. Local only.
pub const HIDE_PROMOS: &str = "phx-hide-promos";
/// Index into `ui_fonts::CHOICES`. Local only.
pub const UI_FONT: &str = "phx-font";
/// Chat background opacity, index into `BG_OPACITY`. Local only.
pub const BG_OPACITY_PREF: &str = "phx-bg-opacity";
pub const BG_OPACITY: [f32; 5] = [0.1, 0.2, 0.35, 0.5, 0.75];

/// Fonts offered by the UI font picker: (label key, family). `None` keeps the client font.
pub const UI_FONTS: [(&str, Option<&str>); 6] = [
    ("phx.font_default", None),
    ("phx.font_yu_gothic", Some("Yu Gothic UI")),
    ("phx.font_meiryo", Some("Meiryo UI")),
    ("phx.font_biz_ud", Some("BIZ UDPGothic")),
    ("phx.font_noto_jp", Some("Noto Sans JP")),
    ("phx.font_segoe", Some("Segoe UI")),
];

pub fn ui_font_family(prefs: &Prefs) -> Option<&'static str> {
    UI_FONTS.get(prefs.local.pick(UI_FONT, 0)).and_then(|f| f.1)
}

/// Noise suppression model: 0 DeepFilterNet (default), 1-3 RNNoise normal, strong, strongest.
pub const NS_MODE: &str = "phx-ns-mode";

/// (use DeepFilterNet, RNNoise boost level) for the chosen mode.
pub fn ns_mode(prefs: &Prefs) -> (bool, u8) {
    match prefs.local.pick(NS_MODE, 0) {
        0 => (true, 0),
        1 => (false, 0),
        2 => (false, 1),
        _ => (false, 2),
    }
}

pub fn hide_promos(prefs: &Prefs) -> bool {
    prefs.local.flag(HIDE_PROMOS, false)
}

pub fn background_opacity(prefs: &Prefs) -> f32 {
    BG_OPACITY[prefs.local.pick(BG_OPACITY_PREF, 1).min(BG_OPACITY.len() - 1)]
}

pub fn client_source(prefs: &Prefs) -> Option<crate::theme::client_theme::Source> {
    use crate::theme::client_theme::{Source, by_id};
    let preset = |id: u64| u32::try_from(id).ok().and_then(by_id).map(Source::Preset);
    match prefs.local.ui.get(LOCAL_CLIENT_THEME) {
        Some(0) => None,
        Some(&LOCAL_CUSTOM_THEME) => prefs.local.custom_theme.clone().map(Source::Custom),
        Some(v) => preset(v - 1),
        None => match &prefs.synced.custom_theme {
            Some(t) => Some(Source::Custom(t.clone())),
            None => preset(*prefs.synced.proto.get("client-theme")?),
        },
    }
}

pub fn client_preset(prefs: &Prefs) -> Option<&'static crate::theme::client_theme::Preset> {
    match client_source(prefs)? {
        crate::theme::client_theme::Source::Preset(p) => Some(p),
        crate::theme::client_theme::Source::Custom(_) => None,
    }
}

pub fn effective_theme(prefs: &Prefs, os_dark: bool) -> AppTheme {
    if let Some(p) = client_preset(prefs) {
        return if p.light { AppTheme::Light } else { AppTheme::Dark };
    }
    let local = prefs.local.ui.get(LOCAL_THEME).and_then(|i| AppTheme::ALL.get(*i as usize)).copied();
    let base = match local {
        Some(t) if !prefs.local.flag("theme-devices", true) => t,
        _ => prefs.synced.theme,
    };
    if !prefs.local.flag("theme-sync", false) {
        return base;
    }
    match (os_dark, base) {
        (false, _) => AppTheme::Light,
        (true, AppTheme::Light) => AppTheme::Dark,
        (true, t) => t,
    }
}

pub use phoenix_settings_ui::state::Prefs;

pub fn load_prefs() -> Prefs {
    let local = LocalPrefs::load();
    crate::notifications::set_enabled(local.notifications_on());
    crate::sounds::sync_prefs(&local);
    crate::voice::dave_key::sync_prefs(&local);
    Prefs { synced: SyncedSettings::default(), local }
}

pub use phoenix_settings_ui::state::{NAV, Page};

pub use phoenix_settings_ui::state::SettingsState;

pub fn set_proto_bool(app: &mut PhoenixApp, id: &'static str, v: bool, cx: &mut Context<PhoenixApp>) {
    pages::set_proto_bool(app, id, v, cx);
}

pub fn open(app: &mut PhoenixApp, cx: &mut Context<PhoenixApp>) {
    if app.screen == crate::app::Screen::Main {
        app.settings = Some(SettingsState::default());
        nested::reset();
        view::reset_nav();
        account::fetch_sessions(app, cx);
        billing::fetch(app, cx);
        subscriptions::fetch(app, cx);
        authorized_apps::fetch(app, cx);
        connections::fetch(app, cx);
        boost::fetch(app, cx);
        cx.notify();
    }
}

pub fn open_action(app: &mut PhoenixApp, _: &OpenSettings, _: &mut gpui::Window, cx: &mut Context<PhoenixApp>) {
    open(app, cx);
}

pub fn on_escape(app: &mut PhoenixApp, cx: &mut Context<PhoenixApp>) -> bool {
    let Some(s) = app.settings.as_mut() else { return false };
    if widget_add::close() {
        cx.notify();
        return true;
    }
    if s.page == Page::Profiles {
        if profile_editor::on_escape(s) {
            app.settings = None;
        }
        cx.notify();
        return true;
    }
    if authorized_apps::close_confirm() {
        cx.notify();
        return true;
    }
    if s.confirm_hwaccel.is_some() {
        s.confirm_hwaccel = None;
    } else if s.show_changelog {
        s.show_changelog = false;
    } else if s.confirm_logout {
        s.confirm_logout = false;
    } else if s.open_select.is_some() {
        s.open_select = None;
    } else {
        app.settings = None;
    }
    cx.notify();
    true
}

pub fn on_ready(app: &mut PhoenixApp, cx: &mut Context<PhoenixApp>) {
    let fut = app.backend.load_settings();
    cx.spawn(async move |this, cx| {
        let res = fut.await;
        let _ = this.update(cx, |this, cx| {
            if let Ok(s) = res {
                let before = crate::i18n::locale();
                crate::i18n::set_locale(&s.locale);
                if crate::i18n::locale() != before {
                    this.people.relocalize();
                    for m in this.members.values_mut().flatten() {
                        if let Some(acts) = this.people.activities.get(&m.user) {
                            m.activity = crate::presence::summary(acts);
                        }
                    }
                }
                this.prefs.synced = s;
                this.chat.style_gen = u32::MAX;
                cx.notify();
            }
        });
    })
    .detach();
}

pub fn save(app: &mut PhoenixApp, patch: SettingsPatch, cx: &mut Context<PhoenixApp>) {
    let before = app.prefs.synced.clone();
    app.prefs.synced.apply(&patch);
    let fut = app.backend.save_settings(patch);
    cx.notify();
    cx.spawn(async move |this, cx| {
        let res = fut.await;
        let _ = this.update(cx, |this, cx| {
            match res {
                Ok(mut s) => {
                    for (k, v) in &this.prefs.synced.proto {
                        s.proto.entry(*k).or_insert(*v);
                    }
                    for (k, v) in &this.prefs.synced.rest {
                        s.rest.entry(*k).or_insert(*v);
                    }
                    crate::i18n::set_locale(&s.locale);
                    this.prefs.synced = s
                }
                Err(e) => {
                    crate::i18n::set_locale(&before.locale);
                    this.prefs.synced = before;
                    if let Some(st) = this.settings.as_mut() {
                        st.error = Some(e.0.into());
                    }
                }
            }
            cx.notify();
        });
    })
    .detach();
}

pub use phoenix_settings_ui::blocks::update_local;

pub fn local_prefs_changed(app: &mut PhoenixApp, cx: &mut Context<PhoenixApp>) {
    if app.clips.active() && !app.prefs.local.flag(crate::clips::ENABLED, false) {
        app.clips.stop();
    }
    if crate::ui::game_overlay::is_open() && !app.prefs.local.flag(crate::ui::game_overlay::ENABLED, false) {
        crate::ui::game_overlay::close(cx);
    }
    crate::notifications::set_enabled(app.prefs.local.notifications_on());
    crate::sounds::sync_prefs(&app.prefs.local);
    crate::voice::dave_key::sync_prefs(&app.prefs.local);
    app.prefs.local.save();
    cx.notify();
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn local_prefs_roundtrip_and_clamp() {
        let p = LocalPrefs { font_size: 20., zoom: 125, desktop_notifications: false, ..Default::default() };
        assert_eq!(LocalPrefs::from_json(&p.to_json()), p);
        let c = LocalPrefs::from_json(&json!({"font_size": 99, "zoom": 10}));
        assert_eq!((c.font_size, c.zoom), (24., 50));
        assert_eq!(LocalPrefs::from_json(&json!(null)), LocalPrefs::default());
    }

    #[test]
    fn patches_apply() {
        let mut s = SyncedSettings::default();
        s.apply(&SettingsPatch::Theme(AppTheme::Onyx));
        s.apply(&SettingsPatch::DeveloperMode(true));
        assert_eq!(s.theme, AppTheme::Onyx);
        assert!(s.developer_mode);
    }

    #[test]
    fn device_theme_and_local_theme() {
        let mut p = Prefs::default();
        p.synced.theme = AppTheme::Onyx;
        assert_eq!(effective_theme(&p, false), AppTheme::Onyx);
        p.local.ui.insert("theme-sync".into(), 1);
        assert_eq!(effective_theme(&p, false), AppTheme::Light);
        assert_eq!(effective_theme(&p, true), AppTheme::Onyx);
        p.synced.theme = AppTheme::Light;
        assert_eq!(effective_theme(&p, true), AppTheme::Dark);
        p.local.ui.insert("theme-sync".into(), 0);
        p.local.ui.insert(LOCAL_THEME.into(), 1);
        assert_eq!(effective_theme(&p, true), AppTheme::Light);
        p.local.ui.insert("theme-devices".into(), 0);
        assert_eq!(effective_theme(&p, true), AppTheme::Ash);
    }
}
