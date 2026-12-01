use std::sync::Arc;

use gpui::{Bounds, Modifiers, MouseButton, Pixels, Point, TestAppContext, VisualTestContext, WindowHandle, point, px};

use crate::{
    app::{PhoenixApp, SidebarRow},
    backend::*,
    mock::MockBackend,
    model::{ChannelKind, Id},
};

struct Qa {
    window: WindowHandle<PhoenixApp>,
    vcx: VisualTestContext,
}

fn setup(cx: &mut TestAppContext) -> Qa {
    let mock = MockBackend::synchronous();
    let ready = futures::executor::block_on(mock.login(Credentials::Token("x".into()))).unwrap();
    cx.update(gpui_component::init);
    let backend: Arc<dyn Backend> = Arc::new(mock);
    let window = cx.add_window(|w, cx| PhoenixApp::new(backend, w, cx));
    window
        .update(cx, |app, _, cx| {
            app.apply_ready(ready, cx);
            let g = app.guilds[0].id;
            app.select_guild(Some(g), cx);
            let first = app.guild_channels[&g].iter().copied().find(|c| app.channels[c].kind == ChannelKind::Text).unwrap();
            app.select_channel(first, cx);
        })
        .unwrap();
    let vcx = VisualTestContext::from_window(window.into(), cx);
    vcx.run_until_parked();
    let mut qa = Qa { window, vcx };
    qa.vcx.update(|_, cx| crate::app::bind_keys(cx));
    qa.act(|a, w, cx| a.composer.update(cx, |s, cx| s.focus(w, cx)));
    qa.vcx.refresh().unwrap();
    qa.vcx.run_until_parked();
    qa
}

impl Qa {
    fn act(&mut self, f: impl FnOnce(&mut PhoenixApp, &mut gpui::Window, &mut gpui::Context<PhoenixApp>)) {
        self.window.update(&mut self.vcx, f).unwrap();
        self.vcx.run_until_parked();
    }

    fn read<T>(&mut self, f: impl FnOnce(&PhoenixApp) -> T) -> T {
        self.window.update(&mut self.vcx, |a, _, _| f(a)).unwrap()
    }

    fn device(&mut self, at: Point<Pixels>) -> Point<Pixels> {
        let k = self.vcx.update(|w, _| w.page_zoom());
        point(at.x * k, at.y * k)
    }

    fn press_at(&mut self, at: Point<Pixels>, button: MouseButton) {
        let at = self.device(at);
        self.vcx.simulate_mouse_move(at, None::<MouseButton>, Modifiers::none());
        self.vcx.run_until_parked();
        self.vcx.simulate_mouse_down(at, button, Modifiers::none());
        self.vcx.run_until_parked();
        self.vcx.simulate_mouse_up(at, button, Modifiers::none());
        self.vcx.run_until_parked();
    }

    fn press(&mut self, b: Bounds<Pixels>, button: MouseButton) {
        self.press_at(b.center(), button);
    }

    fn keys(&mut self, keys: &str) {
        self.vcx.simulate_keystrokes(keys);
        self.vcx.run_until_parked();
    }
}

#[gpui::test]
fn right_click_on_a_message_opens_its_menu_and_escape_closes_it(cx: &mut TestAppContext) {
    let mut qa = setup(cx);
    let chat = qa.read(|a| a.lists.message_list.viewport_bounds());
    assert!(f32::from(chat.size.height) > 0., "the message list is laid out");
    qa.press_at(point(chat.center().x, chat.bottom() - px(36.)), MouseButton::Right);
    assert!(qa.read(|a| a.chat.menu.is_some()), "a right click on a message did not open its menu");
    qa.keys("escape");
    assert!(qa.read(|a| a.chat.menu.is_none()), "Esc did not close the message menu");
}

#[gpui::test]
fn clicking_a_channel_row_opens_that_channel(cx: &mut TestAppContext) {
    let mut qa = setup(cx);
    let target = qa.read(|a| {
        a.lists.sidebar_rows.iter().enumerate().find_map(|(i, r)| match r {
            SidebarRow::Channel(c) if Some(*c) != a.sel.channel && a.channels.get(c).is_some_and(|ch| ch.kind == ChannelKind::Text) => {
                a.lists.sidebar_list.bounds_for_item(i + 1).map(|b| (*c, b))
            }
            _ => None,
        })
    });
    let (channel, row): (Id, Bounds<Pixels>) = target.expect("another text channel row is laid out");
    qa.press(row, MouseButton::Left);
    assert_eq!(qa.read(|a| a.sel.channel), Some(channel), "clicking the channel row did not open it");
}

