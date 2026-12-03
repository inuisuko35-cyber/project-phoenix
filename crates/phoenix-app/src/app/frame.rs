use super::*;

impl PhoenixApp {
    pub(super) fn frame_sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_draft(window, cx);
        ui::call_mini::sync(self, cx);
        self.take_composer_refocus(window, cx);
        let full = ui::region::begin_frame();
        crate::media::lru::next_frame(self.sel.channel.map_or(0, |c| c.0), full);
        if full {
            ui::profile_fx::sweep(cx);
        }
        crate::perf::frame_painted();
        crate::automation::frame();
        crate::perf::on_render(self.sel.channel.map(|c| c.0), self.sel.channel.and_then(|c| self.messages.get(&c)).is_some_and(|e| e.loaded_once));
        ui::context_menu::begin_frame();
        if full {
            ui::states::begin_frame();
            crate::voice::start_time::begin_frame();
        }
        ui::chat::selection::begin_frame(self.sel.channel.map(|c| c.0), ui::region::kept);
        ui::a11y::sync(window);
        crate::ui::modals::add_account::sync(self, window, cx);
        crate::auth::ensure_qr(self, cx);
        crate::auth::sync(self, window, cx);
        crate::auth::gate::sync(self, window, cx);
        crate::theme::sync(&self.prefs, window, cx);
        crate::sounds::set_focused(window.is_window_active());
        phoenix_api::props::set_app_skeleton(self.screen == Screen::Main);
        self.backend.set_activity(window.is_window_active(), self.voice.status == crate::voice::VoiceStatus::Connected);
        crate::notifications::sync_focus(window.is_window_active(), self.sel.channel.map(|c| c.0));
        crate::media::emoji::sync_motion(self.prefs.synced.flag("anim-emoji"), window.is_window_active());
        crate::ui::settings::effects::sync(self, cx);
        crate::tts::sync(self);
        if ui::chat::rich_input::needs_sync(self, cx) {
            let e = cx.entity().downgrade();
            cx.defer(move |cx| {
                let _ = e.update(cx, ui::chat::rich_input::sync);
            });
        }
        self.chat_sync_style();
        if ui::focus_ring::sync(window, cx) {
            let e = cx.entity().downgrade();
            cx.defer(move |cx| {
                let _ = e.update(cx, |_, cx| cx.notify());
            });
        }
    }
}

impl PhoenixApp {
    /// Keeps one unsent draft per channel. When the selected channel changes, the
    /// composer text is stored under the channel it was typed in and the new
    /// channel's own draft (or nothing) is put back.
    pub(crate) fn sync_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.sel.channel;
        if now == self.draft_channel {
            return;
        }
        let text = self.composer.read(cx).value().to_string();
        if let Some(prev) = self.draft_channel {
            if text.trim().is_empty() {
                self.drafts.remove(&prev);
            } else {
                self.drafts.insert(prev, text.clone());
            }
        }
        let next = now.and_then(|c| self.drafts.remove(&c)).unwrap_or_default();
        self.draft_channel = now;
        if next != text {
            self.draft_echo = (!next.is_empty()).then(|| next.clone());
            self.composer.update(cx, |s, cx| s.set_value(next, window, cx));
        }
    }
}
