use crate::ui::tooltip::Tipped as _;
use crate::theme::z;
use crate::automation::Tag as _;
use gpui::{AnyElement, App, Context, Entity, FontWeight, IntoElement, ParentElement, SharedString, Window, div, prelude::*};
use gpui_component::input::{Input, InputState};

use crate::{
    app::PhoenixApp,
    commands::{
        FolderSync, ModAction, ParityReply, ParityRequest,
        state::{GroupDmPicker, InboxTab, ModDialog, ModKind},
    },
    model::{Id, Message},
    theme::{
        Palette, c,
        generated::idx,
        m, space, tok,
    },
    ui::{avatar, context_menu::MenuItem, home::data::RelationshipKind},
};

pub use phoenix_inbox_ui::parts::{inbox_scroll_frames, loading_spinner, sm_text_button, stick_at};
use phoenix_inbox_ui::parts::*;
pub use phoenix_backend::perms::{ADMINISTRATOR, BAN_MEMBERS, KICK_MEMBERS, MODERATE_MEMBERS, has_perm};

pub const TIMEOUTS: [(&str, u64); 6] =
    [("mod.timeout.60s", 60), ("mod.timeout.5m", 300), ("mod.timeout.10m", 600), ("mod.timeout.1h", 3600), ("mod.timeout.1d", 86_400), ("mod.timeout.1w", 604_800)];

pub const BAN_HISTORY: [(&str, u32); 7] = [
    ("mod.ban.none", 0),
    ("mod.ban.1h", 3600),
    ("mod.ban.6h", 21_600),
    ("mod.ban.12h", 43_200),
    ("mod.ban.24h", 86_400),
    ("mod.ban.3d", 259_200),
    ("mod.ban.7d", 604_800),
];

pub const BAN_DEFAULT_DELETE: u32 = 3600;

pub const BAN_REASONS: [&str; 4] = ["mod2.reason_spam", "mod2.reason_hacked", "mod2.reason_rules", "mod2.reason_other"];

pub const REASON_MAX: usize = 512;

pub fn reason_area_key(kind: ModKind) -> &'static str {
    match kind {
        ModKind::Timeout(_) => "mod-reason-timeout",
        ModKind::Kick => "mod-reason-kick",
        ModKind::Ban(_) => "mod-reason-ban",
    }
}

pub fn mod_reason(kind: ModKind, ban_pick: Option<usize>, typed: Option<&str>) -> Option<String> {
    let clip = |t: &str| t.chars().take(REASON_MAX).collect::<String>();
    let out = match kind {
        ModKind::Timeout(0) => return None,
        ModKind::Ban(_) => match ban_pick {
            Some(3) => typed.filter(|t| !t.is_empty()).map_or_else(|| "other".to_owned(), clip),
            Some(i) => crate::t!(BAN_REASONS[i.min(2)]).to_string(),
            None => String::new(),
        },
        _ => clip(typed.unwrap_or_default()),
    };
    Some(out).filter(|r| !r.trim().is_empty())
}

pub fn countdown_label(secs: i64, units: [&str; 4]) -> String {
    let s = secs.max(1);
    let (d, h, m, sec) = (s / 86_400, s / 3600 % 24, s / 60 % 60, s % 60);
    let parts: Vec<(i64, &str)> = if d > 0 { vec![(d, units[0]), (h, units[1]), (m, units[2]), (sec, units[3])] } else { vec![(h, units[1]), (m, units[2]), (sec, units[3])] };
    parts.into_iter().map(|(v, u)| format!(" {v:02}{u}")).collect()
}

thread_local! {
    static TICK_WANTED: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
    static TICKING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn keep_ticking(cx: &mut Context<PhoenixApp>) {
    TICK_WANTED.with(|w| w.set(Some(std::time::Instant::now())));
    if TICKING.with(|t| t.replace(true)) {
        return;
    }
    cx.spawn(async move |this, cx| {
        loop {
            cx.background_executor().timer(std::time::Duration::from_secs(1)).await;
            let fresh = TICK_WANTED.with(|w| w.get().is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(2500)));
            if !fresh || this.update(cx, |_, cx| cx.notify()).is_err() {
                TICKING.with(|t| t.set(false));
                break;
            }
        }
    })
    .detach();
}

const UNREADS_RETRIES: u32 = 10;

impl PhoenixApp {
    pub fn toggle_inbox(&mut self, cx: &mut Context<Self>) {
        let i = &mut self.parity.inbox;
        i.open = !i.open;
        self.parity.threads_open = false;
        if crate::ui::nav_menus::any_inbox_bell_open() {
            crate::ui::nav_menus::close_bell();
        }
        if self.parity.inbox.open {
            self.load_inbox_tab(true, cx);
        }
        cx.notify();
    }

