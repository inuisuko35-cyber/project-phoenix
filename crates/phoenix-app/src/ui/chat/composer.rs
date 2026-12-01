pub use phoenix_chat_ui::composer::*;
use crate::automation::Tag as _;
use gpui_component::Sizable as _;

use gpui::{Context, IntoElement, KeyDownEvent, ParentElement, SharedString, Styled, Window, div, prelude::*};

use super::state::{EmojiTarget, Tray};
use crate::{
    app::PhoenixApp,
    model::Id,
    assets::Icon,
    theme::{Palette, c, fz, generated::idx, z},
    ui::icon_button,
};

fn reply_bar(app: &PhoenixApp, cx: &mut Context<PhoenixApp>) -> Option<impl IntoElement + use<>> {
    let rid = app.composing.replying_to?;
    let e = app.messages.get(&app.sel.channel?)?;
    let m = e.msgs.iter().find(|m| m.id == rid)?;
    let name = app.users.get(&m.author).map(|u| u.display_name.clone()).unwrap_or_else(|| crate::t!("common.unknown"));
    let own = m.author == app.me.id;
    let cancel = icon_button("cancel-reply", Icon::Close, super::tk(idx::INTERACTIVE_TEXT_DEFAULT), 16.);
    Some(phoenix_chat_ui::composer_bars::reply_bar(
        name,
        own,
        app.chat.reply_mention,
        cancel,
        |a: &mut PhoenixApp, cx| {
            a.chat.reply_mention = !a.chat.reply_mention;
            cx.notify();
        },
        |a: &mut PhoenixApp, cx| {
            a.composing.replying_to = None;
            cx.notify();
        },
        cx,
    ))
}

pub(super) fn upload_tray_for(app: &PhoenixApp, cx: &mut Context<PhoenixApp>) -> Option<gpui::AnyElement> {
    upload_tray(app, Tray::Chat, cx).map(IntoElement::into_any_element)
}

pub(super) fn thread_upload_tray(app: &PhoenixApp, cx: &mut Context<PhoenixApp>) -> Option<gpui::AnyElement> {
    upload_tray(app, Tray::Thread, cx).map(IntoElement::into_any_element)
}

fn upload_tray(app: &PhoenixApp, which: Tray, cx: &mut Context<PhoenixApp>) -> Option<impl IntoElement + use<>> {
    app.start_upload_previews(cx);
    let hero_ch = if which == Tray::Chat { super::announce::channel(app) } else { None };
    let files = app.tray(which);
    if files.iter().all(|f| super::announce::is_hero(hero_ch, f)) {
        return None;
    }
    let events = phoenix_chat_ui::composer_bars::TrayEvents {
        spoiler: |a: &mut PhoenixApp, which, ix, cx| a.toggle_upload_spoiler(which, ix, cx),
        edit: open_upload_edit,
        remove: |a: &mut PhoenixApp, which, ix, cx| a.remove_upload(which, ix, cx),
    };
    Some(phoenix_chat_ui::composer_bars::upload_tray(which, files.iter().enumerate().filter(|(_, f)| !super::announce::is_hero(hero_ch, f)), events, cx))
}

thread_local! {
    static ATTACH_BTN: std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>> = const { std::cell::Cell::new(None) };
}

fn can_attach(app: &PhoenixApp) -> bool {
    let guild = app.sel.channel.and_then(|ch| app.channels.get(&ch)).and_then(|c| c.guild);
    guild.is_none() || (crate::actions::has(app, guild, 1 << 15) && crate::actions::has(app, guild, 1 << 11))
}

fn attach_click(a: &mut PhoenixApp, ev: &gpui::ClickEvent, cx: &mut Context<PhoenixApp>) {
    if ev.click_count() >= 2 {
        a.chat.attach_menu = false;
        if can_attach(a) {
            a.prompt_attach(cx);
        }
    } else {
        a.chat.attach_menu = !a.chat.attach_menu;
    }
    cx.notify();
}