#[gpui::test]
fn ctrl_k_opens_the_switcher_and_escape_closes_it(cx: &mut TestAppContext) {
    let mut qa = setup(cx);
    qa.keys("ctrl-k");
    assert!(qa.read(|a| a.switcher.is_some()), "Ctrl+K did not open the quick switcher");
    qa.keys("escape");
    assert!(qa.read(|a| a.switcher.is_none()), "Esc did not close the quick switcher");
}

#[gpui::test]
fn typing_a_mention_opens_the_autocomplete(cx: &mut TestAppContext) {
    let mut qa = setup(cx);
    qa.vcx.simulate_input("hi @");
    qa.vcx.run_until_parked();
    let mut text = String::new();
    qa.act(|a, _, cx| text = a.composer.read(cx).value().to_string());
    assert_eq!(text, "hi @", "the typed text did not reach the composer");
    let rows = qa.vcx.update(|_, cx| cx.try_global::<crate::ui::autocomplete::Autocomplete>().and_then(|s| s.active.as_ref()).map_or(0, |s| s.items.len()));
    assert!(rows > 0, "typing @ in the composer did not open the mention autocomplete");
}

#[gpui::test]
fn a_member_menu_submenu_at_the_right_edge_opens_on_the_left_of_the_menu(cx: &mut TestAppContext) {
    let mut qa = setup(cx);
    let n = qa.read(|a| a.lists.member_list.item_count());
    let mut opened = false;
    for i in 0..n {
        let Some(row) = qa.read(|a| a.lists.member_list.bounds_for_item(i)) else { continue };
        qa.press(row, MouseButton::Right);
        if crate::ui::user_menu::is_open() {
            opened = true;
            break;
        }
    }
    assert!(opened, "a right click on the member list opened no user menu");
    qa.vcx.refresh().unwrap();
    qa.vcx.run_until_parked();
    let (root, _, view_w) = crate::ui::context_menu::debug_panels();
    assert!(root[2] > view_w - 320., "the member menu is not at the right edge: {root:?} in {view_w}");
    let mut sub = None;
    let mut y = root[1] + 12.;
    while y < root[3] - 8. && sub.is_none() {
        let at = qa.device(point(px((root[0] + root[2]) / 2.), px(y)));
        qa.vcx.simulate_mouse_move(at, None::<MouseButton>, Modifiers::none());
        qa.vcx.run_until_parked();
        for _ in 0..2 {
            qa.vcx.refresh().unwrap();
            qa.vcx.run_until_parked();
        }
        let (_, s, _) = crate::ui::context_menu::debug_panels();
        if s[2] > s[0] {
            sub = Some(s);
        }
        y += 16.;
    }
    let sub = sub.expect("hovering the member menu rows opened no submenu");
    assert!(sub[2] <= root[0] + 4.5, "the submenu {sub:?} covers the menu {root:?} instead of opening on its left");
    assert!(sub[0] >= 0., "the submenu {sub:?} left the window");
}

#[gpui::test]
fn drafts_stay_in_their_channel(cx: &mut TestAppContext) {
    let mut qa = setup(cx);
    let (first, second) = qa.read(|a| {
        let g = a.sel.guild.unwrap();
        let mut texts = a.guild_channels[&g].iter().copied().filter(|c| a.channels[c].kind == ChannelKind::Text);
        (texts.next().unwrap(), texts.next().unwrap())
    });
    qa.act(|a, w, cx| a.composer.update(cx, |s, cx| s.set_value("draft for first", w, cx)));
    qa.act(|a, _, cx| a.select_channel(second, cx));
    qa.vcx.refresh().unwrap();
    qa.vcx.run_until_parked();
    assert_eq!(qa.read(|a| a.sel.channel), Some(second));
    let text = qa.window.update(&mut qa.vcx, |a, _, cx| a.composer.read(cx).value().to_string()).unwrap();
    assert_eq!(text, "", "the other channel starts empty");
    qa.act(|a, w, cx| a.composer.update(cx, |s, cx| s.set_value("draft for second", w, cx)));
    qa.act(|a, _, cx| a.select_channel(first, cx));
    qa.vcx.refresh().unwrap();
    qa.vcx.run_until_parked();
    let text = qa.window.update(&mut qa.vcx, |a, _, cx| a.composer.read(cx).value().to_string()).unwrap();
    assert_eq!(text, "draft for first");
    assert_eq!(qa.read(|a| a.drafts.get(&second).cloned()), Some("draft for second".into()));
}
