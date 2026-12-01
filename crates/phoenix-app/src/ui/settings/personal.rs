//! Personal-build appearance options: local custom colour theme, hidden promotions,
//! UI font and a chat background picture. Everything here is stored in `LocalPrefs`
//! only and never sent to Discord.

use gpui::{AnyElement, Context, FontWeight, IntoElement, ParentElement, Styled, div, prelude::*};

use super::pages::{eid, tr, title_text, desc_text};
use super::{LOCAL_CLIENT_THEME, LOCAL_CUSTOM_THEME, update_local};
use crate::{
    app::PhoenixApp,
    theme::{c, client_theme::CustomTheme, generated::idx, tok, z},
    ui::controls::{self, BtnKind},
};

type Cx<'a> = Context<'a, PhoenixApp>;

/// Colours offered in the custom theme editor.
pub const PALETTE: [u32; 24] = [
    0xFF7EB3, 0xFF4F81, 0xE03A3E, 0xFF8A3D, 0xFFC93C, 0xF5E663, //
    0xA8E063, 0x3DDC97, 0x1FAB89, 0x00B8D4, 0x7AFCFF, 0x4FC3F7, //
    0x3D7EFF, 0x5865F2, 0x7B4DFF, 0xB15DFF, 0xE58CFF, 0xF8C8DC, //
    0x8B5E3C, 0xC9A27E, 0x7D8597, 0x2F3640, 0x14141A, 0xFFFFFF,
];
const ANGLES: [f32; 8] = [0., 45., 90., 135., 180., 225., 270., 315.];
const MIXES: [(f32, &str); 4] = [(30., "phx.ct.mix_soft"), (50., "phx.ct.mix_normal"), (70., "phx.ct.mix_strong"), (85., "phx.ct.mix_max")];

pub fn default_custom() -> CustomTheme {
    CustomTheme { colors: vec![0xFF7EB3, 0x7AFCFF], angle: 135., base_mix: 50. }
}

pub fn custom_active(app: &PhoenixApp) -> bool {
    app.prefs.local.ui.get(LOCAL_CLIENT_THEME) == Some(&LOCAL_CUSTOM_THEME) && app.prefs.local.custom_theme.is_some()
}

/// Edits the local custom theme and makes it the active colour theme.
fn edit(a: &mut PhoenixApp, f: impl FnOnce(&mut CustomTheme), cx: &mut Cx) {
    update_local(
        a,
        |p| {
            let t = p.custom_theme.get_or_insert_with(default_custom);
            f(t);
            p.ui.insert(LOCAL_CLIENT_THEME.into(), LOCAL_CUSTOM_THEME);
        },
        cx,
    )
}

pub fn activate_custom(a: &mut PhoenixApp, cx: &mut Cx) {
    edit(a, |_| {}, cx)
}

fn swatch(id: String, color: Option<u32>, selected: bool) -> gpui::Stateful<gpui::Div> {
    let face = div().size_full().rounded(z(6.)).map(|d| match color {
        Some(col) => d.bg(gpui::rgb(col)).border_1().border_color(c(tok(idx::BORDER_SUBTLE))),
        None => d.border_1().border_color(c(tok(idx::BORDER_STRONG))).flex().items_center().justify_center().text_size(z(11.)).text_color(c(tok(idx::TEXT_SUBTLE))).child(tr("phx.ct.none")),
    });
    div()
        .id(eid(id))
        .relative()
        .flex_none()
        .size(z(28.))
        .cursor_pointer()
        .child(face)
        .when(selected, |d| d.child(div().absolute().top(z(-3.)).left(z(-3.)).size(z(34.)).rounded(z(8.)).border(z(2.)).border_color(c(tok(idx::BRAND_500)))))
        .hover(|s| s.opacity(0.85))
}