fn attach_menu(app: &PhoenixApp, cx: &mut Context<PhoenixApp>) -> Option<gpui::AnyElement> {
    use crate::ui::context_menu::{self, MenuItem};
    if !app.chat.attach_menu {
        return None;
    }
    let ch = app.sel.channel?;
    let b = ATTACH_BTN.with(|c| c.get())?;
    let e = cx.entity().downgrade();
    let act = |f: fn(&mut PhoenixApp, Id, &mut Window, &mut Context<PhoenixApp>)| {
        let e = e.clone();
        move |_: &gpui::ClickEvent, w: &mut Window, cx: &mut gpui::App| {
            let _ = e.update(cx, |a, cx| {
                a.chat.attach_menu = false;
                f(a, ch, w, cx);
                cx.notify();
            });
        }
    };
    let thread_ok = app
        .channels
        .get(&ch)
        .is_some_and(|c| c.guild.is_some() && matches!(c.kind, crate::model::ChannelKind::Text | crate::model::ChannelKind::Announcement));
    let attach_ok = can_attach(app);
    let mut items = Vec::new();
    if attach_ok {
        items.push(MenuItem::action(crate::t!("attach.upload"), Some(crate::icons::path("attach/file-up")), act(|a, _, _, cx| a.prompt_attach(cx))));
    }
    if attach_ok && !app.composer.read(cx).value().trim().is_empty() {
        items.push(MenuItem::action(crate::t!("attach.text_file"), Some(crate::icons::path("attach/file-up")), act(|a, _, w, cx| a.upload_text_as_file(w, cx))));
    }
    if thread_ok {
        items.push(MenuItem::action(crate::t!("attach.thread"), Some(crate::icons::path("attach/thread-plus")), act(|a, ch, w, cx| a.open_create_thread(ch, w, cx))));
    }
    let guild_permissions = app.channels.get(&ch).and_then(|c| c.guild).map(|id| app.backend.guild_permissions(id));
    if can_create_poll(app.backend.channel_permissions(ch), guild_permissions) {
        items.push(MenuItem::action(crate::t!("attach.poll"), Some(crate::icons::path("attach/poll")), act(|_, ch, w, _cx| {
            crate::actions::open_modal(crate::ui::modals::Modal::CreatePoll(crate::ui::modals::poll_create::State::new(ch)), Some(w));
        })));
    }
    items.push(MenuItem::action(crate::t!("attach.apps"), Some(crate::icons::path("apps")), act(|a, _, w, cx| {
        a.composer.update(cx, |s, cx| {
            if s.value().is_empty() {
                super::rich_input::set_value_at_end(s, "/".into(), w, cx);
            }
            s.focus(w, cx);
        });
    })));
    if let Some(me) = e.upgrade() {
        items.push(MenuItem::submenu_with_icon(crate::t!("attach.schedule"), "inbox/schedule", super::scheduled::menu_items(&me, ch)));
    }
    items.push(MenuItem::action(crate::t!("attach.voice"), Some(crate::icons::path("mic")), act(|a, _, _, cx| super::voice_message::start(a, cx))));
    let toggle = {
        let e = e.clone();
        move |ev: &gpui::MouseDownEvent, _: &mut Window, cx: &mut gpui::App| {
            cx.stop_propagation();
            let count = ev.click_count;
            let _ = e.update(cx, |a, cx| {
                a.chat.attach_menu = false;
                context_menu::reset_state();
                if count >= 2 && can_attach(a) {
                    a.prompt_attach(cx);
                }
                cx.notify();
            });
        }
    };
    let dismiss: context_menu::Dismiss = std::rc::Rc::new(move |_, cx| {
        let _ = e.update(cx, |a, cx| {
            a.chat.attach_menu = false;
            cx.notify();
        });
    });
    let pos = gpui::point(b.origin.x, b.origin.y - z(8.));
    let hit = gpui::deferred(
        gpui::anchored()
            .position(b.origin)
            .child(div().id("attach-menu-toggle").w(b.size.width).h(b.size.height).occlude().on_mouse_down(gpui::MouseButton::Left, toggle)),
    )
    .with_priority(11);
    Some(
        div()
            .child(context_menu::render_anchored(pos, gpui::Anchor::BottomLeft, items, dismiss))
            .child(hit)
            .into_any_element(),
    )
}

pub fn render(app: &PhoenixApp, window: &mut Window, cx: &mut Context<PhoenixApp>) -> gpui::AnyElement {
    if let Some(notice) = system_dm_notice(app) {
        return notice;
    }
    if let Some(notice) = blocked_dm_notice(app, cx) {
        return notice;
    }
    if let Some(ch) = super::announce::active(app, cx) {
        return super::announce::render(app, ch, window, cx);
    }
    render_text_area(app, window, cx).into_any_element()
}

pub(crate) fn channel_read_only(app: &PhoenixApp) -> bool {
    app.sel.guild.is_some_and(crate::ui::join_flow::is_lurking)
        || app.sel.channel.and_then(|c| app.nav.extras.get(&c)).is_some_and(|extra| extra.send_blocked)
}

