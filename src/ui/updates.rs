//! New versions: when to look, what to ask, and when to install.
use super::*;
use crate::updates::web::{PAGE, Stage};

const EVERY: Duration = Duration::from_secs(6 * 3600);
/// After a try that failed, for example without internet.
const AGAIN: Duration = Duration::from_secs(15 * 60);

#[derive(Default)]
pub(super) struct Updating {
    looked: Option<Instant>,
    /// "Later" was pressed for this version.
    later: Option<String>,
    /// "Update" was pressed: restart as soon as the download is done and nobody is interrupted.
    wanted: bool,
    /// "Check for updates" was pressed, so the answer is worth a message.
    asked: bool,
}
impl Room {
    /// Restarting now would cut something off.
    fn occupied(&self) -> bool {
        self.joined
            || self.live.is_some()
            || self.watch.is_some()
            || self.playing.is_some()
            || self.saving.is_some()
            || self.preparing
            || !self.transfers.is_empty()
    }
    fn look_for_updates(&mut self, fetch: bool) {
        self.updating.looked = Some(Instant::now());
        self.mesh.updates.look(fetch)
    }
    pub(super) fn tick_updates(&mut self, cx: &mut Cx) {
        let updates = self.mesh.updates.clone();
        let due = match self.updating.looked {
            None => self.since.elapsed() > Duration::from_secs(6),
            Some(at) if updates.news().stage == Stage::Failed => at.elapsed() > AGAIN,
            Some(at) => at.elapsed() > EVERY,
        };
        if self.config.web_updates && due {
            self.look_for_updates(self.config.auto_update);
        }
        let stage = updates.news().stage;
        if matches!(stage, Stage::Checking | Stage::Loading(_)) {
            return cx.notify();
        }
        if std::mem::take(&mut self.updating.asked) {
            match stage {
                Stage::Newest => self.notify("You have the newest version.", cx),
                Stage::Failed => self.notify("Couldn’t reach GitHub. Try again in a while.", cx),
                _ => cx.notify(),
            }
        }
        if !self.updating.wanted {
            return;
        }
        if updates.available().is_some() {
            if !self.occupied() {
                self.install_update(cx)
            }
        } else if stage == Stage::Failed {
            self.updating.wanted = false;
            self.notify("The update didn’t finish downloading. Try again in a while.", cx)
        } else {
            self.look_for_updates(true)
        }
    }
    fn install_update(&mut self, cx: &mut Cx) {
        self.updating.wanted = false;
        if self.mesh.updates.restart().is_ok() {
            cx.quit()
        } else {
            self.notify("Update failed. Close Sandio and run the installer.", cx)
        }
    }
    /// "Update", wherever it is pressed.
    pub(super) fn update_now(&mut self, cx: &mut Cx) {
        let updates = &self.mesh.updates;
        if !updates.can_install() {
            return cx.open_url(PAGE);
        }
        let ready = updates.available().is_some();
        self.updating.wanted = true;
        self.updating.later = None;
        if !ready {
            self.look_for_updates(true)
        } else if !self.occupied() {
            self.install_update(cx)
        }
        cx.notify()
    }
    /// Another start of Sandio, as the new version if there is one.
    pub(super) fn start_again(&mut self) -> anyhow::Result<()> {
        if self.config.auto_update && self.mesh.updates.available().is_some() {
            return self.mesh.updates.restart();
        }
        std::process::Command::new(std::env::current_exe()?)
            .args(std::env::args_os().skip(1))
            .spawn()?;
        Ok(())
    }
    fn new_version(&self) -> Option<String> {
        let updates = &self.mesh.updates;
        updates.available().or_else(|| updates.news().version)
    }
    /// The small button in the title bar, for after "Later".
    pub(super) fn update_button(&self, cx: &mut Cx) -> Option<Stateful<Div>> {
        let version = self.new_version()?;
        if self.updating.later.as_ref() != Some(&version) {
            return None;
        }
        let label = format!("Update to {version}");
        Some(
            button("restart-update", "download", &label, ACCENT, cx, |v, _, cx| {
                v.update_now(cx)
            })
            .h(px(30.))
            .mr_2(),
        )
    }
    pub(super) fn update_card(&self, cx: &mut Cx) -> Option<Div> {
        let version = self.new_version()?;
        if self.updating.later.as_ref() == Some(&version)
            || self.viewing
            || self.expanded
            || self.modal.is_some()
            || self.incoming.is_some()
        {
            return None;
        }
        let updates = &self.mesh.updates;
        let news = updates.news();
        let ready = updates.available().is_some();
        let wanted = self.updating.wanted;
        let now = concat!("You have ", env!("CARGO_PKG_VERSION"));
        let (heading, line) = match news.stage {
            _ if ready && wanted => (
                format!("Sandio {version} is ready"),
                "It installs when your call, stream or transfer ends.".to_owned(),
            ),
            _ if ready => (
                format!("Sandio {version} is ready"),
                format!("{now}. Updating takes a few seconds."),
            ),
            Stage::Loading(n) if wanted => (
                format!("Getting Sandio {version}"),
                format!("{n}%. Sandio restarts by itself."),
            ),
            _ if wanted => (format!("Getting Sandio {version}"), "Connecting…".to_owned()),
            // Downloading by itself. It asks once it is ready.
            Stage::Loading(_) | Stage::Checking if self.config.auto_update => return None,
            _ => (format!("Sandio {version} is out"), format!("{now}.")),
        };
        let mut card = col()
            .w(px(340.))
            .gap_3()
            .p_4()
            .rounded(px(22.))
            .bg(rgb(PANEL))
            .border_1()
            .border_color(rgb(0x3a3a48))
            .shadow_2xl()
            .occlude()
            .child(
                row()
                    .gap_3()
                    .child(badge_icon("download", 42., SAND))
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .child(title(heading, 16.))
                            .child(text(line, 13., GRAY)),
                    ),
            );
        if wanted && !ready {
            let part = match news.stage {
                Stage::Loading(n) => f32::from(n) / 100.,
                _ => 0.,
            };
            card = card.child(
                div()
                    .h(px(6.))
                    .w_full()
                    .rounded_full()
                    .bg(rgb(RAISED))
                    .child(div().h_full().w(relative(part)).rounded_full().bg(rgb(ACCENT))),
            )
        } else if !news.notes.is_empty() && news.version.as_ref() == Some(&version) {
            let mut list = col()
                .id("update-notes")
                .max_h(px(150.))
                .overflow_y_scroll()
                .gap_1()
                .p_3()
                .rounded(px(14.))
                .bg(rgb(BASE))
                .child(title("What’s new", 12.5));
            for line in news.notes.lines() {
                list = list.child(text(line.to_owned(), 13., GRAY))
            }
            card = card.child(list)
        }
        let later = version.clone();
        let mut buttons = row().gap_2();
        if !wanted {
            buttons = buttons.child(
                button("update-now", "", "Update", ACCENT, cx, |v, _, cx| {
                    v.update_now(cx)
                })
                .flex_1(),
            );
        }
        buttons = buttons.child(
            button("update-later", "", "Later", RAISED, cx, move |v, _, cx| {
                v.updating.wanted = false;
                v.updating.later = Some(later.clone());
                let text = if v.config.auto_update && v.mesh.updates.available().is_some() {
                    "The update installs when you close Sandio."
                } else {
                    "The update waits in the bar at the top."
                };
                v.notify(text, cx)
            })
            .flex_1(),
        );
        if !wanted {
            buttons = buttons.child(
                button("update-skip", "", "Skip", RAISED, cx, move |v, _, cx| {
                    v.config.skipped = version.clone();
                    v.mesh.updates.skip(&version);
                    v.save(cx);
                    v.notify("Skipped. The next version asks again.", cx)
                })
                .flex_1(),
            );
        }
        Some(
            div()
                .absolute()
                .right(px(20.))
                .bottom(px(20.))
                .child(self.enter_panel("update-card", card.child(buttons))),
        )
    }
    pub(super) fn update_settings(&self, cx: &mut Cx) -> Div {
        let news = self.mesh.updates.news();
        let ready = self.mesh.updates.available();
        let version = news.version.unwrap_or_default();
        let (name, hint) = match (ready, news.stage) {
            (Some(v), _) => ("Update now".to_owned(), format!("{v} is ready to install")),
            (_, Stage::Checking) => ("Check for updates".into(), "Looking…".into()),
            (_, Stage::Loading(n)) => (format!("Getting {version}"), format!("{n}%")),
            (_, Stage::Found) => ("Update now".into(), format!("{version} is out")),
            (_, Stage::Newest) => (
                "Check for updates".into(),
                concat!(env!("CARGO_PKG_VERSION"), " is the newest version").into(),
            ),
            (_, Stage::Failed) => (
                "Check for updates".into(),
                "Couldn’t reach GitHub last time".into(),
            ),
            (_, Stage::Idle) => (
                "Check for updates".into(),
                concat!("You have ", env!("CARGO_PKG_VERSION")).into(),
            ),
        };
        col()
            .child(choice("check-updates", "download", name, hint, cx, |v, _, cx| {
                let found = v.mesh.updates.news().stage == Stage::Found;
                if found || v.mesh.updates.available().is_some() {
                    return v.update_now(cx);
                }
                // Asking brings a skipped version back.
                v.config.skipped.clear();
                v.mesh.updates.skip("");
                v.save(cx);
                v.updating.later = None;
                v.updating.asked = true;
                v.look_for_updates(v.config.auto_update)
            }))
            .child(option(
                "web-updates",
                "search",
                "Look for updates",
                "Asks GitHub when Sandio opens and every 6 hours",
                self.config.web_updates,
                cx,
                |v, _, cx| {
                    v.config.web_updates = !v.config.web_updates;
                    v.save(cx)
                },
            ))
            .child(option(
                "auto-update",
                "swap",
                "Update by itself",
                "Downloads quietly and installs when you close Sandio",
                self.config.auto_update,
                cx,
                |v, _, cx| {
                    v.config.auto_update = !v.config.auto_update;
                    v.mesh
                        .updates
                        .on_exit
                        .store(v.config.auto_update, Ordering::Relaxed);
                    v.save(cx)
                },
            ))
    }
}
