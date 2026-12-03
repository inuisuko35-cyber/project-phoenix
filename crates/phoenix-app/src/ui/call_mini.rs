//! Call mini window (personal build): a small always-on-top window with the people in
//! your voice call, who is speaking, and mute, deafen, disconnect and back-to-Phoenix
//! buttons. Opened from the voice panel or automatically on joining a call; it closes
//! when you leave the call and remembers where you put it.

use std::cell::Cell;

use gpui::{
    AnyWindowHandle, App, AppContext, Bounds, Context, Entity, FontWeight, MouseButton, ParentElement, Styled, Subscription, Window, WindowBounds,
    WindowKind, WindowOptions, div, point, prelude::*, px, size,
};

use crate::{
    app::{PhoenixApp, Screen},
    assets::Icon,
    theme::{c, generated::idx, tok},
    ui::icon,
};

/// Open the mini window by itself when joining a call. Local only.
pub const AUTO: &str = "phx-call-mini-auto";
const POS_X: &str = "phx-call-mini-x";
const POS_Y: &str = "phx-call-mini-y";
const W: f32 = 260.;
const H: f32 = 230.;

thread_local! {
    static HANDLE: Cell<Option<AnyWindowHandle>> = const { Cell::new(None) };
    /// Voice channel the auto-open last acted on, so closing the window by hand sticks.
    static AUTO_FOR: Cell<Option<u64>> = const { Cell::new(None) };
    /// Last on-screen position, saved when the window closes.
    static POS: Cell<Option<(f32, f32)>> = const { Cell::new(None) };
}

pub fn is_open() -> bool {
    HANDLE.with(|h| h.get().is_some())
}

fn in_call(app: &PhoenixApp) -> bool {
    app.screen == Screen::Main && app.vc.voice_channel.is_some()
}

/// Opens or closes the window (the voice panel button).
pub fn toggle(app: &mut PhoenixApp, cx: &mut Context<PhoenixApp>) {
    if is_open() {
        close(cx);
    } else if in_call(app) {
        let e = cx.entity();
        cx.defer(move |cx| open(e, cx));
    }
    cx.notify();
}

/// Called every frame: auto-open on joining a call, close on leaving it.
pub fn sync(app: &PhoenixApp, cx: &mut Context<PhoenixApp>) {
    let channel = app.vc.voice_channel.filter(|_| app.screen == Screen::Main).map(|c| c.0);
    if channel.is_none() {
        AUTO_FOR.with(|a| a.set(None));
        if is_open() {
            cx.defer(close);
        }
        return;
    }
    if AUTO_FOR.with(Cell::get) != channel {
        AUTO_FOR.with(|a| a.set(channel));
        if app.prefs.local.flag(AUTO, false) && !is_open() {
            let e = cx.entity();
            cx.defer(move |cx| open(e, cx));
        }
    }
}

fn save_position(app: &Entity<PhoenixApp>, cx: &mut App) {
    let Some((x, y)) = POS.with(Cell::get) else { return };
    app.update(cx, |a, cx| {
        crate::ui::settings::update_local(
            a,
            |p| {
                p.ui.insert(POS_X.into(), encode(x));
                p.ui.insert(POS_Y.into(), encode(y));
            },
            cx,
        )
    });
}

/// Screen coordinates can be negative on multi-monitor setups; stored with an offset.
fn encode(v: f32) -> u64 {
    (v.round() as i64 + 100_000).max(0) as u64
}

fn decode(v: u64) -> f32 {
    (v as i64 - 100_000) as f32
}

pub fn close(cx: &mut App) {
    if let Some(handle) = HANDLE.with(Cell::take) {
        let _ = handle.update(cx, |_, window, _| window.remove_window());
    }
}