pub(super) fn placeholder(app: &PhoenixApp) -> SharedString {
    match app.sel.channel.and_then(|c| app.channels.get(&c)) {
        Some(c) if c.guild.is_none() && crate::ui::dm_profile_panel::is_group_dm(app, c.id) => crate::t!("chat.placeholder_thread", name = c.name),
        Some(c) if c.guild.is_none() => crate::t!("chat.placeholder_dm", name = crate::ui::dm_profile_panel::channel_name(app, c)),
        Some(c) if matches!(c.kind, crate::model::ChannelKind::Voice | crate::model::ChannelKind::Stage) => {
            crate::t!("chat.placeholder_voice", name = c.name)
        }
        Some(c) if app.nav.thread_parent(c.id).is_some() => crate::t!("chat.placeholder_thread_quoted", name = c.name),
        Some(c) => crate::t!("chat.placeholder_channel", name = c.name),
        None => "".into(),
    }
}


const SYSTEM_DM_IMAGE: &str = "https://discord.com/assets/f13bb5d4ef6ec865.svg";
const SYSTEM_DM_ARTICLE: &str = "360036118732";

fn system_dm_notice(app: &PhoenixApp) -> Option<gpui::AnyElement> {
    let user = crate::ui::dm_profile_panel::peer(app)?;
    if !app.users.get(&user).is_some_and(crate::model::User::is_system) {
        return None;
    }
    let learn = crate::ui::controls::button_sm("system-dm-learn", crate::t!("chat.system_dm_learn"), crate::ui::controls::BtnKind::Secondary).on_click(|_, _, cx| {
        cx.open_url(&format!("https://support.discord.com/hc/{}/articles/{SYSTEM_DM_ARTICLE}", crate::i18n::locale().to_lowercase()))
    });
    Some(phoenix_chat_ui::composer_bars::dm_notice(Some(SYSTEM_DM_IMAGE), crate::t!("chat.system_dm_notice"), learn))
}

fn blocked_dm_notice(app: &PhoenixApp, cx: &mut Context<PhoenixApp>) -> Option<gpui::AnyElement> {
    use crate::ui::home::data::{NavRequest, RelAction, RelationshipKind};
    let user = crate::ui::dm_profile_panel::peer(app)?;
    if app.nav.relationship(user)?.kind != RelationshipKind::Blocked {
        return None;
    }
    let unblock = crate::ui::controls::button_sm("dm-unblock", crate::t!("friends.unblock"), crate::ui::controls::BtnKind::Secondary)
        .on_click(cx.listener(move |a: &mut PhoenixApp, _: &gpui::ClickEvent, _, cx| {
            a.nav.relationships.retain(|x| x.user != user);
            a.nav_request(NavRequest::Relationship { user, action: RelAction::Remove }, cx, |_, _, _| {});
            cx.notify();
        }));
    Some(phoenix_chat_ui::composer_bars::dm_notice(None, crate::t!("chat.blocked_dm"), unblock))
}