fn chip(id: String, label: gpui::SharedString, selected: bool) -> gpui::Stateful<gpui::Div> {
    div()
        .id(eid(id))
        .px(z(10.))
        .h(z(28.))
        .flex()
        .items_center()
        .rounded(z(6.))
        .cursor_pointer()
        .text_size(z(13.))
        .border_1()
        .map(|d| {
            if selected {
                d.bg(c(tok(idx::BACKGROUND_BRAND))).border_color(c(tok(idx::BACKGROUND_BRAND))).text_color(gpui::white())
            } else {
                d.border_color(c(tok(idx::BORDER_SUBTLE))).text_color(c(tok(idx::TEXT_DEFAULT))).hover(|s| s.bg(c(tok(idx::BACKGROUND_MOD_SUBTLE))))
            }
        })
        .child(label)
}

fn label(text: gpui::SharedString) -> gpui::Div {
    div().w(z(56.)).flex_none().text_size(z(13.)).font_weight(FontWeight::MEDIUM).text_color(c(tok(idx::TEXT_SUBTLE))).child(text)
}

pub fn custom_theme_editor(app: &PhoenixApp, cx: &mut Cx) -> AnyElement {
    let active = custom_active(app);
    let t = app.prefs.local.custom_theme.clone().unwrap_or_else(default_custom);
    let color_row = |slot: usize, optional: bool, cx: &mut Cx| {
        let current = t.colors.get(slot).copied();
        div()
            .flex()
            .items_center()
            .gap(z(8.))
            .child(label(tr(["phx.ct.color1", "phx.ct.color2", "phx.ct.color3"][slot])))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(z(6.))
                    .when(optional, |d| {
                        d.child(swatch(format!("phx-ct-{slot}-none"), None, current.is_none()).on_click(cx.listener(move |a, _, _, cx| {
                            edit(a, |t| t.colors.truncate(slot), cx)
                        })))
                    })
                    .children(PALETTE.iter().map(|&col| {
                        swatch(format!("phx-ct-{slot}-{col:06x}"), Some(col), active && current == Some(col)).on_click(cx.listener(move |a, _, _, cx| {
                            edit(
                                a,
                                |t| {
                                    while t.colors.len() < slot {
                                        let last = t.colors.last().copied().unwrap_or(col);
                                        t.colors.push(last);
                                    }
                                    if slot < t.colors.len() {
                                        t.colors[slot] = col;
                                    } else {
                                        t.colors.push(col);
                                    }
                                },
                                cx,
                            )
                        }))
                    })),
            )
    };
    let first = t.colors.first().copied().unwrap_or(0x5865F2);
    let last = t.colors.last().copied().unwrap_or(first);
    let preview = div()
        .h(z(56.))
        .w_full()
        .rounded(z(8.))
        .border_1()
        .border_color(c(tok(idx::BORDER_SUBTLE)))
        .bg(gpui::linear_gradient(t.angle, gpui::linear_color_stop(gpui::rgb(first), 0.), gpui::linear_color_stop(gpui::rgb(last), 1.)));
    div()
        .flex()
        .flex_col()
        .gap(z(12.))
        .pt(z(24.))
        .child(title_text(tr("phx.ct.title")).font_weight(FontWeight::SEMIBOLD))
        .child(desc_text(tr("phx.ct.desc")))
        .child(preview)
        .child(color_row(0, false, cx))
        .child(color_row(1, false, cx))
        .child(color_row(2, true, cx))
        .child(
            div().flex().items_center().gap(z(8.)).child(label(tr("phx.ct.angle"))).child(div().flex().flex_wrap().gap(z(6.)).children(ANGLES.iter().map(|&ang| {
                chip(format!("phx-ct-angle-{ang}"), format!("{ang}°").into(), active && (t.angle - ang).abs() < 0.5)
                    .on_click(cx.listener(move |a, _, _, cx| edit(a, |t| t.angle = ang, cx)))
            }))),
        )
        .child(
            div().flex().items_center().gap(z(8.)).child(label(tr("phx.ct.mix"))).child(div().flex().flex_wrap().gap(z(6.)).children(MIXES.iter().map(|&(mix, key)| {
                chip(format!("phx-ct-mix-{mix}"), tr(key), active && (t.base_mix - mix).abs() < 0.5)
                    .on_click(cx.listener(move |a, _, _, cx| edit(a, |t| t.base_mix = mix, cx)))
            }))),
        )
        .child(
            div()
                .flex()
                .gap(z(8.))
                .child(
                    controls::button_sm("phx-ct-use", tr(if active { "phx.ct.in_use" } else { "phx.ct.use" }), if active { BtnKind::Active } else { BtnKind::Primary })
                        .on_click(cx.listener(|a, _, _, cx| activate_custom(a, cx))),
                )
                .when(active, |d| {
                    d.child(controls::button_sm("phx-ct-off", tr("phx.ct.off"), BtnKind::Secondary).on_click(cx.listener(|a, _, _, cx| {
                        update_local(a, |p| {
                            p.ui.insert(LOCAL_CLIENT_THEME.into(), 0);
                        }, cx)
                    })))
                }),
        )
        .into_any_element()
}