    pub fn toggle_threads_popout(&mut self, cx: &mut Context<Self>) {
        self.parity.threads_open = !self.parity.threads_open;
        self.parity.inbox.open = false;
        if self.parity.threads_open
            && let Some(ch) = self.sel.channel
        {
            self.parity_request(ParityRequest::ArchivedThreads { channel: ch }, cx, move |a, r, _| {
                if let Ok(ParityReply::ForumPosts { posts, .. }) = r {
                    a.parity.archived_threads.insert(ch, posts);
                }
            });
            let missing: Vec<Id> = self.nav.threads.get(&ch).into_iter().flatten().map(|t| t.id).filter(|t| crate::thread_recent::get(*t).is_none()).collect();
            for t in missing {
                let fut = self.backend.load_messages(t, None, 1);
                cx.spawn(async move |this, cx| {
                    let Ok(msgs) = fut.await else { return };
                    let _ = this.update(cx, |a, cx| {
                        if let Some(m) = msgs.iter().max_by_key(|m| m.id.0) {
                            let user = a.users.get(&m.author);
                            let name = m
                                .author_nick
                                .clone()
                                .or_else(|| user.map(|u| if u.display_name.is_empty() { u.name.clone() } else { u.display_name.clone() }))
                                .unwrap_or_default();
                            let avatar = user.map(|u| u.avatar.clone()).unwrap_or(crate::model::ImageRef::Default(0));
                            crate::thread_recent::set(t, crate::thread_recent::Recent { author: m.author, name, avatar, content: m.content.clone(), ts: m.timestamp });
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
        }
        cx.notify();
    }

    pub fn close_header_popouts(&mut self, cx: &mut Context<Self>) -> bool {
        let open = self.header_popout_open();
        self.parity.inbox.open = false;
        self.parity.inbox.filter_menu = false;
        self.parity.threads_open = false;
        self.chat.pins = None;
        let bell = crate::ui::nav_menus::close_bell();
        if open || bell {
            cx.notify();
        }
        open || bell
    }

    pub fn header_popout_open(&self) -> bool {
        self.parity.inbox.open || self.parity.threads_open || self.chat.pins.is_some() || crate::ui::nav_menus::is_bell_open()
    }

    pub fn escape_header_popouts(&mut self, cx: &mut Context<Self>) -> bool {
        if self.parity.inbox.open && self.parity.inbox.filter_menu {
            self.parity.inbox.filter_menu = false;
            cx.notify();
            return true;
        }
        self.close_header_popouts(cx)
    }

    fn load_unreads(&mut self, cx: &mut Context<Self>) {
        self.build_unreads(0, cx);
    }

    fn build_unreads(&mut self, attempt: u32, cx: &mut Context<Self>) {
        use crate::ui::inbox_unreads::Kind;
        let order = crate::ui::server_bar::flat_guild_order(self);
        let entries = self.backend.inbox_unreads(&order);
        let collapsed_set = &self.prefs.local.collapsed_in_inbox;
        let i = &mut self.parity.inbox;
        i.unreads_gen += 1;
        i.unreads_loading = false;
        i.unreads = entries
            .into_iter()
            .map(|entry| {
                let collapsed = collapsed_set.contains(&entry.channel.0);
                crate::commands::state::UnreadCard { loaded: entry.kind != Kind::Messages, entry, msgs: Vec::new(), more: false, error: None, collapsed }
            })
            .collect();
        if i.unreads.is_empty() && attempt < UNREADS_RETRIES {
            let generation = i.unreads_gen;
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(std::time::Duration::from_secs(3)).await;
                let _ = this.update(cx, |a, cx| {
                    let i = &a.parity.inbox;
                    if i.open && i.tab == InboxTab::Unreads && i.unreads_gen == generation && i.unreads.is_empty() {
                        a.build_unreads(attempt + 1, cx);
                    }
                });
            })
            .detach();
        }
        self.load_next_unread(cx);
        cx.notify();
    }

    pub(crate) fn inbox_hides(&self, channel: Id) -> bool {
        crate::ui::inbox_unreads::muted_in_inbox(
            channel,
            |c| self.channels.get(&c).map(|c| (c.guild, c.parent, c.muted)),
            |g| crate::ui::nav_menus::guild_muted(self, g),
        )
    }

    pub(crate) fn inbox_mutes_changed(&mut self, cx: &mut Context<Self>) {
        let i = &self.parity.inbox;
        if !i.open || i.tab != InboxTab::Unreads {
            return;
        }
        let order = crate::ui::server_bar::flat_guild_order(self);
        let fresh: Vec<_> = self.backend.inbox_unreads(&order).into_iter().filter(|e| !self.inbox_hides(e.channel)).collect();
        let collapsed_set = &self.prefs.local.collapsed_in_inbox;
        let i = &mut self.parity.inbox;
        let current = std::mem::take(&mut i.unreads);
        i.unreads = crate::ui::inbox_unreads::merged(current, |c| c.entry.channel, fresh, |entry| {
            let collapsed = collapsed_set.contains(&entry.channel.0);
            crate::commands::state::UnreadCard { loaded: entry.kind != crate::ui::inbox_unreads::Kind::Messages, entry, msgs: Vec::new(), more: false, error: None, collapsed }
        });
        self.load_next_unread(cx);
        cx.notify();
    }

    pub(crate) fn load_next_unread(&mut self, cx: &mut Context<Self>) {
        use crate::ui::inbox_unreads::{FETCH_LIMIT, Kind, shown_messages};
        if self.parity.inbox.unreads_loading {
            return;
        }
        let Some(card) = self.parity.inbox.unreads.iter().find(|c| !c.loaded && !self.inbox_hides(c.entry.channel)) else { return };
        let entry = card.entry.clone();
        let i = &mut self.parity.inbox;
        i.unreads_loading = true;
        let generation = i.unreads_gen;
        let fut = self.backend.load_messages_at(entry.channel, crate::backend::HistoryAt::Around(entry.oldest_read), FETCH_LIMIT);
        cx.spawn(async move |this, cx| {
            let res = fut.await;
            let _ = this.update(cx, |a, cx| {
                let i = &mut a.parity.inbox;
                if i.unreads_gen != generation {
                    return;
                }
                i.unreads_loading = false;
                if let Some(card) = i.unreads.iter_mut().find(|c| c.entry.channel == entry.channel) {
                    card.loaded = true;
                    match res {
                        Ok(msgs) => {
                            (card.msgs, card.more) = shown_messages(&entry, msgs);
                        }
                        Err(e) => card.error = Some(e.0.into()),
                    }
                }
                i.unreads.retain(|c| !c.loaded || c.entry.kind != Kind::Messages || !c.msgs.is_empty() || c.error.is_some());
                cx.notify();
            });
        })
        .detach();
    }

    pub fn mark_unread_card_read(&mut self, channel: Id, cx: &mut Context<Self>) {
        self.parity.inbox.unreads.retain(|c| c.entry.channel != channel);
        self.mark_nav_read(crate::ui::nav_menus::Target::Channel(channel), cx);
    }

    pub fn mark_unread_guild_read(&mut self, guild: Id, cx: &mut Context<Self>) {
        self.parity.inbox.unreads.retain(|c| c.entry.guild != Some(guild));
        self.mark_nav_read(crate::ui::nav_menus::Target::Guild(guild), cx);
    }

    pub fn mark_all_unread_cards_read(&mut self, cx: &mut Context<Self>) {
        let ids: Vec<Id> = self.parity.inbox.unreads.iter().map(|c| c.entry.channel).collect();
        for id in ids {
            self.mark_unread_card_read(id, cx);
        }
    }

    pub fn confirm_mark_all_unreads(&mut self, cx: &mut Context<Self>) {
        crate::actions::open_modal(
            crate::ui::modals::Modal::Form(crate::ui::modals::Form {
                title: crate::t!("inbox.read_all_title"),
                subtitle: Some(crate::t!("inbox.read_all_body")),
                fields: Vec::new(),
                choices: Vec::new(),
                choice: None,
                check: None,
                submit: crate::t!("menu.mark_read"),
                danger: false,
                on_submit: std::rc::Rc::new(|a, _, _, cx| a.mark_all_unread_cards_read(cx)),
                preview: None,
                width: 440.,
            }),
            None,
        );
        cx.notify();
    }

    pub(crate) fn reload_scheduled(&mut self, cx: &mut Context<Self>) {
        if self.parity.inbox.tab == InboxTab::Scheduled {
            self.load_inbox_tab(true, cx);
        }
    }

    fn set_inbox_tab(&mut self, tab: InboxTab, cx: &mut Context<Self>) {
        self.parity.inbox.tab = tab;
        self.parity.inbox.filter_menu = false;
        self.load_inbox_tab(true, cx);
        cx.notify();
    }

    fn load_inbox_tab(&mut self, fresh: bool, cx: &mut Context<Self>) {
        let i = &mut self.parity.inbox;
        if i.loading {
            return;
        }
        let req = match i.tab {
            InboxTab::Mentions => {
                if fresh {
                    i.mentions.clear();
                    i.reached_end = false;
                }
                if i.reached_end {
                    return;
                }
                ParityRequest::Mentions {
                    before: i.mentions.last().map(|m| m.id),
                    guild: if i.this_server { self.sel.guild } else { None },
                    everyone: i.everyone,
                    roles: i.roles,
                }
            }
            InboxTab::Saved => ParityRequest::SavedMessages,
            InboxTab::Reminders => return self.load_reminders_tab(cx),
            InboxTab::History => return,
            InboxTab::Scheduled => ParityRequest::ScheduledMessages,
            InboxTab::Unreads => return self.load_unreads(cx),
        };
        i.loading = true;
        let tab = i.tab;
        let me = self.me.id;
        self.parity_request(req, cx, move |a, res, cx| {
            let i = &mut a.parity.inbox;
            i.loading = false;
            match res {
                Ok(ParityReply::Messages(msgs)) => match tab {
                    InboxTab::Mentions => {
                        i.reached_end = msgs.len() < 25;
                        i.mentions.extend(msgs);
                    }
                    InboxTab::Scheduled => {
                        i.scheduled = msgs.into_iter().map(|m| Message { author: me, ..m }).collect();
                        i.scheduled.sort_by_key(|m| std::cmp::Reverse(m.timestamp));
                    }
                    _ => i.saved = msgs,
                },
                Ok(_) => {}
                Err(e) => a.parity_toast(crate::t!("inbox.load_failed", e = e.0).to_string(), cx),
            }
        });
    }

    fn dismiss_mention(&mut self, id: Id, cx: &mut Context<Self>) {
        self.parity.inbox.mentions.retain(|m| m.id != id);
        self.parity_request(ParityRequest::DismissMention(id), cx, |_, _, _| {});
        cx.notify();
    }

    pub(crate) fn unsave(&mut self, channel: Id, id: Id, cx: &mut Context<Self>) {
        self.parity.inbox.saved.retain(|m| m.id != id);
        self.parity_request(ParityRequest::SetSaved { channel, message: id, saved: false }, cx, |_, _, _| {});
        cx.notify();
    }

    pub fn save_message(&mut self, channel: Id, id: Id, cx: &mut Context<Self>) {
        self.parity_request(ParityRequest::SetSaved { channel, message: id, saved: true }, cx, |a, r, cx| {
            if r.is_ok() {
                a.parity_toast(crate::t!("inbox.saved_toast"), cx);
            }
        });
    }

    fn jump_from_inbox(&mut self, channel: Id, id: Id, cx: &mut Context<Self>) {
        self.parity.inbox.open = false;
        if self.sel.channel != Some(channel) {
            self.select_channel(channel, cx);
        }
        self.jump_to_message(channel, id, cx);
    }

    pub fn open_moderation(&mut self, guild: Id, user: Id, kind: ModKind, cx: &mut Context<Self>) {
        crate::ui::server_pages::forget_prefix(guild, "mod-reason");
        self.parity.moderation = Some(ModDialog { guild, user, kind, ban_reason: None, open_select: None });
        cx.notify();
    }

    pub fn quick_timeout(&mut self, guild: Id, user: Id, cx: &mut Context<Self>) {
        let name = self.users.get(&user).map(|u| u.display_name.to_string()).unwrap_or_default();
        self.parity_request(ParityRequest::Moderate { guild, user, action: ModAction::Timeout(TIMEOUTS[0].1), reason: None }, cx, move |a, r, cx| match r {
            Ok(_) => a.parity_toast(crate::t!("mod2.timed_out", name = name).to_string(), cx),
            Err(_) => a.parity_toast(crate::t!("mod2.error").to_string(), cx),
        });
    }

    fn close_moderation(&mut self, cx: &mut Context<Self>) {
        if let Some(d) = self.parity.moderation.take() {
            crate::ui::server_pages::forget_prefix(d.guild, "mod-reason");
        }
        cx.notify();
    }

    fn confirm_moderation(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.parity.moderation.take() else { return };
        let action = match d.kind {
            ModKind::Timeout(s) => ModAction::Timeout(s),
            ModKind::Kick => ModAction::Kick,
            ModKind::Ban(s) => ModAction::Ban(s),
        };
        let typed = crate::ui::server_pages::area_value(d.guild, reason_area_key(d.kind), cx);
        let reason = mod_reason(d.kind, d.ban_reason, typed.as_deref());
        crate::ui::server_pages::forget_prefix(d.guild, "mod-reason");
        let name = self.users.get(&d.user).map(|u| u.display_name.to_string()).unwrap_or_default();
        self.parity_request(ParityRequest::Moderate { guild: d.guild, user: d.user, action, reason }, cx, move |a, r, cx| match r {
            Ok(_) => a.parity_toast(
                match d.kind {
                    ModKind::Timeout(0) => crate::t!("mod2.removed").to_string(),
                    ModKind::Timeout(_) => crate::t!("mod2.timed_out", name = name).to_string(),
                    ModKind::Kick => crate::t!("mod.kicked", name = name).to_string(),
                    ModKind::Ban(_) => crate::t!("mod.banned", name = name).to_string(),
                },
                cx,
            ),
            Err(e) => match d.kind {
                ModKind::Timeout(_) => a.parity_toast(crate::t!("mod2.error").to_string(), cx),
                _ => a.parity_toast(crate::t!("common.failed", e = e.0).to_string(), cx),
            },
        });
        cx.notify();
    }

    pub fn open_group_dm_picker(&mut self, cx: &mut Context<Self>) {
        self.parity.group_dm = Some(GroupDmPicker { search: None, picked: Vec::new(), sending: false, channel: None, with: Vec::new(), group: false });
        cx.notify();
    }

    pub fn open_add_to_dm(&mut self, channel: Id, cx: &mut Context<Self>) {
        let with = dm_recipients(self, channel);
        let group = crate::ui::dm_profile_panel::is_group_dm(self, channel);
        self.parity.group_dm = Some(GroupDmPicker { search: None, picked: Vec::new(), sending: false, channel: Some(channel), with, group });
        cx.notify();
    }

    fn create_group_dm(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.parity.group_dm.as_mut() else { return };
        if p.picked.is_empty() || p.sending {
            return;
        }
        if let Some(channel) = p.channel {
            let first = p.picked[0];
            self.parity.group_dm = None;
            self.blocked_write(crate::actions::guard::GuardedWrite::add_recipient(channel.0, first.0), cx);
            cx.notify();
            return;
        }
        if p.picked.len() == 1 {
            let u = p.picked[0];
            self.parity.group_dm = None;
            self.message_user(u, cx);
            return;
        }
        p.sending = true;
        let users = p.picked.clone();
        self.parity_request(ParityRequest::CreateGroupDm(users), cx, |a, r, cx| {
            a.parity.group_dm = None;
            match r {
                Ok(ParityReply::Channel(ch)) if a.channels.contains_key(&ch) => a.select_channel(ch, cx),
                Ok(ParityReply::Channel(ch)) => {
                    cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(std::time::Duration::from_millis(800)).await;
                        let _ = this.update(cx, |a, cx| a.select_channel(ch, cx));
                    })
                    .detach();
                }
                Ok(_) => {}
                Err(e) => a.parity_toast(crate::t!("inbox.group_failed", e = e.0).to_string(), cx),
            }
        });
        cx.notify();
    }

    pub fn sync_guild_folders(&mut self, cx: &mut Context<Self>) {
        let folders = folder_tree(self);
        self.action(crate::actions::ActionRequest::SaveFolders(folders), cx, |a, r, cx| {
            if let Err(e) = r {
                a.parity_toast(crate::t!("inbox.order_failed", e = e.0).to_string(), cx);
            }
        });
    }
}

pub fn folder_tree(app: &PhoenixApp) -> Vec<crate::ui::home::data::GuildFolder> {
    folder_sync(app)
        .into_iter()
        .map(|f| crate::ui::home::data::GuildFolder { id: f.id, name: f.name.map(Into::into), color: f.color, guilds: f.guilds })
        .collect()
}

pub fn folder_sync(app: &PhoenixApp) -> Vec<FolderSync> {
    let in_folders: std::collections::HashSet<Id> = app.nav.folders.iter().flat_map(|f| f.guilds.iter().copied()).collect();
    let lone = |g: Id| FolderSync { id: None, name: None, color: None, guilds: vec![g] };
    let mut out: Vec<FolderSync> = app.guilds.iter().filter(|g| !in_folders.contains(&g.id)).map(|g| lone(g.id)).collect();
    for f in &app.nav.folders {
        match f.id {
            Some(id) => out.push(FolderSync {
                id: Some(id),
                name: f.name.as_ref().map(|n| n.to_string()),
                color: f.color,
                guilds: f.guilds.clone(),
            }),
            None => out.extend(f.guilds.iter().copied().map(lone)),
        }
    }
    out
}

pub fn moderation_items(app: &PhoenixApp, user: Id, guild: Option<Id>, entity: &Entity<PhoenixApp>) -> Vec<MenuItem> {
    let Some(g) = guild else { return Vec::new() };
    let perms = app.backend.guild_permissions(g);
    let name = app.users.get(&user).map(|u| u.name.to_string()).unwrap_or_else(|| crate::t!("common.user").to_string());
    let mut items = Vec::new();
    let item = |label: String, kind: ModKind| {
        let e = entity.clone();
        MenuItem::danger(label, None, move |ev: &gpui::ClickEvent, _, cx: &mut App| {
            let quick = matches!(kind, ModKind::Timeout(s) if s > 0) && (ev.modifiers().control || ev.modifiers().platform);
            e.update(cx, |a, cx| if quick { a.quick_timeout(g, user, cx) } else { a.open_moderation(g, user, kind, cx) })
        })
    };
    if has_perm(perms, MODERATE_MEMBERS) {
        let e = entity.clone();
        items.push(MenuItem::action(crate::t!("menu.mod_view"), None, move |_, _, cx: &mut App| {
            e.update(cx, |a, cx| a.open_mod_view(g, user, cx))
        }));
    }
    if user != app.me.id && crate::actions::user::can_manage_user(app, g, user) {
        let bot = app.users.get(&user).is_some_and(|u| u.bot);
        if !bot && has_perm(perms, MODERATE_MEMBERS) && !crate::actions::user::is_admin(app, g, user) {
            if app.backend.member_timed_out(g, user) {
                items.push(item(crate::t!("mod.remove_timeout_user", name = name).to_string(), ModKind::Timeout(0)));
            } else {
                items.push(item(crate::t!("mod.timeout_user", name = name).to_string(), ModKind::Timeout(TIMEOUTS[0].1)));
            }
        }
        if has_perm(perms, KICK_MEMBERS) {
            items.push(item(crate::t!("mod.kick_user", name = name).to_string(), ModKind::Kick));
        }
        if !bot && has_perm(perms, BAN_MEMBERS) {
            items.push(item(crate::t!("mod.ban_user", name = name).to_string(), ModKind::Ban(BAN_DEFAULT_DELETE)));
        }
    }
    if !items.is_empty() {
        items.insert(0, MenuItem::Separator);
    }
    items
}


pub use phoenix_ui_kit::shadow::{low_shadow, popout_shadow, shadow_border, shadow_high, shadow_medium};













fn channel_label(app: &PhoenixApp, ch: Id) -> (SharedString, Option<SharedString>) {
    let c = app.channels.get(&ch).or_else(|| app.nav.find_thread(ch));
    let name = c.map(|c| c.name.to_string()).unwrap_or_else(|| crate::t!("common.unknown_channel").to_string());
    let guild = c.and_then(|c| c.guild).and_then(|g| app.guilds.iter().find(|x| x.id == g)).map(|g| g.name.clone());
    let category = c.and_then(|c| c.parent).and_then(|p| app.channels.get(&p)).filter(|p| p.kind == crate::model::ChannelKind::Category);
    let guild = match (guild, category) {
        (Some(g), Some(cat)) => Some(format!("{g} \u{203a} {}", cat.name).into()),
        (g, _) => g,
    };
    (name.into(), guild)
}


fn head_height(app: &PhoenixApp, ch: Id, collapsed: bool) -> gpui::Pixels {
    let text = if channel_label(app, ch).1.is_some() { z(36.) } else { z(20.) };
    z(24.) + text.max(z(32.)) + if collapsed { gpui::px(0.) } else { gpui::px(1.) }
}


fn stick(ix: usize, head_h: gpui::Pixels) -> Stick {
    let (edge, radius) = (gpui::px(1.), z(12.));
    INBOX_SCROLL.with(|h| match h.bounds_for_item(ix) {
        Some(card) => stick_at(card.top() - h.bounds().top() + h.offset().y, card.size.height, head_h, edge, radius),
        None => Stick { top: (radius - edge).max(gpui::px(0.)), ..Stick::default() },
    })
}


fn channel_head(app: &PhoenixApp, ch: Id, buttons: Vec<gpui::Stateful<gpui::Div>>, s: Stick) -> gpui::Div {
    channel_head_with(app, ch, buttons, false, 0, s)
}

fn channel_head_with(app: &PhoenixApp, ch: Id, buttons: Vec<gpui::Stateful<gpui::Div>>, collapsed: bool, mentions: u32, s: Stick) -> gpui::Div {
    let (name, guild_name) = channel_label(app, ch);
    let channel = app.channels.get(&ch).or_else(|| app.nav.find_thread(ch));
    let guild = channel.and_then(|c| c.guild).and_then(|g| app.guilds.iter().find(|x| x.id == g));
    let kind = channel.map_or(crate::model::ChannelKind::Text, |c| c.kind);
    let locked = app.nav.extras.get(&ch).is_some_and(|e| e.locked);
    let glyph = crate::ui::sidebar::channel_icon_override(kind, channel.is_some_and(|c| crate::ui::sidebar::is_rules_channel(app, c)), locked).unwrap_or(match kind {
        crate::model::ChannelKind::Voice => "speaker",
        crate::model::ChannelKind::Announcement => "megaphone",
        crate::model::ChannelKind::Forum => "forum",
        crate::model::ChannelKind::Stage => "stage",
        _ => "hash",
    });
    div()
        .p(z(12.))
        .rounded_tl(s.top)
        .rounded_tr(s.top)
        .rounded_bl(s.bottom)
        .rounded_br(s.bottom)
        .flex()
        .items_center()
        .gap(z(8.))
        .bg(tk(idx::BACKGROUND_SURFACE_HIGHER))
        .when(!collapsed, |d| d.border_b_1())
        .border_color(tk(idx::BORDER_SUBTLE))
        .child(match guild {
            Some(g) => div().size(z(32.)).rounded(z(8.)).overflow_hidden().child(crate::ui::invite::guild_icon(Some(&g.icon), &g.name, 32. * crate::theme::zoom())),
            None => div().size(z(32.)).rounded(z(8.)).overflow_hidden().child(avatar(channel.and_then(|c| c.voice_users.first()).and_then(|u| app.users.get(u)), 32.)),
        })
        .child(named("chevron-right", 12., tk(idx::INTERACTIVE_ICON_DEFAULT)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(z(4.))
                        .text_size(z(16.))
                        .line_height(z(20.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tk(idx::TEXT_DEFAULT))
                        .group("inbox-head-name")
                        .child(named(glyph, 12., tk(idx::INTERACTIVE_ICON_DEFAULT)))
                        .child(div().min_w_0().whitespace_nowrap().overflow_hidden().text_ellipsis().group_hover("inbox-head-name", |s| s.underline()).child(name))
                        .when(mentions > 0, |d| d.child(div().flex_none().ml(z(4.)).child(crate::ui::badge(mentions)))),
                )
                .when_some(guild_name, |d, g| {
                    d.child(div().text_size(z(12.)).line_height(z(16.)).text_color(tk(idx::TEXT_DEFAULT)).hover(|s| s.underline()).whitespace_nowrap().overflow_hidden().text_ellipsis().child(g))
                }),
        )
        .child(div().flex().flex_none().items_center().gap(z(8.)).children(buttons))
}

fn cozy_message(app: &PhoenixApp, m: &Message, pad_y: f32, cx: &Context<PhoenixApp>) -> gpui::Div {
    cozy_message_with(app, m, pad_y, cx, None)
}

fn cozy_message_with(app: &PhoenixApp, m: &Message, pad_y: f32, cx: &Context<PhoenixApp>, editor: Option<AnyElement>) -> gpui::Div {
    if editor.is_none() && let Some(sys) = crate::ui::chat::list_message::system(app, &cx.entity(), m) {
        return div().child(sys);
    }
    let guild = app.channel_guild(m.channel);
    let author_cow = app.member_user(guild, m.author);
    let u = author_cow.as_deref();
    let name: SharedString = m
        .author_nick
        .clone()
        .or_else(|| app.member_nick_in(guild, m.author))
        .or_else(|| u.map(|u| u.display_name.clone()))
        .unwrap_or_else(|| crate::t!("common.unknown"));
    let (name_color, role_gradient) = app.author_role_style_in(guild, m.author);
    let name_color = name_color.map(c).unwrap_or_else(|| tk(idx::TEXT_STRONG));
    let role_dot = app.author_role_dot_in(guild, m.author);
    let bot = u.is_some_and(|u| u.bot);
    let reply = reply_line(app, m, guild);
    let reply_h = if reply.is_some() { 22. } else { 0. };
    div()
        .relative()
        .pl(z(80.))
        .pr(z(20.))
        .py(z(pad_y))
        .min_h(z(44.))
        .children(reply)
        .child(
            div()
                .absolute()
                .left(z(20.))
                .top(z(pad_y + 2. + reply_h))
                .child(avatar(u, 40.))
                .when_some(crate::ui::avatar_deco::source(u, None), |d, src| d.child(crate::ui::avatar_deco::layer(src, 40. * crate::theme::zoom()))),
        )
        .child(
            div()
                .flex()
                .items_center()
                .child(
                    crate::fonts::styled_name(
                        div()
                            .mr(z(4.))
                            .when(role_dot.is_some(), |d| d.flex().items_center())
                            .text_size(z(16.))
                            .line_height(z(22.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(name_color),
                        u,
                        false,
                    )
                    .id(("inbox-author", m.id.0))
                    .cursor_pointer()
                    .hover(|s| s.underline())
                    .on_click(crate::ui::chat::message_ext::open_user(&cx.entity(), m.author, m.channel))
                    .children(role_dot.map(|(col, gradient)| {
                        div().flex_none().mr(z(4.)).child(crate::ui::role_dot::role_dot(("inbox-role-dot", m.id.0), col, gradient, false, z(20.)))
                    }))
                    .child(crate::fonts::role_name_text(name, u, 16., guild.is_some(), role_gradient, false)),
                )
                .when_some(
                    if m.author == app.me.id { app.me.tag.clone() } else { u.and_then(|u| u.tag.clone()) },
                    |d, t| d.child(crate::ui::members::server_tag(&t).ml(z(2.)).mr(z(4.))),
                )
                .when_some(app.author_role_icon_in(guild, m.author), |d, icon| d.child(crate::ui::chat::role_icon(icon)))
                .when(bot, |d| d.child(crate::ui::chat::bot_tag(u)))
                .child(div().ml(z(4.)).text_size(z(12.)).font_weight(FontWeight::MEDIUM).text_color(tk(idx::CHAT_TEXT_MUTED)).child(crate::app::format_time_full(m.timestamp))),
        )
        .map(|d| match editor {
            Some(ed) => d.child(ed).children(message_extras(app, m, cx)),
            None => d.children(message_body(app, m, cx)),
        })
}

fn reply_line(app: &PhoenixApp, m: &Message, guild: Option<Id>) -> Option<AnyElement> {
    m.reply_to?;
    let (ru, nick, text) = match &m.reply_preview {
        Some((a, nick, text)) => {
            let (t, _) = crate::richtext::preview_with_mentions(&crate::markdown::parse(text, &app.resolver()));
            (app.member_user(guild, *a), nick.clone().or_else(|| app.member_nick_in(guild, *a)), SharedString::from(t))
        }
        None => (None, None, crate::t!("chat.reply_deleted")),
    };
    let ru = ru.as_deref();
    let name = format!(
        "{}{}",
        if m.reply_mentions_author { "@" } else { "" },
        nick.map(|n| n.to_string()).or_else(|| ru.map(|u| u.display_name.to_string())).unwrap_or_else(|| crate::t!("common.unknown").to_string())
    );
    let (color, gradient) = ru.map_or((None, None), |u| app.author_role_style_in(guild, u.id));
    let color = color.map(c).unwrap_or_else(|| tk(idx::TEXT_STRONG));
    let (key, trailing) = if m.reply_preview.is_some() { crate::ui::chat::reply_placeholder(app, m.reply_ref.as_deref(), m.reply_voice, text.is_empty()) } else { (None, None) };
    let empty = m.reply_preview.is_none() || key.is_some();
    let text = key.map_or(text, |k| crate::t!(k));
    Some(
        div()
            .relative()
            .h(z(18.))
            .mb(z(4.))
            .flex()
            .items_center()
            .gap(z(4.))
            .text_size(z(14.))
            .line_height(z(18.))
            .child(
                div()
                    .absolute()
                    .left(z(-41.))
                    .top(z(9.))
                    .w(z(37.))
                    .h(z(13.))
                    .border_l_2()
                    .border_t_2()
                    .rounded_tl(z(6.))
                    .border_color(tk(idx::SPINE_DEFAULT)),
            )
            .child(avatar(ru, 16.))
            .when(ru.is_some_and(|u| u.bot), |d| d.child(crate::ui::chat::bot_tag(ru).ml_0()))
            .child(
                crate::fonts::styled_name(div().flex_none().font_weight(FontWeight::MEDIUM).text_color(color).opacity(0.64), ru, false)
                    .child(crate::fonts::role_name_text(name.into(), ru, 14., guild.is_some(), gradient, false)),
            )
            .when_some(ru.and_then(|u| u.tag.clone()), |d, tg| d.child(crate::ui::chat::server_tag_chip(&tg, true).opacity(0.64)))
            .child(
                div()
                    .flex_initial()
                    .min_w_0()
                    .text_color(tk(idx::TEXT_DEFAULT))
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .when(empty, |d| d.italic().pr(z(2.)))
                    .child(crate::ui::emoji_text::label_with_custom(text, 14.)),
            )
            .when_some(trailing, |d, t| d.child(crate::ui::call_toasts::themed_trailing_icon(t)))
            .into_any_element(),
    )
}

fn message_text(app: &PhoenixApp, m: &Message, cx: &Context<PhoenixApp>) -> gpui::Div {
    div().text_size(z(16.)).line_height(z(22.)).text_color(tk(idx::TEXT_DEFAULT)).child(crate::ui::components::markdown_in(app, &m.content, &cx.entity(), m.id))
}

fn message_extras(app: &PhoenixApp, m: &Message, cx: &Context<PhoenixApp>) -> Vec<AnyElement> {
    crate::ui::chat::list_message::body(app, &cx.entity(), m, None, cx)
}

fn message_body(app: &PhoenixApp, m: &Message, cx: &Context<PhoenixApp>) -> Vec<AnyElement> {
    let text = (!crate::ui::chat::list_message::hides_text(app, m)).then(|| message_text(app, m, cx).into_any_element());
    crate::ui::chat::list_message::body(app, &cx.entity(), m, text, cx)
}


fn message_entry(
    app: &PhoenixApp,
    m: &Message,
    ix: usize,
    cx: &mut Context<PhoenixApp>,
    close_glyph: &'static str,
    close: impl Fn(&mut PhoenixApp, &mut Context<PhoenixApp>) + 'static,
) -> AnyElement {
    let (ch, id) = (m.channel, m.id);
    let s = stick(ix, head_height(app, ch, false));
    let head = channel_head(
        app,
        ch,
        vec![
            sm_icon_button(("inbox-jump", id.0), "inbox/jump").on_click(cx.listener(move |a, _, _, cx| a.jump_from_inbox(ch, id, cx))),
            sm_icon_button(("inbox-x", id.0), close_glyph).on_click(cx.listener(move |a, _, _, cx| close(a, cx))),
        ],
        s,
    );
    inbox_box()
        .flex_col_reverse()
        .child(div().pt(z(12.)).pb(z(12.)).child(cozy_message(app, m, 2., cx)))
        .child(sticky_head(div().id(("inbox-head", id.0)).child(head), s))
        .into_any_element()
}

fn card_mentions(app: &PhoenixApp, card: &crate::commands::state::UnreadCard) -> u32 {
    let ch = card.entry.channel;
    let live = app.channels.get(&ch).or_else(|| app.nav.find_thread(ch)).map_or(0, |c| c.mentions);
    card.entry.mentions.max(live)
}

fn unread_card(app: &PhoenixApp, card: &crate::commands::state::UnreadCard, ix: usize, cx: &mut Context<PhoenixApp>) -> AnyElement {
    let ch = card.entry.channel;
    if card.entry.kind == crate::ui::inbox_unreads::Kind::GuildEvents {
        let gid = card.entry.guild.unwrap_or(ch);
        let gname = app.guilds.iter().find(|g| g.id == gid).map(|g| g.name.clone()).unwrap_or_default();
        return div()
            .id(("inbox-events", gid.0))
            .rounded(z(8.))
            .border_1()
            .border_color(tk(idx::BORDER_SUBTLE))
            .bg(tk(idx::BACKGROUND_BASE_LOW))
            .p(z(12.))
            .cursor_pointer()
            .hover(|s| s.bg(tk(idx::BACKGROUND_SURFACE_HIGH)))
            .on_click(cx.listener(move |a, _, _, cx| {
                a.parity.inbox.open = false;
                crate::ui::events::open(a, gid, cx);
            }))
            .flex()
            .items_center()
            .gap(z(10.))
            .child(gpui::svg().path(crate::icons::path("calendar")).size(z(20.)).flex_none().text_color(tk(idx::ICON_MUTED)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().text_size(z(14.)).line_height(z(18.)).font_weight(FontWeight::SEMIBOLD).text_color(tk(idx::TEXT_STRONG)).child(crate::t!("events.server_events")))
                    .when(!gname.is_empty(), |d| d.child(div().text_size(z(12.)).line_height(z(16.)).text_color(tk(idx::TEXT_MUTED)).child(gname))),
            )
            .into_any_element();
    }
    let first = card.msgs.first().map(|m| m.id);
    let collapsed = card.collapsed;
    let guild = card.entry.guild;
    let guild_mode = app.chat.shift_held && guild.is_some();
    let read_tip = crate::t!(if guild_mode { "inbox.mark_guild_read" } else { "menu.mark_read" });
    let bell = sm_icon_button(("inbox-unread-bell", ch.0), "bell")
        .when(crate::ui::nav_menus::is_inbox_bell_open(ch), |d| d.bg(tk(idx::CONTROL_SECONDARY_BACKGROUND_ACTIVE)))
        .tip(crate::t!("menu.notify_settings"))
        .on_click(cx.listener(move |_, ev: &gpui::ClickEvent, w, cx| {
            cx.stop_propagation();
            crate::ui::nav_menus::toggle_inbox_bell(ch, ev.position(), w);
            cx.notify();
        }));
    let read = sm_icon_button(("inbox-unread-read", ch.0), if guild_mode { "inbox/read-all" } else { "check" })
        .tip(read_tip)
        .on_click(cx.listener(move |a, ev: &gpui::ClickEvent, _, cx| {
            cx.stop_propagation();
            match guild.filter(|_| ev.modifiers().shift) {
                Some(g) => a.mark_unread_guild_read(g, cx),
                None => a.mark_unread_card_read(ch, cx),
            }
        }));
    let chevron = div()
        .id(("inbox-unread-collapse", ch.0))
        .flex_none()
        .p(z(4.))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .tip(crate::t!(if collapsed { "inbox.expand" } else { "inbox.collapse" }))
        .child(
            gpui::svg()
                .path(crate::icons::path("chevron"))
                .size(z(16.))
                .text_color(tk(idx::INTERACTIVE_ICON_DEFAULT))
                .when(collapsed, |s| s.with_transformation(gpui::Transformation::rotate(gpui::radians(-std::f32::consts::FRAC_PI_2)))),
        )
        .on_click(cx.listener(move |a, _, _, cx| {
            cx.stop_propagation();
            if let Some(c) = a.parity.inbox.unreads.iter_mut().find(|c| c.entry.channel == ch) {
                c.collapsed = !c.collapsed;
                if c.collapsed {
                    a.prefs.local.collapsed_in_inbox.insert(ch.0);
                } else {
                    a.prefs.local.collapsed_in_inbox.remove(&ch.0);
                }
                a.prefs.local.save();
            }
            cx.notify();
        }));
    let s = stick(ix, head_height(app, ch, collapsed));
    let head = div()
        .id(("inbox-unread", ch.0))
        .cursor_pointer()
        .on_click(cx.listener(move |a, _, _, cx| match first {
            Some(id) => a.jump_from_inbox(ch, id, cx),
            None => {
                a.parity.inbox.open = false;
                a.select_channel(ch, cx);
            }
        }))
        .child(channel_head_with(app, ch, vec![bell, read, chevron], collapsed, card_mentions(app, card), s));
    let head = sticky_head(head, s);
    if collapsed {
        return inbox_box().child(head).into_any_element();
    }
    let local_day = |ts: i64| chrono::DateTime::from_timestamp(ts, 0).map(|d| d.with_timezone(&chrono::Local).date_naive());
    let today = chrono::Local::now().date_naive();
    let days = card.msgs.first().is_some_and(|m| local_day(m.timestamp) != Some(today));
    let mut body = div().pb(z(16.)).flex().flex_col();
    let mut prev: Option<&Message> = None;
    let entity = cx.entity();
    for (i, m) in card.msgs.iter().enumerate() {
        let day = local_day(m.timestamp);
        if days && prev.is_none_or(|p| local_day(p.timestamp) != day) {
            if let Some(d) = day {
                body = body.child(day_divider(crate::i18n::long_date(d).into()));
            }
            prev = None;
        }
        match crate::ui::chat::blocked::row_in(app, &entity, &card.msgs, i) {
            crate::ui::chat::blocked::Row::Normal | crate::ui::chat::blocked::Row::Expanded(None) => {}
            crate::ui::chat::blocked::Row::Hidden => {
                prev = None;
                continue;
            }
            crate::ui::chat::blocked::Row::Collapsed(bar) => {
                body = body.child(bar);
                prev = None;
                continue;
            }
            crate::ui::chat::blocked::Row::Expanded(Some(bar)) => {
                body = body.child(bar);
                prev = None;
            }
        }
        let start = prev.is_none_or(|p| p.author != m.author || m.timestamp - p.timestamp > 7 * 60);
        let id = m.id;
        let row = if let Some(sys) = crate::ui::chat::list_message::system(app, &cx.entity(), m) {
            div().mt(z(if start { 17. } else { 0. })).child(sys)
        } else if start {
            cozy_message(app, m, 2., cx).mt(z(17.))
        } else {
            div()
                .pl(z(80.))
                .pr(z(20.))
                .py(z(2.))
                .text_size(z(16.))
                .line_height(z(22.))
                .text_color(tk(idx::TEXT_DEFAULT))
                .children(message_body(app, m, cx))
        };
        let group: SharedString = format!("inbox-unread-msg-{}", id.0).into();
        body = body.child(
            div().relative().group(group.clone()).child(row).child(
                div()
                    .absolute()
                    .top(z(8.))
                    .right(z(24.))
                    .opacity(0.)
                    .group_hover(group, |s| s.opacity(1.))
                    .child(crate::ui::backdrop::blur(z(4.), z(8.)))
                    .child(unread_jump_button(id).on_click(cx.listener(move |a, _, _, cx| a.jump_from_inbox(ch, id, cx)))),
            ),
        );
        prev = Some(m);
    }
    if let Some(e) = &card.error {
        body = body.child(div().px(z(16.)).text_size(z(14.)).text_color(tk(idx::TEXT_FEEDBACK_CRITICAL)).child(crate::t!("inbox.load_failed", e = e)));
    }
    if card.more
        && let Some(last) = card.msgs.last().map(|m| m.id)
    {
        body = body.child(
            div().py(z(8.)).pl(z(16.)).flex().child(
                div()
                    .id(("inbox-unread-all", ch.0))
                    .flex_none()
                    .cursor_pointer()
                    .whitespace_nowrap()
                    .text_size(z(16.))
                    .line_height(z(20.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(tk(idx::TEXT_BRAND))
                    .hover(|s| s.underline())
                    .child(crate::t!("inbox.view_all"))
                    .on_click(cx.listener(move |a, _, _, cx| a.jump_from_inbox(ch, last, cx))),
            ),
        );
    }
    inbox_box().flex_col_reverse().child(body).child(head).into_any_element()
}



fn filter_menu(i: &crate::commands::state::InboxState, cx: &mut Context<PhoenixApp>) -> AnyElement {
    let toggle = |f: fn(&mut crate::commands::state::InboxState)| {
        cx.listener(move |a: &mut PhoenixApp, _: &gpui::ClickEvent, _: &mut Window, cx: &mut Context<PhoenixApp>| {
            f(&mut a.parity.inbox);
            a.load_inbox_tab(true, cx);
            cx.notify();
        })
    };
    let row = |id: &'static str, label: SharedString, on: bool| {
        div()
            .id(id)
            .min_h(z(32.))
            .p(z(8.))
            .rounded(z(4.))
            .cursor_pointer()
            .hover(|s| s.bg(tk(idx::INTERACTIVE_BACKGROUND_HOVER)))
            .flex()
            .items_center()
            .justify_between()
            .gap(z(8.))
            .text_size(z(14.))
            .line_height(z(18.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(tk(idx::INTERACTIVE_TEXT_DEFAULT))
            .child(label)
            .child(
                div()
                    .size(z(18.))
                    .rounded(z(4.))
                    .border_1()
                    .border_color(tk(idx::INTERACTIVE_TEXT_DEFAULT))
                    .when(on, |d| d.bg(tk(idx::CONTROL_BRAND_FOREGROUND)).border_color(tk(idx::CONTROL_BRAND_FOREGROUND)))
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(on, |d| d.child(named("check", 14., gpui::white()))),
            )
    };
    div()
        .absolute()
        .top(z(56.))
        .right(z(56.))
        .w(z(220.))
        .p(z(8.))
        .rounded(z(8.))
        .border_1()
        .border_color(tk(idx::BORDER_SUBTLE))
        .bg(tk(idx::BACKGROUND_SURFACE_HIGHER))
        .shadow(shadow_high())
        .occlude()
        .flex()
        .flex_col()
        .child(row("f-everyone", crate::t!("inbox.f_everyone"), i.everyone).on_click(toggle(|i| i.everyone = !i.everyone)))
        .child(row("f-roles", crate::t!("inbox.f_roles"), i.roles).on_click(toggle(|i| i.roles = !i.roles)))
        .child(row("f-server", crate::t!("inbox.f_server"), i.this_server).on_click(toggle(|i| i.this_server = !i.this_server)))
        .into_any_element()
}

fn inbox(app: &PhoenixApp, cx: &mut Context<PhoenixApp>) -> Option<AnyElement> {
    let i = &app.parity.inbox;
    if !i.open {
        return None;
    }
    let pending = app.nav.pending_requests();
    let mut controls = div().ml_auto().flex().items_center().gap(z(8.));
    match i.tab {
        InboxTab::Unreads => {
            controls = controls.child(
                sm_icon_button("inbox-read-all", "inbox/read-all")
                    .tip(crate::t!("inbox.read_all"))
                    .on_click(cx.listener(|a, ev: &gpui::ClickEvent, _, cx| {
                        if ev.modifiers().shift {
                            a.mark_all_unread_cards_read(cx);
                        } else {
                            a.confirm_mark_all_unreads(cx);
                        }
                    })),
            )
        }
        InboxTab::Mentions => {
            controls = controls.child(sm_icon_button("inbox-filter", "inbox/filter").on_click(cx.listener(|a, _, _, cx| {
                a.parity.inbox.filter_menu = !a.parity.inbox.filter_menu;
                cx.notify();
            })))
        }
        InboxTab::History if !crate::notifications::history::entries().is_empty() => {
            controls = controls.child(sm_text_button("inbox-history-clear", crate::t!("phx.nh.clear"), false).on_click(cx.listener(|_, _, _, cx| {
                crate::notifications::history::clear();
                cx.notify();
            })))
        }
        _ => {}
    }
    controls = controls.child(
        sm_icon_button("inbox-friend-requests", "friends")
            .px(z(8.))
            .w_auto()
            .min_w(z(32.))
            .gap(z(8.))
            .when(pending > 0, |d| d.child(crate::ui::badge(pending)))
            .on_click(cx.listener(|a, _, _, cx| {
                a.parity.inbox.open = false;
                a.select_guild(None, cx);
                a.nav.friends_tab = crate::ui::home::data::FriendsTab::Pending;
                cx.notify();
            })),
    );
    let header = div()
        .flex_none()
        .pt(z(space::md()))
        .px(z(space::md()))
        .child(
            div()
                .flex()
                .items_center()
                .child(named("inbox", 20., tk(idx::ICON_STRONG)).mr(z(8.)))
                .child(div().flex_1().text_size(z(20.)).line_height(z(24.)).font_weight(FontWeight::SEMIBOLD).text_color(tk(idx::TEXT_STRONG)).child(crate::t!("inbox.title")))
                .child(controls),
        )
        .child(tab_bar(i.tab, std::rc::Rc::new(|a: &mut PhoenixApp, t: InboxTab, cx: &mut Context<PhoenixApp>| a.set_inbox_tab(t, cx)), cx));

    let inbox_scroll = INBOX_SCROLL.with(|h| h.clone());
    let mut list = div().id("inbox-list").flex_1().min_h_0().overflow_y_scroll().track_scroll(&inbox_scroll).flex().flex_col();
    let scroller = |l: gpui::Stateful<gpui::Div>| l.pt(z(16.)).pl(z(16.)).pr(z(24.));
    match i.tab {
        InboxTab::Mentions => {
            let shown: Vec<&Message> = i.mentions.iter().filter(|m| !app.inbox_hides(m.channel)).collect();
            if shown.is_empty() && !i.loading {
                list = list.child(caught_up(None));
            } else {
                list = scroller(list);
            }
            for (ix, m) in shown.into_iter().enumerate() {
                let id = m.id;
                list = list.child(message_entry(app, m, ix, cx, "check", move |a, cx| a.dismiss_mention(id, cx)));
            }
            if !i.reached_end && !i.mentions.is_empty() && !i.loading {
                list = list.child(
                    div()
                        .id("inbox-more")
                        .pb(z(16.))
                        .flex()
                        .justify_center()
                        .child(sm_text_button("inbox-more-btn", crate::t!("common.load_more"), false).on_click(cx.listener(|a, _, _, cx| a.load_inbox_tab(false, cx)))),
                );
            }
        }
        InboxTab::Saved => {
            if i.saved.is_empty() && !i.loading {
                list = list.child(upsell(
                    "inbox/bookmark",
                    crate::t!("inbox.saved_title"),
                    bold_middle(crate::t!("inbox.saved_body_a"), crate::t!("inbox.saved_body_b"), crate::t!("inbox.saved_body_c")),
                    wumpus_demo(false, crate::app::format_time_full(chrono::Local::now().timestamp())),
                ));
            } else {
                list = scroller(list);
            }
            for (ix, m) in i.saved.iter().enumerate() {
                let (ch, id) = (m.channel, m.id);
                list = list.child(message_entry(app, m, ix, cx, "close", move |a, cx| a.unsave(ch, id, cx)));
            }
        }
        InboxTab::Reminders if !crate::actions::message::reminders().is_empty() => {
            list = scroller(list);
            for (ix, m) in crate::actions::message::reminders().into_iter().enumerate() {
                let (ch, id) = (m.channel, m.id);
                list = list.child(message_entry(app, &m, ix, cx, "check", move |a, cx| a.clear_reminder(ch, id, cx)));
            }
        }
        InboxTab::Reminders => {
            list = list.child(upsell(
                "inbox/clock",
                crate::t!("inbox.reminders_title"),
                bold_middle(crate::t!("inbox.reminders_body_a"), crate::t!("inbox.reminders_body_b"), crate::t!("inbox.reminders_body_c")),
                wumpus_demo(true, crate::app::format_time_full(chrono::Local::now().timestamp())),
            ));
        }
        InboxTab::Scheduled if !i.scheduled.is_empty() => {
            list = scroller(list);
            for (ix, m) in i.scheduled.iter().enumerate() {
                let (id, at) = (m.id, m.timestamp);
                let tip = crate::ui::tooltip::tip;
                let buttons = vec![
                    sm_icon_button(("sched-send", id.0), "send")
                        .tooltip(tip(crate::t!("sched.send_now")))
                        .on_click(cx.listener(move |a, _, _, cx| a.scheduled_send_now(id, cx))),
                    sm_icon_button(("sched-text", id.0), "pen")
                        .tooltip(tip(crate::t!("sched.edit_message")))
                        .on_click(cx.listener(move |a, _, w, cx| a.edit_scheduled_message(id, w, cx))),
                    sm_icon_button(("sched-edit", id.0), "inbox/clock")
                        .tooltip(tip(crate::t!("sched.edit_time")))
                        .on_click(cx.listener(move |a, _, _, cx| a.edit_scheduled_time(id, at, cx))),
                    sm_icon_button(("sched-cancel", id.0), "settings/circle-x")
                        .tooltip(tip(crate::t!("sched.cancel")))
                        .on_click(cx.listener(move |a, _, _, cx| a.cancel_scheduled(id, cx))),
                ];
                let editor = i.sched_edit.as_ref().filter(|e| e.id == id).map(|e| {
                    crate::ui::chat::message_ext::edit_frame(&e.input, &cx.entity(), |a, w, cx| a.cancel_scheduled_edit(w, cx), |a, w, cx| a.save_scheduled_edit(w, cx))
                        .into_any_element()
                });
                let s = stick(ix, head_height(app, m.channel, false));
                list = list.child(
                    inbox_box()
                        .flex_col_reverse()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .pt(z(8.))
                                        .text_size(z(12.))
                                        .line_height(z(16.))
                                        .text_color(tk(idx::TEXT_MUTED))
                                        .child(crate::ui::chat::scheduled::done_text(at)),
                                )
                                .child(div().pt(z(12.)).pb(z(12.)).child(cozy_message_with(app, m, 2., cx, editor))),
                        )
                        .child(sticky_head(div().id(("sched-head", id.0)).child(channel_head(app, m.channel, buttons, s)), s)),
                );
            }
        }
        InboxTab::Scheduled => {
            list = list.child(upsell(
                "inbox/schedule",
                crate::t!("inbox.scheduled_title"),
                bold_middle(crate::t!("inbox.scheduled_body_a"), crate::t!("inbox.scheduled_body_b"), crate::t!("inbox.scheduled_body_c")),
                scheduled_demo(),
            ));
        }
        InboxTab::History => list = history_list(list, cx),
        InboxTab::Unreads => {
            let shown: Vec<&crate::commands::state::UnreadCard> = i.unreads.iter().filter(|c| !app.inbox_hides(c.entry.channel)).collect();
            if shown.is_empty() {
                list = list.child(caught_up(Some(crate::t!("inbox.unreads_tip"))));
            } else {
                list = scroller(list);
            }
            let mut prev_sort = None;
            let mut ix = 0;
            for card in shown.into_iter().filter(|c| c.loaded) {
                let sort = card.entry.sort;
                if prev_sort != Some(sort) {
                    let label = match sort {
                        crate::ui::inbox_unreads::SORT_REALLY_OLD => Some(crate::t!("inbox.older_than_10_days")),
                        crate::ui::inbox_unreads::SORT_NO_NOTIFICATIONS => Some(crate::t!("inbox.notifications_disabled")),
                        _ => None,
                    };
                    if let Some(l) = label {
                        list = list.child(day_divider(l).flex_none().mx(z(0.)).mt(z(48.)).mb(z(32.)));
                        ix += 1;
                    }
                }
                prev_sort = Some(sort);
                list = list.child(unread_card(app, card, ix, cx));
                ix += 1;
            }
            if i.unreads_loading {
                list = list.child(loading_spinner(!i.unreads.iter().any(|c| c.loaded)));
            }
        }
    }
    if i.loading {
        let empty = match i.tab {
            InboxTab::Mentions => i.mentions.is_empty(),
            InboxTab::Saved => i.saved.is_empty(),
            InboxTab::Scheduled => i.scheduled.is_empty(),
            _ => true,
        };
        list = list.child(loading_spinner(empty));
    }
    let filter = (i.filter_menu && i.tab == InboxTab::Mentions).then(|| filter_menu(i, cx));
    Some(
        gpui::deferred(
            div()
                .id("inbox-popout")
                .debug_selector(|| "inbox-popout".into()).tag(|| "inbox-popout".into())
                .map(|d| close_on_press_outside(d, cx))
                .absolute()
                .top(z(m::TITLE_BAR_H + 4.))
                .right(z(crate::ui::title_bar::inbox_right_inset()))
                .w(z(560.))
                .max_h(gpui::relative(match crate::ui::title_bar::viewport_h_css() {
                    h if h > 0. && h <= 700. => 0.85,
                    h if h > 0. && h <= 800. => 0.8,
                    _ => 0.7,
                }))
                .rounded(z(8.))
                .bg(tk(idx::BACKGROUND_SURFACE_HIGH))
                .shadow(popout_shadow())
                .occlude()
                .flex()
                .flex_col()
                .child(header)
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .child(list)
                        .children(crate::ui::chat::scrollbar::thin_scrollbar_div(&inbox_scroll)),
                )
                .children(filter),
        )
        .with_priority(10)
        .into_any_element(),
    )
}

fn threads(app: &PhoenixApp, cx: &mut Context<PhoenixApp>) -> Option<AnyElement> {
    if !app.parity.threads_open {
        return None;
    }
    let ch = app.sel.channel?;
    let search = THREAD_SEARCH.with(|s| s.borrow().clone());
    let query = search.as_ref().map(|i| i.read(cx).value().to_string()).unwrap_or_default();
    let list_src: Vec<_> = app.nav.threads.get(&ch).cloned().unwrap_or_default().into_iter().filter(|t| thread_name_matches(&t.name, &query)).collect();
    let archived: Vec<_> = app
        .parity
        .archived_threads
        .get(&ch)
        .map(|v| v.iter().filter(|p| !list_src.iter().any(|t| t.id == p.thread) && thread_name_matches(&p.title, &query)).cloned().collect())
        .unwrap_or_default();
    let header = div()
        .flex_none()
        .h(z(48.))
        .px(z(16.))
        .flex()
        .items_center()
        .bg(tk(idx::BACKGROUND_SURFACE_HIGH))
        .border_b_1()
        .border_color(tk(idx::BORDER_SUBTLE))
        .child(named("threads", 24., tk(idx::INTERACTIVE_TEXT_DEFAULT)).mr(z(8.)))
        .child(div().mr(z(16.)).text_size(z(16.)).line_height(z(20.)).font_weight(FontWeight::SEMIBOLD).text_color(tk(idx::TEXT_STRONG)).child(crate::t!("threads.title")))
        .child(div().mr(z(16.)).w(z(1.)).h(z(24.)).bg(tk(idx::BORDER_SUBTLE)))
        .child(
            div()
                .flex_grow(1.)
                .flex_basis(z(205.2))
                .min_w_0()
                .h(z(32.))
                .pl(z(4.))
                .gap(z(4.))
                .rounded(z(8.))
                .border_1()
                .border_color(tk(idx::INPUT_BORDER_ACTIVE))
                .bg(tk(idx::INPUT_BACKGROUND_DEFAULT))
                .flex()
                .items_center()
                .child(div().size(z(22.)).flex().items_center().justify_center().child(named("search", 16., tk(idx::TEXT_DEFAULT))))
                .child(match &search {
                    Some(i) => div().flex_1().min_w_0().text_size(z(14.)).line_height(z(18.)).child(Input::new(i).appearance(false).bordered(false)),
                    None => div().text_size(z(14.)).line_height(z(18.)).text_color(tk(idx::INPUT_PLACEHOLDER_TEXT_DEFAULT)).whitespace_nowrap().child(crate::t!("threads.search")),
                }),
        )
        .child(div().flex_1())
        .child(div().ml(z(8.)).child(sm_text_button("threads-create", crate::t!("threads.create"), true).on_click(cx.listener(|a, _, w, cx| {
            if let Some(ch) = a.sel.channel {
                a.open_create_thread(ch, w, cx);
            }
        }))));
    let mut list = div()
        .id("threads-list")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .track_scroll(&crate::ui::chat::scrollbar::handle("threads-list"))
        .px(z(16.))
        .flex()
        .flex_col();
    if list_src.is_empty() && archived.is_empty() {
        list = list.child(
            div()
                .flex_1()
                .p(z(32.))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .text_center()
                .child(div().mb(z(12.)).w(z(256.)).h(z(144.)).flex().items_center().justify_center().child(named("threads", 96., tk(idx::TEXT_BRAND))))
                .child(div().mb(z(8.)).text_size(z(24.)).line_height(z(32.)).font_weight(FontWeight::SEMIBOLD).text_color(tk(idx::TEXT_STRONG)).child(crate::t!("threads.empty")))
                .child(div().text_size(z(16.)).line_height(z(20.)).text_color(tk(idx::TEXT_DEFAULT)).child(crate::t!("threads.empty_body")))
                .child(
                    div().mt(z(24.)).child(
                        sm_text_button("threads-create-cta", crate::t!("threads.create_thread"), true).on_click(cx.listener(|a, _, w, cx| {
                            if let Some(ch) = a.sel.channel {
                                a.open_create_thread(ch, w, cx);
                            }
                        })).h(z(40.)).px(z(16.)).text_size(z(16.)).line_height(z(20.)),
                    ),
                ),
        );
    } else if !list_src.is_empty() {
        list = list.child(
            div()
                .flex_none()
                .h(z(24.))
                .my(z(8.))
                .flex()
                .items_center()
                .text_size(z(14.))
                .line_height(z(18.67))
                .font_weight(FontWeight::MEDIUM)
                .text_color(tk(idx::TEXT_DEFAULT))
                .child(crate::t!("threads.joined", n = list_src.len())),
        );
    }
    for t in list_src {
        let tid = t.id;
        list = list.child(thread_browser_row(app, &t, None).on_click(cx.listener(move |a, _, _, cx| {
            a.parity.threads_open = false;
            a.open_thread_full(tid, cx);
        })));
    }
    if !archived.is_empty() {
        list = list.child(section_header(crate::t!("threads.older").to_string()));
    }
    for p in archived {
        list = list.child(archived_row(app, p, cx));
    }
    Some(
        gpui::deferred(
            div()
                .id("threads-popout")
                .debug_selector(|| "threads-popout".into()).tag(|| "threads-popout".into())
                .map(|d| close_on_press_outside(d, cx))
                .absolute()
                .top(z(m::TITLE_BAR_H + m::HEADER_H))
                .right(z(HDR_RIGHT_THREADS))
                .w(z((crate::ui::title_bar::viewport_w_css() * 0.35).clamp(480., 600.)))
                .h(z(400.))
                .rounded(z(8.))
                .bg(tk(idx::BACKGROUND_SURFACE_HIGH))
                .shadow(popout_shadow())
                .occlude()
                .overflow_hidden()
                .flex()
                .flex_col()
                .child(header)
                .child(
                    crate::ui::chat::scrollbar::host(crate::ui::chat::scrollbar::Bar::ThinFade)
                        .flex_1()
                        .min_h_0()
                        .child(list)
                        .children(crate::ui::chat::scrollbar::bar_for("threads-list", crate::ui::chat::scrollbar::Bar::ThinFade)),
                ),
        )
        .with_priority(10)
        .into_any_element(),
    )
}



thread_local! {
    static PIN_BUTTON: std::cell::Cell<Option<(gpui::Bounds<gpui::Pixels>, gpui::Size<gpui::Pixels>)>> = const { std::cell::Cell::new(None) };
}

pub(crate) fn note_pin_button(b: gpui::Bounds<gpui::Pixels>, viewport: gpui::Size<gpui::Pixels>) {
    PIN_BUTTON.with(|c| c.set(Some((b, viewport))));
}

fn pin_button_right() -> Option<gpui::Pixels> {
    PIN_BUTTON.with(|c| c.get()).map(|(b, vp)| (vp.width - b.right()).max(gpui::px(0.)))
}

fn pins_max_h() -> gpui::DefiniteLength {
    PIN_BUTTON.with(|c| c.get()).map_or(gpui::relative(0.8), |(_, vp)| (vp.height * 0.8).into())
}

pub fn pins_popout(app: &PhoenixApp, cx: &mut Context<PhoenixApp>) -> Option<AnyElement> {
    let p = app.chat.pins.as_ref()?;
    let ch = p.channel;
    let is_dm = app.channels.get(&ch).is_some_and(|c| c.guild.is_none());
    let mut list = div()
        .id("pins-list")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .track_scroll(&crate::ui::chat::scrollbar::handle("pins-list"))
        .pt(z(8.))
        .pl(z(8.))
        .flex()
        .flex_col();
    let mut footer = None;
    if p.loading {
        list = list.child(loading_spinner(p.msgs.is_empty()));
    } else if p.msgs.is_empty() {
        list = list.child(
            div()
                .mt(z(8.))
                .mb(z(32.))
                .flex()
                .flex_col()
                .items_center()
                .child(div().size(z(120.)).rounded_full().bg(tk(idx::BACKGROUND_MOD_STRONG)).flex().items_center().justify_center().child(named("pin", 56., tk(idx::INTERACTIVE_TEXT_DEFAULT))))
                .child(div().mt(z(20.)).text_center().text_size(z(16.)).line_height(z(20.)).font_weight(FontWeight::MEDIUM).text_color(tk(idx::TEXT_DEFAULT)).child(crate::t!("pins.empty_line1")))
                .child(div().text_center().text_size(z(16.)).line_height(z(20.)).font_weight(FontWeight::MEDIUM).text_color(tk(idx::TEXT_DEFAULT)).child(crate::t!("pins.empty_line2"))),
        );
        footer = Some(
            div()
                .flex_none()
                .p(z(16.))
                .bg(tk(idx::BACKGROUND_MOD_SUBTLE))
                .child(
                    div()
                        .py(z(10.))
                        .text_center()
                        .child(div().text_size(z(14.)).line_height(z(18.)).font_weight(FontWeight::SEMIBOLD).text_color(tk(idx::TEXT_FEEDBACK_POSITIVE)).child(crate::t!("inbox.protip")))
                        .child(div().text_size(z(14.)).line_height(z(16.)).text_color(tk(idx::TEXT_DEFAULT)).child(crate::t!("pins.tip"))),
                ),
        );
    }
    for m in &p.msgs {
        let id = m.id;
        list = list.child(
            div()
                .id(("pin", id.0))
                .group("pin")
                .relative()
                .flex_none()
                .mr(z(4.))
                .mb(z(8.))
                .rounded(z(8.))
                .border_1()
                .border_color(tk(idx::BORDER_SUBTLE))
                .bg(tk(idx::BACKGROUND_SURFACE_HIGHER))
                .overflow_hidden()
                .child(div().ml(z(-4.)).child(cozy_message(app, m, 16., cx)))
                .child(
                    div()
                        .absolute()
                        .top(z(8.))
                        .right(z(8.))
                        .flex()
                        .gap(z(8.))
                        .invisible()
                        .group_hover("pin", |s| s.visible())
                        .child(sm_text_button(("pin-jump", id.0), crate::t!("pins.jump"), false).on_click(cx.listener(move |a, _, _, cx| a.jump_to_message(ch, id, cx))))
                        .child(sm_icon_button(("pin-unpin", id.0), "close").on_click({
                            let mut m = m.clone();
                            m.pinned = true;
                            cx.listener(move |a, ev: &gpui::ClickEvent, _, cx| {
                                cx.stop_propagation();
                                a.request_pin_message(ch, m.clone(), ev.modifiers().shift, cx)
                            })
                        })),
                ),
        );
    }
    let right = pin_button_right().unwrap_or_else(|| z(if is_dm { hdr_right(2.) } else { hdr_right(1.) }));
    Some(gpui::deferred(
        div()
            .id("pins-popout")
            .debug_selector(|| "pins-popout".into()).tag(|| "pins-popout".into())
                .map(|d| close_on_press_outside(d, cx))
            .absolute()
            .top(z(m::HEADER_H))
            .right(right)
            .w(z(420.))
            .min_h(z(200.))
            .max_h(pins_max_h())
            .rounded(z(8.))
            .bg(tk(idx::BACKGROUND_SURFACE_HIGH))
            .shadow(popout_shadow())
            .occlude()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(
                div()
                    .flex_none()
                    .p(z(16.))
                    .border_b_1()
                    .border_color(tk(idx::BORDER_SUBTLE))
                    .flex()
                    .items_center()
                    .gap(z(8.))
                    .child(named("pin", 24., tk(idx::INTERACTIVE_TEXT_DEFAULT)))
                    .child(div().text_size(z(20.)).line_height(z(24.)).font_weight(FontWeight::SEMIBOLD).text_color(tk(idx::TEXT_STRONG)).child(crate::t!("pins.title"))),
            )
            .child(
                crate::ui::chat::scrollbar::host(crate::ui::chat::scrollbar::Bar::Thin)
                    .flex_1()
                    .min_h_0()
                    .child(list)
                    .children(crate::ui::chat::scrollbar::bar_for("pins-list", crate::ui::chat::scrollbar::Bar::Thin)),
            )
            .children(footer),
    )
    .with_priority(10)
    .into_any_element())
}

pub fn set_inbox_scroll(y: f32) {
    INBOX_SCROLL.with(|h| h.set_offset(gpui::point(gpui::px(0.), gpui::px(-y))));
}


thread_local! {
    static INBOX_SCROLL: gpui::ScrollHandle = gpui::ScrollHandle::new();
    static THREAD_SEARCH: std::cell::RefCell<Option<Entity<InputState>>> = const { std::cell::RefCell::new(None) };
}

pub fn thread_name_matches(name: &str, query: &str) -> bool {
    let q = query.trim().to_lowercase();
    q.is_empty() || name.to_lowercase().contains(&q)
}

fn close_on_press_outside(el: gpui::Stateful<gpui::Div>, cx: &mut Context<PhoenixApp>) -> gpui::Stateful<gpui::Div> {
    let app = cx.entity().downgrade();
    el.child(
        gpui::canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                window.on_mouse_event(move |ev: &gpui::MouseDownEvent, phase, _, cx| {
                    if phase != gpui::DispatchPhase::Capture || bounds.contains(&ev.position) || crate::ui::nav_menus::any_inbox_bell_open() {
                        return;
                    }
                    let Some(app) = app.upgrade() else { return };
                    let closed = app.update(cx, |a, cx| !a.people.any_overlay() && a.close_header_popouts(cx));
                    if closed {
                        cx.stop_propagation();
                    }
                });
            },
        )
        .absolute()
        .inset_0(),
    )
}

pub fn popouts(app: &PhoenixApp, cx: &mut Context<PhoenixApp>) -> Vec<AnyElement> {
    let mut out = Vec::new();
    out.extend(inbox(app, cx));
    out.extend(threads(app, cx));
    if app.parity.inbox.open {
        out.extend(crate::ui::nav_menus::render_inbox_bell(app, cx));
    }
    out
}

pub fn svg_asset(path: &str) -> Option<&'static str> {
    macro_rules! st {
        ($b:expr) => {
            concat!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">"#, $b, "</svg>")
        };
    }
    Some(match path {
        "icons/inbox/filter.svg" => st!(r#"<path d="M4 6h9M17 6h3M4 12h3M11 12h9M4 18h11M19 18h1"/><circle cx="15" cy="6" r="2"/><circle cx="9" cy="12" r="2"/><circle cx="17" cy="18" r="2"/>"#),
        "icons/inbox/read-all.svg" => st!(r#"<path d="m2 12.5 4.5 4.5L15 8.5M11 16.5l.5.5L20 8.5"/>"#),
        "icons/inbox/jump.svg" => st!(r#"<path d="M20 11.5a8 8 0 1 0-3.2 6.4L21 19l-1-3.6M9 12h6m-2.5-2.5L15 12l-2.5 2.5"/>"#),
        "icons/inbox/bookmark.svg" => st!(r#"<path d="M6 3h12v18l-6-4.5L6 21z"/>"#),
        "icons/inbox/clock.svg" => st!(r#"<circle cx="12" cy="12" r="9"/><path d="M12 7v5l3 2"/>"#),
        "icons/inbox/schedule.svg" => st!(r#"<rect x="3" y="5" width="18" height="16" rx="2"/><path d="M3 10h18M8 3v4M16 3v4M12 13v5M9.5 15.5h5"/>"#),
        "icons/search/user.svg" => st!(r#"<circle cx="12" cy="8" r="4"/><path d="M4 21a8 7 0 0 1 16 0"/>"#),
        "icons/search/attachment.svg" => st!(r#"<path d="m20 11-8.5 8.5a5 5 0 0 1-7-7L13 4a3.3 3.3 0 0 1 4.7 4.7l-8.4 8.4a1.7 1.7 0 0 1-2.4-2.4L15 7"/>"#),
        "icons/search/at.svg" => st!(r#"<circle cx="12" cy="12" r="4"/><path d="M16 8v5a3 3 0 0 0 6 0v-1a10 10 0 1 0-4 8"/>"#),
        "icons/chat.svg" => st!(r#"<path d="M21 11.5a8.5 8.5 0 0 1-12.4 7.6L3 21l1.9-5.6A8.5 8.5 0 1 1 21 11.5z"/>"#),
        "icons/more-vertical.svg" => st!(r#"<circle cx="12" cy="5" r="1"/><circle cx="12" cy="12" r="1"/><circle cx="12" cy="19" r="1"/>"#),
        "icons/new-group-dm.svg" => st!(r#"<path d="M20 11.5a8 8 0 1 1-3.2-6.4M12 8v7m-3.5-3.5h7M19 2v6m-3-3h6"/>"#),
        _ => return None,
    })
}

pub fn prepare(app: &mut PhoenixApp, window: &mut Window, cx: &mut Context<PhoenixApp>) {
    let i = &app.parity.inbox;
    if i.open && i.tab == InboxTab::Unreads && !i.unreads_loading && i.unreads.iter().any(|c| !c.loaded) {
        let near = INBOX_SCROLL.with(|h| h.max_offset().y + h.offset().y < gpui::px(2000.));
        if near {
            app.load_next_unread(cx);
        }
    }
    if app.parity.threads_open {
        if THREAD_SEARCH.with(|s| s.borrow().is_none()) {
            let i = cx.new(|cx| InputState::new(window, cx).placeholder(crate::t!("threads.search")));
            cx.subscribe(&i, |_: &mut PhoenixApp, _, ev: &gpui_component::input::InputEvent, cx| {
                if matches!(ev, gpui_component::input::InputEvent::Change) {
                    cx.notify();
                }
            })
            .detach();
            i.update(cx, |s, cx| s.focus(window, cx));
            THREAD_SEARCH.with(|s| *s.borrow_mut() = Some(i));
        }
    } else if let Some(i) = THREAD_SEARCH.with(|s| s.borrow_mut().take()) {
        drop(i);
    }
    if let Some(p) = app.parity.group_dm.as_mut()
        && p.search.is_none()
    {
        let i = cx.new(|cx| InputState::new(window, cx).placeholder(crate::t!("groupdm.placeholder")));
        i.update(cx, |s, cx| s.focus(window, cx));
        p.search = Some(i);
    }
}

fn mod_heading(s: impl Into<SharedString>, required: bool) -> gpui::Div {
    div()
        .flex()
        .gap(z(4.))
        .text_size(z(12.))
        .line_height(z(16.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(c(tok(idx::TEXT_STRONG)))
        .child(s.into())
        .when(required, |d| d.child(div().text_color(c(tok(idx::TEXT_FEEDBACK_CRITICAL))).child("*")))
}

fn mod_reason_area(guild: Id, kind: ModKind, rows: usize, placeholder: Option<SharedString>, cx: &mut Context<PhoenixApp>) -> AnyElement {
    let key = reason_area_key(kind);
    let empty = crate::ui::server_pages::area_value(guild, key, cx).is_none_or(|v| v.is_empty());
    let h = rows as f32 * 20. + 22.;
    let field = crate::ui::server_pages::area_field(guild, key, "", rows, h, cx);
    match placeholder.filter(|_| empty) {
        Some(p) => div()
            .relative()
            .child(field)
            .child(div().absolute().top(z(11.)).left(z(11.)).right(z(11.)).text_size(z(16.)).line_height(z(20.)).text_color(c(tok(idx::TEXT_MUTED))).child(p))
            .into_any_element(),
        None => field.into_any_element(),
    }
}

fn mod_dropdown(
    id: &'static str,
    slot: u8,
    d: ModDialog,
    options: Vec<SharedString>,
    selected: usize,
    pick: impl Fn(&mut ModDialog, usize) + 'static,
    cx: &mut Context<PhoenixApp>,
) -> AnyElement {
    let (e1, e2) = (cx.entity(), cx.entity());
    let toggle: std::rc::Rc<dyn Fn(&mut App)> = std::rc::Rc::new(move |cx: &mut App| {
        e1.update(cx, |a, cx| {
            if let Some(m) = a.parity.moderation.as_mut() {
                m.open_select = if m.open_select == Some(slot) { None } else { Some(slot) };
            }
            cx.notify();
        })
    });
    let pick: crate::ui::modals::settings_form::OnPick = std::rc::Rc::new(move |i: usize, _: &mut Window, cx: &mut App| {
        e2.update(cx, |a, cx| {
            if let Some(m) = a.parity.moderation.as_mut() {
                pick(m, i);
                m.open_select = None;
            }
            cx.notify();
        })
    });
    crate::ui::modals::settings_form::dropdown(id, options, selected, d.open_select == Some(slot), toggle, pick, cx)
}

fn duration_buttons(d: ModDialog, secs: u64, cx: &mut Context<PhoenixApp>) -> gpui::Div {
    let mut row = div().flex().w_full();
    let last = TIMEOUTS.len() - 1;
    for (i, (label, s)) in TIMEOUTS.iter().enumerate() {
        let on = secs == *s;
        let value = *s;
        row = row.child(
            div()
                .id(("timeout-opt", i as u64))
                .flex_auto()
                .min_w(z(36.))
                .py(z(6.))
                .border_t_1()
                .border_b_1()
                .border_r_1()
                .when(i == 0, |b| b.border_l_1().rounded_l(z(8.)))
                .when(i == last, |b| b.rounded_r(z(8.)))
                .border_color(c(tok(idx::BORDER_SUBTLE)))
                .flex()
                .items_center()
                .justify_center()
                .overflow_hidden()
                .cursor_pointer()
                .when(on, |b| b.bg(c(tok(idx::BRAND_500))))
                .text_size(z(14.))
                .line_height(z(18.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(c(tok(if on { idx::WHITE } else { idx::TEXT_DEFAULT })))
                .child(div().truncate().child(crate::t!(label)))
                .on_click(cx.listener(move |a, _, _, cx| {
                    if let Some(m) = a.parity.moderation.as_mut()
                        && m.guild == d.guild
                    {
                        m.kind = ModKind::Timeout(value);
                    }
                    cx.notify();
                })),
        );
    }
    row
}

fn moderation_dialog(app: &PhoenixApp, cx: &mut Context<PhoenixApp>) -> Option<AnyElement> {
    let d = app.parity.moderation?;
    let user = app.users.get(&d.user);
    let username = user.map(|u| u.name.to_string()).unwrap_or_else(|| crate::t!("common.this_user").to_string());
    let shown = user.map(|u| if u.display_name.is_empty() { u.name.to_string() } else { u.display_name.to_string() }).unwrap_or_else(|| username.clone());
    let text_el = |s: String| div().text_color(c(tok(idx::TEXT_DEFAULT))).child(s).into_any_element();
    let (title, confirm, danger, body): (String, SharedString, bool, Vec<AnyElement>) = match d.kind {
        ModKind::Timeout(0) => {
            let units = [crate::t!("mod2.unit_d"), crate::t!("mod2.unit_h"), crate::t!("mod2.unit_m"), crate::t!("mod2.unit_s")];
            let left = app
                .backend
                .member_timeout_until(d.guild, d.user)
                .and_then(|u| chrono::DateTime::parse_from_rfc3339(&u).ok())
                .map(|u| countdown_label(u.timestamp() - chrono::Utc::now().timestamp(), units.each_ref().map(|u| u.as_ref())))
                .unwrap_or_default();
            keep_ticking(cx);
            let marker = "\u{1}";
            let full = crate::t!("mod2.remove_left", name = username, left = marker).to_string();
            let at = full.find(marker).unwrap_or(full.len());
            let full = full.replacen(marker, &left, 1);
            let hl = gpui::HighlightStyle { color: Some(c(tok(idx::TEXT_STRONG))), font_weight: Some(FontWeight::SEMIBOLD), ..Default::default() };
            let line = div().text_color(c(tok(idx::TEXT_DEFAULT))).child(gpui::StyledText::new(full).with_highlights([(at..at + left.len(), hl)])).into_any_element();
            (
                crate::t!("mod2.remove_title").to_string(),
                crate::t!("mod2.remove_confirm"),
                true,
                vec![
                    line,
                    text_el(crate::t!("mod2.remove_body").to_string()),
                ],
            )
        }
        ModKind::Timeout(secs) => (
            crate::t!("mod.timeout_user", name = shown).to_string(),
            crate::t!("mod2.timeout"),
            false,
            vec![
                text_el(crate::t!("mod2.timeout_sub").to_string()),
                div()
                    .flex()
                    .flex_col()
                    .gap(z(16.))
                    .child(div().flex().flex_col().gap(z(8.)).child(mod_heading(crate::t!("mod2.duration"), false)).child(duration_buttons(d, secs, cx)))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(z(8.))
                            .child(mod_heading(crate::t!("mod2.reason"), false))
                            .child(mod_reason_area(d.guild, d.kind, 4, Some(crate::t!("mod2.reason_ph")), cx)),
                    )
                    .into_any_element(),
            ],
        ),
        ModKind::Kick => (
            crate::t!("mod2.kick_title", name = username).to_string(),
            crate::t!("mod2.kick"),
            true,
            vec![
                text_el(crate::t!("mod2.kick_sub", name = format!("@{shown}")).to_string()),
                div()
                    .flex()
                    .flex_col()
                    .gap(z(8.))
                    .child(mod_heading(crate::t!("mod2.kick_reason"), false))
                    .child(mod_reason_area(d.guild, d.kind, 2, None, cx))
                    .into_any_element(),
            ],
        ),
        ModKind::Ban(del) => {
            let reasons: Vec<SharedString> = BAN_REASONS.iter().map(|k| crate::t!(k)).collect();
            let history: Vec<SharedString> = BAN_HISTORY.iter().map(|(k, _)| crate::t!(k)).collect();
            let at = BAN_HISTORY.iter().position(|(_, s)| *s == del).unwrap_or(1);
            let mut reason = div()
                .flex()
                .flex_col()
                .gap(z(8.))
                .child(mod_heading(crate::t!("mod2.ban_reason"), true))
                .child(mod_dropdown("mod-ban-reason", 0, d, reasons, d.ban_reason.unwrap_or(usize::MAX), |m, i| m.ban_reason = Some(i), cx));
            if d.ban_reason == Some(3) {
                reason = reason.child(mod_reason_area(d.guild, d.kind, 5, None, cx));
            }
            (
                crate::t!("mod2.ban_title", name = format!("@{shown}")).to_string(),
                crate::t!("mod2.ban"),
                true,
                vec![
                    div().into_any_element(),
                    div()
                        .flex()
                        .flex_col()
                        .gap(z(24.))
                        .child(reason)
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(z(8.))
                                .child(mod_heading(crate::t!("mod2.delete_history"), false))
                                .child(mod_dropdown("mod-ban-history", 1, d, history, at, |m, i| m.kind = ModKind::Ban(BAN_HISTORY[i.min(BAN_HISTORY.len() - 1)].1), cx)),
                        )
                        .into_any_element(),
                ],
            )
        }
    };
    let (e1, e2) = (cx.entity(), cx.entity());
    Some(crate::ui::modal::confirm_labeled(
        crate::ui::modal::Confirm {
            title: title.into(),
            body,
            confirm_label: confirm,
            danger,
            on_confirm: std::rc::Rc::new(move |_, cx| e1.update(cx, |a, cx| a.confirm_moderation(cx))),
            on_cancel: std::rc::Rc::new(move |_, cx| e2.update(cx, |a, cx| a.close_moderation(cx))),
        },
        crate::t!("mod2.cancel"),
        {
            let e3 = cx.entity();
            std::rc::Rc::new(move |_, cx| e3.update(cx, |a, cx| a.close_moderation(cx)))
        },
    ))
}

pub const GROUP_DM_MAX: usize = 9;

pub fn dm_recipients(app: &PhoenixApp, channel: Id) -> Vec<Id> {
    let me = app.me.id;
    let members = app.nav.extras.get(&channel).map(|e| e.members.clone()).unwrap_or_default();
    let list = if members.is_empty() { app.channels.get(&channel).map(|c| c.voice_users.clone()).unwrap_or_default() } else { members };
    list.into_iter().filter(|u| *u != me).collect()
}

pub fn picker_texts(existing: bool, group: bool, picked: usize) -> (SharedString, SharedString) {
    match (existing, group) {
        (false, _) => (crate::t!("groupdm.title_new"), if picked > 1 { crate::t!("groupdm.create_group") } else { crate::t!("groupdm.create") }),
        (true, false) => (crate::t!("groupdm.title_dm"), crate::t!("groupdm.create_group")),
        (true, true) => (crate::t!("groupdm.title_group"), crate::t!("groupdm.add")),
    }
}

pub fn picker_room(picked: usize, with: usize) -> usize {
    GROUP_DM_MAX.saturating_sub(picked + with)
}

fn group_dm(app: &PhoenixApp, cx: &mut Context<PhoenixApp>) -> Option<AnyElement> {
    let p = app.parity.group_dm.as_ref()?;
    let q = p.search.as_ref().map(|s| s.read(cx).value().to_lowercase()).unwrap_or_default();
    let friends: Vec<Id> = app
        .nav
        .relationships
        .iter()
        .filter(|r| r.kind == RelationshipKind::Friend)
        .map(|r| r.user)
        .filter(|u| !p.with.contains(u))
        .filter(|u| {
            q.is_empty()
                || app.users.get(u).is_some_and(|u| u.name.to_lowercase().contains(&q) || u.display_name.to_lowercase().contains(&q))
        })
        .collect();
    let left = picker_room(p.picked.len(), p.with.len());
    let mut list = div().id("gdm-list").size_full().pr(z(16.)).overflow_y_scroll().track_scroll(&crate::ui::chat::scrollbar::handle("gdm-list")).flex().flex_col();
    if friends.is_empty() {
        list = list.child(div().p(z(16.)).text_color(tk(idx::TEXT_MUTED)).child(crate::t!("groupdm.none")));
    }
    for u in friends {
        let on = p.picked.contains(&u);
        let user = app.users.get(&u);
        list = list.child(
            crate::ui::states::track(div().id(("gdm-friend", u.0)), crate::ui::states::key(("gdm-friend", u.0)))
                .relative()
                .child(crate::ui::states::fade_layer(
                    crate::ui::states::key(("gdm-friend", u.0)),
                    gpui::transparent_black(),
                    tk(idx::BACKGROUND_MOD_SUBTLE),
                    200,
                    crate::ui::states::EASE,
                    8.,
                ))
                .h(z(48.))
                .p(z(8.))
                .rounded(z(8.))
                .cursor_pointer()
                .text_color(tk(idx::TEXT_MUTED))
                .hover(|s| s.text_color(tk(idx::TEXT_STRONG)))
                .flex()
                .items_center()
                .gap(z(8.))
                .on_click(cx.listener(move |a, _, _, cx| {
                    if let Some(p) = a.parity.group_dm.as_mut() {
                        if let Some(i) = p.picked.iter().position(|x| *x == u) {
                            p.picked.remove(i);
                        } else if picker_room(p.picked.len(), p.with.len()) > 0 {
                            p.picked.push(u);
                        }
                    }
                    cx.notify();
                }))
                .child(avatar(user, 32.))
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .gap(z(6.))
                        .items_baseline()
                        .child(div().text_size(z(16.)).child(user.map(|u| u.display_name.clone()).unwrap_or_default()))
                        .child(div().text_size(z(14.)).text_color(tk(idx::TEXT_MUTED)).child(user.map(|u| u.name.clone()).unwrap_or_default())),
                )
                .child(
                    div()
                        .size(z(22.))
                        .rounded(z(4.))
                        .border_1()
                        .border_color(tk(idx::INTERACTIVE_TEXT_DEFAULT))
                        .when(on, |d| d.bg(tk(idx::CONTROL_BRAND_FOREGROUND)).border_color(tk(idx::CONTROL_BRAND_FOREGROUND)))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(gpui::white())
                        .when(on, |d| d.child("✓")),
                ),
        );
    }
    let (title, label) = picker_texts(p.channel.is_some(), p.group, p.picked.len());
    let can = !p.picked.is_empty() && !p.sending;
    let new = p.channel.is_none();
    let e = cx.entity();
    let close: crate::ui::modal::Action = std::rc::Rc::new(move |_, cx| {
        e.update(cx, |a, cx| {
            a.parity.group_dm = None;
            cx.notify();
        })
    });
    let card = div()
        .w(z(440.))
        .rounded(z(8.))
        .overflow_hidden()
        .bg(c(Palette::BG_PRIMARY))
        .shadow_lg()
        .flex()
        .flex_col()
        .child(
            div()
                .p(z(16.))
                .flex()
                .flex_col()
                .gap(z(4.))
                .child(div().text_size(z(20.)).font_weight(FontWeight::SEMIBOLD).text_color(c(Palette::TEXT_HEADER)).child(title))
                .child(div().text_size(z(12.)).text_color(c(Palette::TEXT_MUTED)).child(if left == 1 { crate::t!("groupdm.left_one") } else { crate::t!("groupdm.left_many", left = left) }))
                .child(
                    div()
                        .mt(z(12.))
                        .h(z(40.))
                        .px(z(8.))
                        .rounded(z(4.))
                        .bg(c(Palette::INPUT_BG))
                        .flex()
                        .items_center()
                        .text_size(z(16.))
                        .when_some(p.search.clone(), |d, s| d.child(Input::new(&s).appearance(false).bordered(false))),
                ),
        )
        .child(
            div().px(z(8.)).child(
                crate::ui::chat::scrollbar::host(crate::ui::chat::scrollbar::Bar::AutoFade)
                    .h(z(240.))
                    .child(list)
                    .children(crate::ui::chat::scrollbar::bar_for("gdm-list", crate::ui::chat::scrollbar::Bar::AutoFade)),
            ),
        )
        .child({
            let cancel = close.clone();
            div()
                .p(z(16.))
                .border_t_1()
                .border_color(c(Palette::DIVIDER))
                .flex()
                .gap(z(8.))
                .when(new, |d| {
                    d.child(
                        crate::ui::controls::button("gdm-cancel", crate::t!("common.cancel"), crate::ui::controls::BtnKind::Secondary)
                            .flex_1()
                            .on_click(move |_, w, cx| cancel(w, cx)),
                    )
                })
                .child(
                    crate::ui::controls::button("gdm-create", label, crate::ui::controls::BtnKind::Primary)
                        .flex_1()
                        .when(can, |d| d.on_click(cx.listener(|a, _, _, cx| a.create_group_dm(cx))))
                        .when(!can, |d| d.opacity(0.5).cursor_not_allowed()),
                )
        });
    Some(crate::ui::modal::frame("group-dm-modal", close, card))
}

pub fn dialogs(app: &PhoenixApp, cx: &mut Context<PhoenixApp>) -> Vec<AnyElement> {
    let mut out = Vec::new();
    out.extend(moderation_dialog(app, cx));
    out.extend(crate::ui::sidebar::sync_prompt(app, cx));
    out.extend(crate::ui::events::modal(app, cx));
    out.extend(crate::ui::events::menu_layer(app, cx));
    out.extend(group_dm(app, cx));
    out.extend(crate::ui::chat::voice_message::draft_modal(app, cx));
    out.extend(crate::ui::chat::video_player::fullscreen_layer(cx));
    out.extend(crate::ui::forum::guidelines_modal(app, cx));
    out
}

fn section_header(label: String) -> gpui::Div {
    div()
        .flex_none()
        .h(z(24.))
        .my(z(8.))
        .flex()
        .items_center()
        .text_size(z(14.))
        .line_height(z(18.67))
        .font_weight(FontWeight::MEDIUM)
        .text_color(tk(idx::TEXT_DEFAULT))
        .child(label)
}

fn archived_row(app: &PhoenixApp, p: crate::commands::ForumPost, cx: &mut Context<PhoenixApp>) -> gpui::Stateful<gpui::Div> {
    let tid = p.thread;
    let last = p.last_message.unwrap_or(p.thread);
    let secs = ((last.0 >> 22) / 1000 + 1_420_070_400) as i64;
    let date = crate::thread_recent::ago(chrono::Local::now().timestamp() - secs);
    let owner_cow = p.owner.and_then(|o| app.member_user(app.sel.guild, o));
    let owner = owner_cow.as_deref();
    let owner_name = p
        .owner
        .and_then(|o| app.member_nick(o))
        .or_else(|| owner.map(|u| if u.display_name.is_empty() { u.name.clone() } else { u.display_name.clone() }))
        .unwrap_or_default();
    let (owner_color, owner_gradient) = p.owner.map_or((None, None), |o| app.author_role_style_in(app.sel.guild, o));
    let owner_color = owner_color.map(c).unwrap_or_else(|| tk(idx::TEXT_DEFAULT));
    div()
        .id(("archived-thread-row", p.thread.0))
        .flex_none()
        .h(z(72.))
        .mb(z(8.))
        .p(z(15.))
        .rounded(z(8.))
        .border_1()
        .border_color(tk(idx::BORDER_SUBTLE))
        .bg(tk(idx::BACKGROUND_SURFACE_HIGHER))
        .hover(|s| s.bg(tk(idx::BACKGROUND_SURFACE_HIGHEST)).border_color(tk(idx::BORDER_NORMAL)))
        .cursor_pointer()
        .flex()
        .items_center()
        .on_click(cx.listener(move |a, _, _, cx| {
            a.parity.threads_open = false;
            a.open_thread_full(tid, cx);
        }))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(div().text_size(z(16.)).line_height(z(20.)).font_weight(FontWeight::SEMIBOLD).text_color(tk(idx::TEXT_DEFAULT)).whitespace_nowrap().overflow_hidden().text_ellipsis().child(p.title.clone()))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .text_size(z(14.))
                        .line_height(z(18.))
                        .text_color(tk(idx::TEXT_DEFAULT))
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .child(div().flex_none().mr(z(8.)).child(avatar(owner, 16.)))
                        .child(div().flex_none().child(crate::t!("threads.started_by")))
                        .child(div().flex_none().ml(z(4.)).font_weight(FontWeight::SEMIBOLD).text_color(owner_color).child(
                            match owner_gradient {
                                Some(stops) => crate::fonts::name_text_with(owner_name, owner, 14., Some(stops)),
                                None => owner_name.into_any_element(),
                            },
                        ))
                        .child(div().flex_none().w(z(20.)).flex().justify_center().text_color(gpui::rgba(0x97979f14)).child("•"))
                        .child(crate::t!("threads.last_activity", date = date)),
                ),
        )
        .when_some(thread_facepile(app, &p.member_ids_preview, p.member_count), |d, f| d.child(f))
}

fn facepile_more(preview: usize, count: u32) -> Option<String> {
    const MAX: u32 = 50;
    if count >= MAX {
        Some(format!("{MAX}+"))
    } else if count as usize > preview {
        Some(format!("+{}", count as usize - preview))
    } else {
        None
    }
}

pub(crate) fn thread_browser_row(app: &PhoenixApp, t: &crate::model::Channel, parent: Option<SharedString>) -> gpui::Stateful<gpui::Div> {
    let now = chrono::Local::now().timestamp();
    let guild = t.guild.or(app.sel.guild);
    let info = app.backend.thread_info(t.id);
    let info = info.as_ref();
    let created = ((t.id.0 >> 22) / 1000 + 1_420_070_400) as i64;
    let recent = crate::thread_recent::get(t.id);
    let when = crate::thread_recent::ago(now - recent.as_ref().map_or(created, |r| r.ts));
    let sub = match &recent {
        Some(r) => {
            let u = app.member_user(guild, r.author);
            let (color, gradient) = app.author_role_style_in(guild, r.author);
            let color = color.map(c).unwrap_or_else(|| tk(idx::TEXT_STRONG));
            div()
                .flex()
                .items_center()
                .min_w_0()
                .child(div().flex_none().mr(z(8.)).child(avatar(u.as_deref(), 16.)))
                .child({
                    let name = app.member_nick(r.author).unwrap_or_else(|| r.name.clone());
                    div().flex_none().max_w(z(160.)).overflow_hidden().text_ellipsis().font_weight(FontWeight::MEDIUM).text_color(color).child(
                        match gradient {
                            Some(stops) => crate::fonts::name_text_with(name, u.as_deref(), 14., Some(stops)),
                            None => name.into_any_element(),
                        },
                    )
                })
                .child(div().flex_none().child(": "))
                .child(div().flex_shrink(1.).min_w_0().overflow_hidden().text_ellipsis().child(r.content.clone()))
                .child(div().flex_none().w(z(20.)).flex().justify_center().child("•"))
                .child(div().flex_none().child(when))
        }
        None => div().flex().items_center().child(crate::t!("threads.no_recent")).child(div().flex_none().w(z(20.)).flex().justify_center().child("•")).child(when),
    };
    let menu_id = t.id;
    div()
        .id(("thread-row", t.id.0))
        .on_mouse_down(gpui::MouseButton::Right, move |ev, w, cx| {
            cx.stop_propagation();
            crate::ui::nav_menus::open(crate::ui::nav_menus::Target::Thread(menu_id), ev.position, w)
        })
        .flex_none()
        .h(z(72.))
        .mb(z(8.))
        .p(z(15.))
        .rounded(z(8.))
        .border_1()
        .border_color(tk(idx::BORDER_SUBTLE))
        .bg(tk(idx::BACKGROUND_SURFACE_HIGHER))
        .hover(|s| s.bg(tk(idx::BACKGROUND_SURFACE_HIGHEST)).border_color(tk(idx::BORDER_NORMAL)))
        .cursor_pointer()
        .flex()
        .items_center()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .min_w_0()
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .child(div().min_w_0().overflow_hidden().text_ellipsis().text_size(z(16.)).line_height(z(20.)).font_weight(FontWeight::SEMIBOLD).text_color(tk(idx::TEXT_DEFAULT)).child(t.name.clone()))
                        .children(parent.map(|p| div().flex_none().ml(z(8.)).text_size(z(14.)).line_height(z(18.)).font_weight(FontWeight::MEDIUM).text_color(tk(idx::TEXT_MUTED)).child(p))),
                )
                .child(div().text_size(z(14.)).line_height(z(18.)).text_color(tk(idx::TEXT_DEFAULT)).whitespace_nowrap().overflow_hidden().child(sub)),
        )
        .when_some(info.and_then(|i| thread_facepile(app, &i.member_ids_preview, i.member_count)), |d, f| d.child(f))
}

fn thread_facepile(app: &PhoenixApp, ids: &[Id], count: u32) -> Option<gpui::Div> {
    if ids.is_empty() {
        return None;
    }
    let more = facepile_more(ids.len(), count);
    let n = ids.len();
    let has_more = more.is_some();
    Some(
        div()
            .flex_none()
            .ml(z(16.))
            .flex()
            .items_center()
            .children(ids.iter().enumerate().map(|(k, u)| {
                let last = k + 1 == n && !has_more;
                let u_cow = app.member_user(app.sel.guild, *u);
                div().flex_none().size(z(24.)).when(!last, |d| d.mr(z(-6.))).child(avatar(u_cow.as_deref(), 24.))
            }))
            .when_some(more, |d, t| {
                d.child(
                    div()
                        .flex_none()
                        .h(z(24.))
                        .min_w(z(24.))
                        .px(z(8.))
                        .rounded(z(12.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(tk(idx::BACKGROUND_BASE_LOWEST))
                        .text_color(tk(idx::TEXT_DEFAULT))
                        .text_size(z(12.))
                        .line_height(z(12.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(t),
                )
            }),
    )
}

/// Personal build: the notifications Phoenix showed or rang, newest first. A row opens
/// the message (or channel, event, request) it came from.
fn history_list(list: gpui::Stateful<gpui::Div>, cx: &mut Context<PhoenixApp>) -> gpui::Stateful<gpui::Div> {
    let entries = crate::notifications::history::entries();
    if entries.is_empty() {
        return list.child(
            div()
                .p(z(32.))
                .flex()
                .flex_col()
                .items_center()
                .gap(z(8.))
                .child(named("inbox", 40., tk(idx::ICON_MUTED)))
                .child(div().text_size(z(16.)).font_weight(FontWeight::SEMIBOLD).text_color(tk(idx::TEXT_STRONG)).child(crate::t!("phx.nh.empty_title")))
                .child(div().text_size(z(14.)).text_center().text_color(tk(idx::TEXT_SUBTLE)).child(crate::t!("phx.nh.empty_body"))),
        );
    }
    let mut list = list.pt(z(8.)).pl(z(8.)).pr(z(16.)).pb(z(8.));
    let mut prev_day = None;
    for (ix, e) in entries.into_iter().enumerate() {
        let local = chrono::DateTime::from_timestamp(e.at, 0).map(|t| t.with_timezone(&chrono::Local));
        let day = local.map(|t| t.date_naive());
        if day != prev_day
            && let Some(t) = local
        {
            list = list.child(day_divider(t.format("%Y/%m/%d").to_string().into()).flex_none().mx(z(8.)).mt(z(if prev_day.is_none() { 4. } else { 16. })).mb(z(8.)));
            prev_day = day;
        }
        let time = local.map(|t| t.format("%H:%M").to_string()).unwrap_or_default();
        let target = e.target;
        list = list.child(
            div()
                .id(("inbox-history", ix))
                .flex_none()
                .flex()
                .gap(z(12.))
                .px(z(8.))
                .py(z(8.))
                .rounded(z(8.))
                .cursor_pointer()
                .hover(|s| s.bg(tk(idx::BACKGROUND_MOD_SUBTLE)))
                .on_click(cx.listener(move |a, _, _, cx| {
                    a.parity.inbox.open = false;
                    // Looking back through history should never drop you into a call.
                    let target = match target {
                        crate::notifications::Target::Voice(ch) => crate::notifications::Target::Channel(ch),
                        t => t,
                    };
                    crate::notifications::open_target(a, target, cx);
                    cx.notify();
                }))
                .child(div().w(z(40.)).flex_none().pt(z(2.)).text_size(z(12.)).text_color(tk(idx::TEXT_MUTED)).child(time))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(z(2.))
                        .child(div().text_size(z(14.)).font_weight(FontWeight::SEMIBOLD).text_color(tk(idx::TEXT_STRONG)).truncate().child(e.title))
                        .child(div().text_size(z(14.)).line_height(z(18.)).text_color(tk(idx::TEXT_DEFAULT)).line_clamp(2).child(e.body)),
                ),
        );
    }
    list
}

#[cfg(test)]
mod tests {
    #[test]
    fn moderation_reasons_follow_the_client() {
        use super::{BAN_DEFAULT_DELETE, ModKind, countdown_label, mod_reason};
        assert_eq!(BAN_DEFAULT_DELETE, 3600);
        assert_eq!(mod_reason(ModKind::Kick, None, Some("  ")), None);
        assert_eq!(mod_reason(ModKind::Kick, None, Some("spam")).as_deref(), Some("spam"));
        assert_eq!(mod_reason(ModKind::Ban(0), Some(3), None).as_deref(), Some("other"));
        assert_eq!(mod_reason(ModKind::Ban(0), Some(3), Some("raid")).as_deref(), Some("raid"));
        assert!(mod_reason(ModKind::Ban(0), Some(0), None).is_some());
        assert_eq!(mod_reason(ModKind::Ban(0), None, None), None);
        assert_eq!(mod_reason(ModKind::Timeout(0), None, Some("x")), None);
        assert_eq!(mod_reason(ModKind::Timeout(60), None, Some(&"a".repeat(600))).map(|r| r.len()), Some(512));
        let u = ["d", "h", "m", "s"];
        assert_eq!(countdown_label(59, u), " 00h 00m 59s");
        assert_eq!(countdown_label(3 * 3600 + 5, u), " 03h 00m 05s");
        assert_eq!(countdown_label(2 * 86_400 + 61, u), " 02d 00h 01m 01s");
        assert_eq!(countdown_label(-4, u), " 00h 00m 01s");
    }

    #[test]
    fn channel_head_sticks_then_leaves_with_its_card() {
        use gpui::px;
        let (head, edge, r) = (px(60.67), px(0.67), px(12.));
        let at = |top: f32, h: f32| super::stick_at(px(top), px(h), head, edge, r);
        let rest = at(16., 634.72);
        assert_eq!(rest.shift, px(0.));
        assert_eq!(rest.top, px(11.33));
        let stuck = at(-184., 634.72);
        assert!((stuck.shift - px(183.33)).abs() < px(0.01));
        assert_eq!(stuck.top, px(0.));
        let pushed = at(-584., 634.72);
        assert!((pushed.shift + px(-584.) + edge - px(-10.61)).abs() < px(0.02));
        assert_eq!(pushed.bottom, px(11.33));
        let collapsed = at(-30., 62.);
        assert_eq!(collapsed.shift, px(0.));
    }

    #[test]
    fn scroll_frame_ranges() {
        assert_eq!(super::inbox_scroll_frames("0:30:10"), vec![0., 10., 20., 30.]);
        assert!(super::inbox_scroll_frames("0:30:0").is_empty());
        assert!(super::inbox_scroll_frames("oops").is_empty());
    }


    #[test]
    fn add_to_dm_popout_follows_the_client_titles_and_actions() {
        use crate::i18n::t_in;
        let _ = super::picker_texts(false, false, 1);
        assert_eq!(t_in("en-US", "groupdm.title_new", &[]).as_ref(), "New Message");
        assert_eq!(t_in("en-US", "groupdm.title_dm", &[]).as_ref(), "Add to DM");
        assert_eq!(t_in("en-US", "groupdm.title_group", &[]).as_ref(), "Invite to Group DM");
        assert_eq!(t_in("fr", "groupdm.add", &[]).as_ref(), "Ajouter");
    }

    use super::*;

    #[test]
    fn thread_search_is_case_insensitive() {
        assert!(thread_name_matches("[Test Phoenix] Fil autonome", "  fil AUTO "));
        assert!(thread_name_matches("x", ""));
        assert!(!thread_name_matches("abc", "z"));
    }

    #[test]
    fn perms() {
        assert!(has_perm(ADMINISTRATOR, BAN_MEMBERS));
        assert!(has_perm(KICK_MEMBERS, KICK_MEMBERS));
        assert!(!has_perm(KICK_MEMBERS, MODERATE_MEMBERS));
    }

    #[test]
    fn mention_filters_default_on() {
        let i = crate::commands::state::InboxState::default();
        assert!(i.everyone && i.roles && !i.this_server);
    }

    #[test]
    fn opens_on_the_unreads_tab() {
        let i = crate::commands::state::InboxState::default();
        assert_eq!(i.tab, crate::commands::state::InboxTab::Unreads);
        assert_eq!(TABS[0].0, crate::commands::state::InboxTab::Unreads);
    }

    #[test]
    fn facepile_pill() {
        assert_eq!(facepile_more(3, 3), None);
        assert_eq!(facepile_more(3, 0), None);
        assert_eq!(facepile_more(3, 7).as_deref(), Some("+4"));
        assert_eq!(facepile_more(3, 50).as_deref(), Some("50+"));
    }
}