fn render_text_area(app: &PhoenixApp, window: &mut Window, cx: &mut Context<PhoenixApp>) -> impl IntoElement {
    let placeholder = placeholder(app);
    let ic = c(Palette::INTERACTIVE);
    let placeholder_empty = app.composer.read(cx).value().is_empty();
    let (remaining, show_count) = char_count(app.backend.premium_tier2(), app.composer.read(cx).value().chars().count() as i64);
    let reply = reply_bar(app, cx);
    let sched = if reply.is_none() { super::scheduled::bar(app, cx) } else { None };
    let has_banner = reply.is_some() || sched.is_some();
    let tray = upload_tray(app, Tray::Chat, cx);
    let blocked = channel_read_only(app);
    let show_send_button = should_show_send_button(app.prefs.local.flag("send-btn", false), blocked);
    let can_send = !placeholder_empty || !app.chat.uploads.is_empty();
    let placeholder = if blocked { crate::t!("chat.no_permission") } else { placeholder };
    let vbar = super::voice_message::bar(app, window, cx);
    let voice_on = vbar.is_some();
    div()
        .flex_none()
        .relative()
        .flex()
        .flex_col()
        .gap(z(8.))
        .children(attach_menu(app, cx))
        .children(super::slash::render(app, cx))
        .child(
            div().relative().px(z(crate::theme::space::xs())).mb(z(crate::theme::space::xs()))
            .child(div().absolute().top(z(-24.)).left_0().right_0().child(typing(app, window)))
            .child(
                div()
                    .tag(|| "composer".into())
                    .flex()
                    .flex_col()
                    .rounded(z(8.))
                    .border_1()
                    .border_color(super::tk(idx::BORDER_MUTED))
                    .bg(crate::theme::client_theme::fixed_bg(crate::theme::tok(idx::CHAT_BACKGROUND_DEFAULT)))
                    .relative()
                    .children(crate::theme::client_theme::fixed_layer(crate::theme::client_theme::Level::Highest, z(7.)))
                    .when(crate::ui::focus_ring::tab_focused(&gpui::Focusable::focus_handle(app.composer.read(cx), cx), window), |d| {
                        d.child(crate::ui::focus_ring::ring_box(8., 0., 0.))
                    })
                    .child(super::width_probe(&TEXT_AREA_W))
                    .children(crate::ui::autocomplete::render(app, window, cx))
                    .children(reply)
                    .children(sched)
                    .children(tray)
                    .child(
                        div()
                            .id("composer")
                            .min_h(z(56.))
                            .when(has_banner, |d| d.rounded_b(z(8.)))
                            .relative()
                            .when(show_count, |d| d.child(phoenix_chat_ui::composer_bars::char_counter(remaining)))
                            .flex()
                            .items_start()
                            .capture_key_down(cx.listener(|a, ev: &KeyDownEvent, w, cx| {
                                let k = &ev.keystroke;
                                if k.modifiers.number_of_modifiers() == 0 && super::slash::on_key(a, &k.key, w, cx) {
                                    cx.stop_propagation();
                                }
                            }))
                            .when_some(vbar, |d, bar| d.child(bar))
                            .when(!voice_on, |d| d.child(
                                div().pl(z(15.)).h(z(56.)).flex().items_center().when(blocked, |d| d.invisible()).child(div().px(z(14.)).child(
                                    div()
                                        .relative()
                                        .ml(z(-16.))
                                        .mr(z(10.))
                                        .child(
                                            crate::ui::states::composer_button("attach", Icon::Plus).on_click(cx.listener(|a, ev, _, cx| attach_click(a, ev, cx))),
                                        )
                                        .child(
                                            gpui::canvas(|b, _, _| ATTACH_BTN.with(|c| c.set(Some(b))), |_, _, _, _| ())
                                                .absolute()
                                                .top_0()
                                                .left_0()
                                                .size_full(),
                                        ),
                                )),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .relative()
                                    .pt(z(text_pad_y() - TEXT_LIFT))
                                    .pb(z(text_pad_y() + TEXT_LIFT))
                                    .text_size(fz(16.))
                                    .line_height(fz(22.))
                                    .text_color(c(Palette::TEXT_NORMAL))
                                    .child(
                                        div().mx(z(-4.)).key_context("Composer").child(
                                            gpui_component::input::Textarea::new(&app.composer)
                                                .aria_label(placeholder.clone())
                                                .token(super::rich_input::render_token)
                                                .context_menu({
                                                    let area = app.composer.clone();
                                                    move |_, w, _| {
                                                        crate::ui::extra_menus::open_textarea(&area, w);
                                                        gpui_component::native_menu::NativeMenu::new()
                                                    }
                                                })
                                                .on_paste({
                                                    let this = cx.entity().downgrade();
                                                    move |item, _, cx| this.update(cx, |a, cx| a.paste_clipboard(item, cx)).unwrap_or(false)
                                                })
                                                .appearance(false)
                                                .bordered(false)
                                                .xsmall()
                                                .text_size(fz(16.))
                                                .line_height(fz(22.))
                                                .disabled(blocked),
                                        ),
                                    )
                                    .when(placeholder_empty, |d| {
                                        d.child(
                                            div()
                                                .absolute()
                                                .top(z(text_pad_y() - TEXT_LIFT))
                                                .h(fz(22.))
                                                .left_0()
                                                .right(z(10.))
                                                .flex()
                                                .items_center()
                                                .text_color(super::tk(idx::CHANNEL_TEXT_AREA_PLACEHOLDER))
                                                .child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(crate::ui::bidi::label(placeholder))),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .when(blocked, |d| d.invisible())
                                    .mr(z(12.))
                                    .h(z(56.))
                                    .flex()
                                    .gap(z(8.))
                                    .items_center()
                                    .when(!crate::ui::settings::hide_promos(&app.prefs), |d| {
                                        d.child(crate::ui::states::composer_button_ext("gift", Icon::Gift, 20., false).on_click(cx.listener(|a, _, _, cx| {
                                            let recipient = crate::ui::dm_profile_panel::peer(a);
                                            a.open_gift_nitro(recipient, cx);
                                        })))
                                    })
                                    .when(full_buttons(), |d| {
                                        d.child(crate::ui::states::composer_button("gif", Icon::Gif).on_click(cx.listener(|a, _, w, cx| crate::ui::pickers::toggle(a, crate::ui::pickers::Tab::Gif, crate::ui::pickers::EmojiTarget::Composer, w, cx))))
                                            .child(crate::ui::states::composer_button("sticker", Icon::Sticker).on_click(cx.listener(|a, _, w, cx| crate::ui::pickers::toggle(a, crate::ui::pickers::Tab::Sticker, crate::ui::pickers::EmojiTarget::Composer, w, cx))))
                                    })
                                    .child({
                                        let emoji_open = matches!(
                                            crate::ui::pickers::open_tab(cx),
                                            Some((crate::ui::pickers::Tab::Emoji, crate::ui::pickers::EmojiTarget::Composer))
                                        );
                                        crate::ui::states::composer_button_full("emoji", Icon::Emoji, 18., true, emoji_open)
                                            .when(emoji_open, |d| d.bg(c(crate::theme::tok(idx::INTERACTIVE_BACKGROUND_SELECTED))))
                                            .on_click(cx.listener(|a, _, _, cx| a.open_emoji_picker(EmojiTarget::Composer, cx)))
                                    })
                                    .child(crate::ui::focus_ring::ring_inset(
                                        crate::ui::states::track(div().id("apps"), crate::ui::states::key(("composer-btn", "apps")))
                                            .relative()
                                            .size(z(32.))
                                            .rounded(z(8.))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .group("apps")
                                            .hover(|s| s.bg(c(crate::theme::tok(idx::INTERACTIVE_BACKGROUND_SELECTED))))
                                            .child(crate::ui::hover_icon::icon(
                                                crate::ui::states::key(("composer-btn", "apps")),
                                                crate::icons::lottie_icons::Lottie::Activities,
                                                false,
                                                20. * crate::theme::zoom(),
                                                (ic, c(crate::theme::tok(idx::INTERACTIVE_TEXT_HOVER))),
                                                || {
                                                    gpui::svg()
                                                        .path(crate::icons::path("apps"))
                                                        .size(z(20.))
                                                        .flex_none()
                                                        .text_color(ic)
                                                        .group_hover("apps", |s| s.text_color(c(crate::theme::tok(idx::INTERACTIVE_TEXT_HOVER))))
                                                        .id("g")
                                                        .group_active("apps", |s| s.text_color(c(crate::theme::tok(idx::INTERACTIVE_TEXT_ACTIVE))))
                                                        .into_any_element()
                                                },
                                            ))
                                            .child(super::app_launcher::anchor_probe())
                                            .on_click(cx.listener(|a, _, w, cx| {
                                                crate::ui::hover_icon::clicked(crate::ui::states::key(("composer-btn", "apps")));
                                                super::app_launcher::toggle(a, w, cx)
                                            })),
                                        crate::ui::states::key(("composer-btn", "apps")),
                                        8.,
                                        -4.,
                                        4.,
                                    ))
                                    .when(show_send_button, |d| {
                                        d.child(div().w(z(1.)).h(fz(22.)).bg(super::tk(idx::BORDER_NORMAL)))
                                            .child(phoenix_chat_ui::composer_bars::send_button(can_send, |a: &mut PhoenixApp, w, cx| a.submit_composer(w, cx), cx))
                                    }),
                            )),
                    ),
            ),
        )
}

fn open_upload_edit(app: &mut PhoenixApp, which: Tray, ix: usize, cx: &mut Context<PhoenixApp>) {
    use crate::ui::modals::{Field, Form, Modal};
    let Some(f) = app.tray(which).get(ix) else { return };
    let media = matches!(f.kind, super::upload_preview::Kind::Image | super::upload_preview::Kind::Gif | super::upload_preview::Kind::Video);
    let still = matches!(f.kind, super::upload_preview::Kind::Image | super::upload_preview::Kind::Gif);
    let preview = f.thumb.clone().zip(f.source).filter(|_| still).map(|(im, (w, h))| (gpui::ImageSource::from(im), w, h));
    let mut fields = vec![Field::new(crate::t!("upload.filename"), "".into(), f.name.to_string())];
    if media {
        fields.push(Field::new(crate::t!("upload.description"), crate::t!("upload.description_ph"), f.description.clone()).rows(3).max_len(1024));
    }
    crate::actions::open_modal(
        Modal::Form(Form {
            title: crate::t!("upload.modify"),
            subtitle: None,
            fields,
            choices: Vec::new(),
            choice: None,
            check: Some((crate::t!("upload.mark_spoiler"), f.spoiler)),
            submit: crate::t!("upload.save"),
            danger: false,
            preview,
            width: 480.,
            on_submit: std::rc::Rc::new(move |a: &mut PhoenixApp, v: Vec<String>, _, cx: &mut Context<PhoenixApp>| {
                let mut v = v.into_iter();
                let name = v.next().unwrap_or_default();
                let description = if media { v.next().unwrap_or_default() } else { String::new() };
                let spoiler = v.next().is_some_and(|s| s == "1") || name.trim().starts_with("SPOILER_");
                let toggle = if let Some(u) = a.tray_mut(which).and_then(|t| t.get_mut(ix)) {
                    if !name.trim().is_empty() {
                        u.name = name.trim().to_string().into();
                    }
                    u.description = description.trim().to_string();
                    u.spoiler != spoiler
                } else {
                    false
                };
                if toggle {
                    a.toggle_upload_spoiler(which, ix, cx);
                }
                cx.notify();
            }),
        }),
        None,
    );
    cx.notify();
}

fn slowmode_of(app: &PhoenixApp, ch: crate::model::Id) -> u32 {
    app.nav.extras.get(&ch).filter(|x| !x.bypass_slowmode).map_or(0, |x| x.slowmode)
}

pub fn cooldown_left(app: &PhoenixApp, ch: crate::model::Id) -> u64 {
    let secs = slowmode_of(app, ch) as u64;
    LAST_SENT.with(|m| m.borrow().get(&ch).map_or(0, |t| secs.saturating_sub(t.elapsed().as_secs())))
}

pub fn send_held(app: &PhoenixApp, ch: crate::model::Id) -> bool {
    let held = cooldown_left(app, ch) > 0;
    if held {
        emphasize_cooldown();
    }
    held
}

pub fn emphasize_cooldown() {
    EMPHASIZED.with(|e| e.set(Some(std::time::Instant::now())));
    crate::ui::shake::start(200, 2.);
}

pub fn slowmode_label(app: &PhoenixApp, ch: crate::model::Id) -> Option<SharedString> {
    let x = app.nav.extras.get(&ch).filter(|x| x.slowmode > 0)?;
    let left = cooldown_left(app, ch);
    Some(if x.bypass_slowmode {
        crate::t!("chat.slowmode_immune")
    } else if left > 0 {
        crate::voice::start_time::mark_shown();
        format_cooldown(left).into()
    } else {
        crate::t!("chat.slowmode_on")
    })
}

fn cooldown(app: &PhoenixApp) -> Option<gpui::AnyElement> {
    let ch = app.sel.channel?;
    let text = slowmode_label(app, ch)?;
    let x = app.nav.extras.get(&ch)?;
    Some(phoenix_chat_ui::composer_bars::cooldown_chip(text, emphasized(), slowmode_tip(x.slowmode)))
}

pub(super) fn typing(app: &PhoenixApp, window: &Window) -> impl IntoElement + use<> {
    let names: Vec<SharedString> = app
        .sel.channel
        .and_then(|c| app.composing.typing.get(&c).map(|v| (c, v)))
        .map(|(c, v)| v.iter().filter_map(|(u, _)| app.typing_name(c, *u)).collect())
        .unwrap_or_default();
    typing_bar(names, window, app.chat.error.clone(), cooldown(app))
}

#[cfg(test)]
mod tests {
    use super::slowmode_tip;

    #[test]
    fn slowmode_tooltip_follows_the_client_strings() {
        if crate::i18n::locale() == "fr" {
            assert!(slowmode_tip(10).ends_with("toutes les 10\u{a0}secondes."));
            assert!(slowmode_tip(60).ends_with("toutes les 1\u{a0}minute "));
            assert!(slowmode_tip(1).ends_with("toutes les secondes."));
            assert!(slowmode_tip(3725).ends_with("1\u{a0}heure 2\u{a0}minutes 5\u{a0}secondes"));
        } else {
            assert_eq!(slowmode_tip(10), "Slowmode is enabled. Members can send one message every 10 seconds.");
            assert_eq!(slowmode_tip(60), "Slowmode is enabled. Members can send one message every 1 minute ");
            assert!(slowmode_tip(7200).ends_with("every 2 hours  "));
        }
    }
}