fn open(app: Entity<PhoenixApp>, cx: &mut App) {
    if is_open() || !in_call(app.read(cx)) {
        return;
    }
    let panel = size(px(W), px(H));
    let saved = {
        let ui = &app.read(cx).prefs.local.ui;
        ui.get(POS_X).zip(ui.get(POS_Y)).map(|(&x, &y)| (decode(x), decode(y)))
    };
    let display = cx.primary_display();
    let bounds = match (saved, display.as_ref()) {
        (Some((x, y)), _) => Bounds { origin: point(px(x), px(y)), size: panel },
        (None, Some(d)) => {
            let b = d.bounds();
            Bounds { origin: point(b.origin.x + b.size.width - panel.width - px(24.), b.origin.y + b.size.height - panel.height - px(72.)), size: panel }
        }
        (None, None) => Bounds::centered(None, panel, cx),
    };
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: None,
        focus: false,
        kind: WindowKind::PopUp,
        is_resizable: false,
        is_minimizable: false,
        ..Default::default()
    };
    let main = app.clone();
    let result = cx.open_window(options, move |window, cx| {
        window.set_window_title("Phoenix — Call");
        let on_close = app.clone();
        window.on_window_should_close(cx, move |_, cx| {
            HANDLE.with(Cell::take);
            save_position(&on_close, cx);
            true
        });
        cx.new(|cx| {
            let refresh = cx.observe(&app, |_, _, cx| cx.notify());
            Mini { app, _refresh: refresh }
        })
    });
    match result {
        Ok(handle) => HANDLE.with(|h| h.set(Some(handle.into()))),
        Err(_) => main.update(cx, |a, cx| a.parity_toast(crate::t!("phx.mini.failed"), cx)),
    }
    main.update(cx, |_, cx| cx.notify());
}

/// Brings the main Phoenix window to the front (same as the tray's Open, which is Linux-only).
fn show_main(cx: &mut App) {
    let mini = HANDLE.with(Cell::get).map(|h| h.window_id());
    for w in cx.windows() {
        if Some(w.window_id()) != mini {
            let _ = w.update(cx, |_, window, _| window.activate_window());
        }
    }
}

struct Mini {
    app: Entity<PhoenixApp>,
    _refresh: Subscription,
}

