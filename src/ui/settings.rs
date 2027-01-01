//! Settings: a few pages with a list at the side. The first is about you and your accounts.
use super::*;
use crate::accounts::{self, Accounts};
use crate::voice;
use profiles::Artwork;

const PAGES: [(&str, &str); 4] = [
    ("users", "Account"),
    ("mic", "Voice and video"),
    ("motion", "Look"),
    ("wifi", "Connection"),
];
/// An account on this PC, as the list shows it.
pub(super) struct Known {
    id: String,
    name: String,
    face: Artwork,
    rooms: usize,
    open: bool,
}
fn head(s: &'static str) -> Div {
    text(s, 12.5, GRAY)
        .font_weight(FontWeight::SEMIBOLD)
        .px_3()
        .mt_3()
        .mb_1()
}
impl Room {
    pub(super) fn find_accounts(&mut self) {
        let Ok(all) = Accounts::load(&self.root) else {
            return;
        };
        self.accounts = all
            .list
            .iter()
            .filter_map(|id| {
                let open = *id == all.active;
                let other;
                let config = if open {
                    &self.config
                } else {
                    other = Config::load(&accounts::folder(&self.root, id)).ok()?;
                    &other
                };
                Some(Known {
                    id: id.clone(),
                    name: config.name.clone(),
                    face: Look::load(&config.profile, &self.faces, &self.themes).face,
                    rooms: config.rooms.len(),
                    open,
                })
            })
            .collect()
    }
    pub(super) fn open_settings(&mut self, page: usize, w: &mut Window, cx: &mut Cx) {
        self.find_accounts();
        self.show(Panel::Settings, w, cx);
        self.settings_page(page, cx)
    }
    fn settings_page(&mut self, page: usize, cx: &mut Cx) {
        self.page = page;
        self.sure = None;
        if page != 1 {
            return;
        }
        // Asking Windows for the devices can take a moment.
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_executor()
                .spawn(async move { (voice::endpoints(true), voice::endpoints(false)) })
                .await;
            let _ = this.update(cx, |v, cx| {
                v.endpoints = Some(found);
                cx.notify()
            });
        })
        .detach()
    }
    /// Ends the call and starts again with whatever account is the open one now.
    fn reopen(&mut self, done: anyhow::Result<()>, w: &mut Window, cx: &mut Cx) {
        if let Err(e) = done {
            return self.notify(format!("{e}."), cx);
        }
        if self.live.is_some() {
            self.stop_share(w, cx)
        }
        if self.joined {
            self.toggle_voice(w, cx)
        }
        self.restart(cx)
    }
    fn switch_account(&mut self, id: &str, w: &mut Window, cx: &mut Cx) {
        let done = Accounts::load(&self.root).and_then(|a| a.switch(&self.root, id));
        self.reopen(done, w, cx)
    }
    pub(super) fn add_account(&mut self, w: &mut Window, cx: &mut Cx) {
        let done = Accounts::load(&self.root).and_then(|a| a.add(&self.root, &self.config));
        self.reopen(done, w, cx)
    }
    fn delete_account(&mut self, w: &mut Window, cx: &mut Cx) {
        if self.deleting {
            return;
        }
        self.deleting = true;
        let (tx, rx) = async_channel::bounded(1);
        let mesh = self.mesh.clone();
        let late = tx.clone();
        std::thread::spawn(move || {
            let _ = mesh.leave_account();
            let _ = tx.try_send(());
        });
        // Nobody has to be online to delete an account, so this never waits for long.
        let wait = cx.background_executor().timer(Duration::from_secs(12));
        cx.background_executor()
            .spawn(async move {
                wait.await;
                let _ = late.try_send(());
            })
            .detach();
        cx.spawn_in(w, async move |this, cx| {
            let _ = rx.recv().await;
            let _ = this.update_in(cx, |v, w, cx| {
                v.deleting = false;
                let done = Accounts::load(&v.root).and_then(|a| a.remove(&v.root));
                v.reopen(done, w, cx)
            });
        })
        .detach();
        cx.notify()
    }
    /// Every account on this PC. Choosing one opens it.
    pub(super) fn account_list(&self, cx: &mut Cx) -> Div {
        let mut list = col().gap_1();
        for (i, a) in self.accounts.iter().enumerate() {
            let id = a.id.clone();
            let rooms = match a.rooms {
                0 => "No rooms yet".to_owned(),
                1 => "1 room".to_owned(),
                n => format!("{n} rooms"),
            };
            list = list.child(
                row()
                    .id(("account", i))
                    .gap_3()
                    .p_2()
                    .pr_3()
                    .rounded(px(14.))
                    .bg(rgb(SIDE))
                    .child(Self::portrait(a.face.frame(false), 40., false))
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .child(title(a.name.clone(), 14.5).truncate())
                            .child(text(rooms, 12.5, GRAY)),
                    )
                    .when(a.open, |d| d.child(chip("Open now", GREEN)))
                    .when(!a.open, |d| {
                        d.cursor_pointer()
                            .hover(|s| s.bg(rgb(RAISED)))
                            .child(text("Switch", 13.5, SAND))
                            .child(icon("swap", 16., SAND))
                            .on_click(cx.listener(move |v, _, w, cx| {
                                v.switch_account(&id, w, cx);
                                cx.notify()
                            }))
                    }),
            )
        }
        list.when(self.accounts.len() < accounts::MOST, |d| {
            d.child(choice(
                "add-account",
                "plus",
                "Add an account",
                "Create one, sign in with your phone or restore a backup",
                cx,
                Self::add_account,
            ))
        })
    }
    fn account_page(&self, cx: &mut Cx) -> Div {
        let status = self.status_of(&self.mesh.person());
        let linked = self.mesh.linked().len();
        let body = col().child(
            row()
                .gap_3()
                .p_3()
                .rounded(px(18.))
                .bg(rgb(SIDE))
                .child(self.faced(None, 58., false, !self.offline))
                .child(
                    col()
                        .flex_1()
                        .min_w_0()
                        .child(title(self.config.name.clone(), 18.).truncate())
                        .child(
                            text(status.unwrap_or_else(|| "No status".into()), 13., GRAY)
                                .truncate(),
                        ),
                )
                .child(button(
                    "edit",
                    "pencil",
                    "Edit profile",
                    ACCENT,
                    cx,
                    |v, w, cx| v.show(Panel::Preferences, w, cx),
                )),
        );
        let body = body
            .child(head("Accounts on this PC"))
            .child(self.account_list(cx))
            .child(head("Keep it safe"))
            .child(choice(
                "phone",
                "mobile",
                "Phone and other PCs",
                if self.mesh.signed_in() {
                    "This PC is signed in from your main device".to_owned()
                } else if linked > 0 {
                    format!("{linked} signed in as you")
                } else {
                    "Use this account on your phone too".to_owned()
                },
                cx,
                |v, w, cx| {
                    v.field = input::new(cx, "Code from the other PC", "");
                    v.show(Panel::Phone, w, cx)
                },
            ));
        if self.mesh.signed_in() {
            return body;
        }
        body.child(choice(
            "backup",
            "lock",
            "Back up this account",
            "One file with your rooms and chats, locked with a password",
            cx,
            Self::make_backup,
        ))
        .child(
            row()
                .id("delete-account")
                .mt_3()
                .gap_3()
                .px_3()
                .py(px(10.))
                .rounded(px(12.))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(RED).opacity(0.14)))
                .child(badge_icon("trash", 34., ROSE))
                .child(title("Delete this account", 14.5).text_color(rgb(ROSE)))
                .on_click(cx.listener(|v, _, w, cx| {
                    v.show(Panel::Delete, w, cx);
                    cx.notify()
                })),
        )
    }
    pub(super) fn delete_panel(&self, cx: &mut Cx) -> Div {
        if self.deleting {
            return col().child(Self::progress("deleting", "Saying goodbye to your rooms…"));
        }
        let fact = |sym: &str, s: String| {
            row()
                .gap_3()
                .items_start()
                .child(icon(sym, 18., ROSE))
                .child(text(s, 14., INK).flex_1().min_w_0())
        };
        let rooms: Vec<_> = self.config.rooms.iter().map(|r| r.name.as_str()).collect();
        col()
            .gap_4()
            .child(
                col()
                    .gap_3()
                    .p_4()
                    .rounded(px(16.))
                    .bg(rgb(SIDE))
                    .when(!rooms.is_empty(), |d| {
                        d.child(fact("leave", format!("You leave {}.", rooms.join(", "))))
                            .child(fact(
                                "crown",
                                "A room you own goes to the member with the highest role. Do this while your friends are online, so they get it.".into(),
                            ))
                    })
                    .child(fact(
                        "trash",
                        "Your profile, chats and keys are erased from this PC. Nobody can bring them back, unless you have a backup.".into(),
                    ))
                    .child(fact(
                        "folder",
                        "Files you received and saved stay on this PC.".into(),
                    )),
            )
            .child(
                row()
                    .gap_2()
                    .justify_end()
                    .child(button("keep-account", "", "Keep it", RAISED, cx, |v, w, cx| {
                        v.open_settings(0, w, cx)
                    }))
                    .child(self.careful(
                        "delete-for-good".into(),
                        "Delete account",
                        "Delete it for good?",
                        cx,
                        Self::delete_account,
                    )),
            )
    }
    fn voice_page(&self, cx: &mut Cx) -> Div {
        let empty = (vec![], vec![]);
        let (inputs, outputs) = self.endpoints.as_ref().unwrap_or(&empty);
        col()
            .child(
                row()
                    .gap_3()
                    .items_start()
                    .child(self.endpoint_list(true, inputs, cx).flex_1().min_w_0())
                    .child(self.endpoint_list(false, outputs, cx).flex_1().min_w_0()),
            )
            .child(head("Your voice"))
            .child(option(
                "filter",
                "mic",
                "Noise suppression",
                "Keeps fans and keyboards out of your voice",
                self.config.noise_suppression,
                cx,
                |v, _, cx| {
                    v.config.noise_suppression = !v.config.noise_suppression;
                    v.mesh
                        .suppress
                        .store(v.config.noise_suppression, Ordering::Relaxed);
                    v.save(cx)
                },
            ))
            .child(head("In calls"))
            .child(option(
                "share-preview",
                "eye",
                "Show what I’m sharing",
                "A small live picture of your own screen",
                self.config.share_preview,
                cx,
                |v, _, cx| {
                    v.config.share_preview = !v.config.share_preview;
                    v.save(cx)
                },
            ))
            .child(option(
                "spatial",
                "radar",
                "3D sound",
                "Hear each voice from its own place around you",
                self.config.spatial_sound,
                cx,
                |v, _, cx| {
                    v.config.spatial_sound = !v.config.spatial_sound;
                    if !v.config.spatial_sound {
                        v.config.spatial.enabled = false;
                        v.sync_positions()
                    }
                    v.save(cx)
                },
            ))
            .when(self.config.spatial_sound, |d| {
                d.child(choice(
                    "spatial-place",
                    "headphones",
                    "Place the voices",
                    "Where you hear each person",
                    cx,
                    |v, w, cx| v.show(Panel::Spatial, w, cx),
                ))
            })
    }
    fn look_page(&self, cx: &mut Cx) -> Div {
        col().child(self.size_setting(cx)).child(option(
            "motion",
            "motion",
            "Animations",
            "Moving pictures, banners and panels",
            !self.config.reduce_motion,
            cx,
            |v, _, cx| {
                v.config.reduce_motion = !v.config.reduce_motion;
                cx.set_reduce_motion(v.config.reduce_motion);
                v.save(cx)
            },
        ))
    }
    fn connection_page(&self, cx: &mut Cx) -> Div {
        col()
            .child(choice(
                "network",
                "wifi",
                "A friend doesn’t show up",
                "Connect to them by hand, or add a relay",
                cx,
                |v, w, cx| v.show(Panel::Help, w, cx),
            ))
            .child(choice(
                "paired",
                "screen",
                "Saved devices",
                "Devices you have met in this room, and blocked ones",
                cx,
                |v, w, cx| v.show(Panel::Devices, w, cx),
            ))
            .child(head("Updates"))
            .child(self.update_settings(cx))
            .child(option(
                "local-updates",
                "users",
                "Updates from friends",
                "Friends in a room pass new versions on, also without internet",
                self.config.lan_updates,
                cx,
                |v, _, cx| {
                    v.config.lan_updates = !v.config.lan_updates;
                    v.mesh
                        .updates
                        .enabled
                        .store(v.config.lan_updates, Ordering::Relaxed);
                    v.save(cx)
                },
            ))
    }
    pub(super) fn settings(&self, w: &Window, cx: &mut Cx) -> Div {
        let height = (w.viewport_size().height - px(150.)).min(px(560.));
        let mut side = col().w(px(188.)).flex_none().gap_1();
        for (i, (sym, name)) in PAGES.into_iter().enumerate() {
            let here = self.page == i;
            side = side.child(
                row()
                    .id(("settings-page", i))
                    .h(px(42.))
                    .px_3()
                    .gap_3()
                    .rounded(px(12.))
                    .cursor_pointer()
                    .when(here, |d| d.bg(rgb(RAISED)))
                    .hover(|s| s.bg(rgb(RAISED)))
                    .child(icon(sym, 18., if here { SAND } else { GRAY }))
                    .child(title(name, 14.).text_color(rgb(if here { INK } else { GRAY })))
                    .on_click(cx.listener(move |v, _, _, cx| {
                        v.settings_page(i, cx);
                        cx.notify()
                    })),
            )
        }
        let page = match self.page {
            1 => self.voice_page(cx),
            2 => self.look_page(cx),
            3 => self.connection_page(cx),
            _ => self.account_page(cx),
        };
        row()
            .h(height)
            .items_start()
            .gap_4()
            .child(
                side.h_full().child(div().flex_1()).child(
                    text(concat!("Sandio ", env!("CARGO_PKG_VERSION")), 12., GRAY)
                        .px_3()
                        .pb_1(),
                ),
            )
            .child(
                div()
                    .id(("settings-body", self.page))
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_y_scroll()
                    .child(self.enter_panel(("settings", self.page), page)),
            )
    }
}