/// Copies the picked picture into the config folder so the background survives the
/// original file being moved, then stores its path.
pub fn pick_background(cx: &mut Cx) {
    let rx = cx.prompt_for_paths(gpui::PathPromptOptions { files: true, directories: false, multiple: false, prompt: None });
    cx.spawn(async move |this, cx| {
        let Ok(Ok(Some(paths))) = rx.await else { return };
        let Some(src) = paths.into_iter().next() else { return };
        let stored = cx.background_executor().spawn(async move { store_background(&src) }).await;
        let Some(path) = stored else { return };
        let _ = this.update(cx, |a, cx| update_local(a, |p| p.background_image = Some(path), cx));
    })
    .detach();
}

const IMAGE_EXTS: [&str; 6] = ["png", "jpg", "jpeg", "gif", "webp", "bmp"];

fn store_background(src: &std::path::Path) -> Option<std::path::PathBuf> {
    let ext = src.extension()?.to_str()?.to_ascii_lowercase();
    if !IMAGE_EXTS.contains(&ext.as_str()) {
        return None;
    }
    let dir = phoenix_base::paths::config_file("backgrounds")?;
    std::fs::create_dir_all(&dir).ok()?;
    // A fresh name per pick, so GPUI's image cache never shows the previous picture.
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let dest = dir.join(format!("chat-{stamp}.{ext}"));
    std::fs::copy(src, &dest).ok()?;
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for e in entries.flatten() {
            if e.path() != dest {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    Some(dest)
}

pub fn background_row(app: &PhoenixApp, cx: &mut Cx) -> AnyElement {
    let current = app.prefs.local.background_image.clone();
    let name = current.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned());
    div()
        .flex()
        .flex_col()
        .gap(z(8.))
        .pt(z(20.))
        .child(title_text(tr("phx.bg")))
        .child(desc_text(tr("phx.bg_d")))
        .when_some(current.clone(), |d, path| {
            d.child(
                div()
                    .h(z(90.))
                    .w(z(160.))
                    .rounded(z(8.))
                    .overflow_hidden()
                    .border_1()
                    .border_color(c(tok(idx::BORDER_SUBTLE)))
                    .child(gpui::img(path).size_full().object_fit(gpui::ObjectFit::Cover)),
            )
        })
        .child(
            div()
                .flex()
                .gap(z(8.))
                .items_center()
                .child(controls::button_sm("phx-bg-pick", tr(if current.is_some() { "phx.bg_change" } else { "phx.bg_pick" }), BtnKind::Primary).on_click(cx.listener(|_, _, _, cx| pick_background(cx))))
                .when(current.is_some(), |d| {
                    d.child(controls::button_sm("phx-bg-clear", tr("phx.bg_clear"), BtnKind::Secondary).on_click(cx.listener(|a, _, _, cx| {
                        update_local(a, |p| p.background_image = None, cx)
                    })))
                })
                .when_some(name, |d, n| d.child(div().text_size(z(12.)).text_color(c(tok(idx::TEXT_SUBTLE))).child(n))),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_pictures_are_stored() {
        let dir = std::env::temp_dir().join("phx-bg-test");
        let _ = std::fs::create_dir_all(&dir);
        let txt = dir.join("notes.txt");
        std::fs::write(&txt, b"x").unwrap();
        assert!(store_background(&txt).is_none());
    }

    #[test]
    fn palette_has_no_duplicates() {
        let mut v = PALETTE.to_vec();
        v.sort();
        v.dedup();
        assert_eq!(v.len(), PALETTE.len());
    }
}