fn round_button(id: &'static str, glyph: Icon, active: bool, danger: bool) -> gpui::Stateful<gpui::Div> {
    let bg = if danger {
        gpui::rgb(0xda373c).into()
    } else if active {
        gpui::rgba(0xda373c33).into()
    } else {
        c(tok(idx::BACKGROUND_MOD_NORMAL))
    };
    let fg = if danger { gpui::white() } else if active { c(tok(idx::STATUS_DANGER)) } else { c(tok(idx::INTERACTIVE_TEXT_DEFAULT)) };
    div()
        .id(id)
        .size(px(36.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .cursor_pointer()
        .bg(bg)
        .hover(|s| s.opacity(0.85))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(icon(glyph, 18., fg))
}

impl gpui::Render for Mini {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let origin = window.bounds().origin;
        POS.with(|p| p.set(Some((f32::from(origin.x), f32::from(origin.y)))));
        let app = self.app.read(cx);
        if !in_call(app) {
            HANDLE.with(Cell::take);
            window.remove_window();
            return div();
        }
        let ch = app.vc.voice_channel.and_then(|v| app.channels.get(&v));
        let guild = ch.and_then(|c| c.guild).and_then(|g| app.guilds.iter().find(|x| x.id == g)).map(|g| g.name.clone()).unwrap_or_default();
        let name: gpui::SharedString = ch.map(|c| crate::ui::dm_profile_panel::channel_name(app, c).to_string()).unwrap_or_default().into();
        let mut people = ch.map(|c| c.voice_users.clone()).unwrap_or_default();
        if !people.contains(&app.me.id) {
            people.push(app.me.id);
        }
        people.sort_by_cached_key(|id| (!app.voice.is_speaking(*id), crate::ui::sidebar::voice_user_name(app, *id).to_lowercase()));
        people.dedup();
        let rows: Vec<_> = people
            .iter()
            .map(|&id| {
                let speaking = app.voice.is_speaking(id);
                let flags = crate::ui::voice_panel::flags(id);
                let avatar = crate::ui::voice_panel::speaking_ring(
                    crate::ui::voice_panel::speaking_avatar(app.users.get(&id), 24., None, crate::ui::voice_panel::speaking_plays(speaking)),
                    24.,
                    speaking,
                );
                (crate::ui::sidebar::voice_user_name(app, id), avatar, flags.self_mute || flags.server_mute, flags.self_deaf || flags.server_deaf, speaking)
            })
            .collect();
        let (muted, deafened) = (app.vc.mic_muted, app.vc.deafened);
        let count = people.len();
        let header = div()
            .id("mini-header")
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(12.))
            .pt(px(10.))
            .pb(px(6.))
            .cursor_move()
            .on_mouse_down(MouseButton::Left, |_, window, _| window.start_window_move())
            .child(icon(Icon::Speaker, 16., c(tok(idx::STATUS_POSITIVE))))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(c(tok(idx::TEXT_STRONG))).whitespace_nowrap().text_ellipsis().overflow_hidden().child(name))
                    .when(!guild.is_empty(), |d| d.child(div().text_size(px(11.)).text_color(c(tok(idx::TEXT_MUTED))).whitespace_nowrap().text_ellipsis().overflow_hidden().child(guild))),
            )
            .child(div().flex_none().text_size(px(11.)).text_color(c(tok(idx::TEXT_MUTED))).child(format!("{count}")))
            .child(
                div()
                    .id("mini-close")
                    .flex_none()
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(|this, _, window, cx| {
                        HANDLE.with(Cell::take);
                        save_position(&this.app, cx);
                        window.remove_window();
                    }))
                    .child(icon(Icon::Close, 16., c(tok(idx::TEXT_MUTED)))),
            );
        let list = div().id("mini-people").flex_1().min_h_0().overflow_y_scroll().px(px(8.)).children(rows.into_iter().map(|(name, avatar, m, d, speaking)| {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(4.))
                .py(px(3.))
                .rounded(px(6.))
                .when(speaking, |r| r.bg(c(tok(idx::BACKGROUND_MOD_SUBTLE))))
                .child(avatar)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(13.))
                        .whitespace_nowrap().text_ellipsis().overflow_hidden()
                        .text_color(if speaking { c(tok(idx::TEXT_STRONG)) } else { c(tok(idx::TEXT_DEFAULT)) })
                        .child(name),
                )
                .when(m, |r| r.child(icon(Icon::MicOff, 14., c(tok(idx::TEXT_MUTED)))))
                .when(d, |r| r.child(icon(Icon::HeadphonesOff, 14., c(tok(idx::TEXT_MUTED)))))
        }));
        let controls = div()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(10.))
            .py(px(10.))
            .border_t_1()
            .border_color(c(tok(idx::BORDER_SUBTLE)))
            .child(round_button("mini-mute", if muted { Icon::MicOff } else { Icon::Mic }, muted, false).on_click(cx.listener(|this, _, _, cx| {
                this.app.update(cx, |a, cx| {
                    a.vc.mic_muted = !a.vc.mic_muted;
                    crate::voice::sync_self_state(a);
                    cx.notify();
                })
            })))
            .child(round_button("mini-deafen", if deafened { Icon::HeadphonesOff } else { Icon::Headphones }, deafened, false).on_click(cx.listener(
                |this, _, _, cx| {
                    this.app.update(cx, |a, cx| {
                        a.vc.deafened = !a.vc.deafened;
                        crate::voice::sync_self_state(a);
                        cx.notify();
                    })
                },
            )))
            .child(round_button("mini-show", Icon::Chevron, false, false).on_click(cx.listener(|_, _, _, cx| show_main(cx))))
            .child(round_button("mini-hangup", Icon::PhoneHangup, false, true).on_click(cx.listener(|this, _, _, cx| {
                this.app.update(cx, |a, cx| a.join_voice(None, cx))
            })));
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(c(tok(idx::BACKGROUND_BASE_LOWER)))
            .border_1()
            .border_color(c(tok(idx::BORDER_SUBTLE)))
            .rounded(px(10.))
            .overflow_hidden()
            .child(header)
            .child(list)
            .child(controls)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_survive_negative_coordinates() {
        for v in [0.0f32, 1234.0, -1920.0, -37.0] {
            assert_eq!(decode(encode(v)), v);
        }
    }

    #[test]
    fn size_fits_a_few_people() {
        const { assert!(H >= 200. && W >= 240.) };
    }
}
