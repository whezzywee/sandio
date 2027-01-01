//! Being the same person on more than one device. A code on one screen, scanned or typed on
//! the other, and then the same numbers on both.
use super::*;

/// A one-time code and what it is for.
pub(super) struct Linking {
    code: [u8; 10],
    art: Option<Arc<Image>>,
    /// This PC wants to become one of someone's devices, instead of adding one.
    joining: bool,
    /// The code was typed in from the other device's screen.
    typed: bool,
    other: Option<(String, String)>,
    accepted: bool,
}
/// What the camera reads: the code, and the key of the device that shows it, so nobody
/// else can answer.
fn ticket(code: &[u8; 10], key: &str, joining: bool) -> String {
    format!(
        "SANDIO:1:{}:{key}:{}",
        peer::hex(code),
        if joining { 'J' } else { 'I' }
    )
    .to_uppercase()
}

impl Room {
    pub(super) fn stop_linking(&mut self) {
        if self.linking.take().is_some() {
            let _ = self.mesh.cancel_device();
        }
    }
    pub(super) fn pair_event(&mut self, event: peer::Pairing, w: &mut Window, cx: &mut Cx) {
        let Some(linking) = &mut self.linking else {
            return;
        };
        match event.state.as_str() {
            "check" => {
                if let Ok(check) = peer::decode(&event.check) {
                    linking.other = Some((event.name, crate::mesh::pairing::numbers(check)));
                    // After a lost connection the numbers are new and need a new answer.
                    linking.accepted = linking.joining;
                }
            }
            "done" => {
                let joining = linking.joining;
                self.linking = None;
                if joining {
                    self.notify("Signed in. Your rooms are on their way.", cx);
                    self.close(w, cx)
                } else {
                    self.notify(
                        format!("{} is linked. Your rooms are on it now.", event.name),
                        cx,
                    )
                }
            }
            _ => {
                self.linking = None;
                self.notify("That code has ended. Show a new one to try again.", cx);
            }
        }
    }
    fn show_code(&mut self, joining: bool, cx: &mut Cx) {
        let mut code = [0; 10];
        if getrandom::fill(&mut code).is_err() {
            self.notify("Couldn’t create a code.", cx);
            return;
        }
        self.stop_linking();
        let sent = if joining {
            let name = std::env::var("COMPUTERNAME").unwrap_or_default();
            self.mesh
                .join_device(&code, &room::clean_name(&name, "PC"), true)
        } else {
            self.mesh.invite_device(&code, None)
        };
        if self.command(sent, cx) {
            let art = crate::qr::svg(&ticket(&code, &peer::hex(&self.mesh.key), joining));
            self.linking = Some(Linking {
                code,
                art: art
                    .ok()
                    .map(|s| Arc::new(Image::from_bytes(ImageFormat::Svg, s.into_bytes()))),
                joining,
                typed: false,
                other: None,
                accepted: joining,
            });
        }
    }
    pub(super) fn show_sign_in(&mut self, _: &mut Window, cx: &mut Cx) {
        self.show_code(true, cx)
    }
    /// The code that a new device shows, typed here.
    pub(super) fn link_code(&mut self, w: &mut Window, cx: &mut Cx) {
        if self.linking.is_some() || self.mesh.signed_in() {
            return;
        }
        let Some(code) = room::parse(self.field.read(cx).content.trim()) else {
            self.notify("Check the code. It should have 16 letters and numbers.", cx);
            return;
        };
        if self.command(self.mesh.invite_device(&code, None), cx) {
            self.field.update(cx, |i, cx| i.reset(w, cx));
            self.linking = Some(Linking {
                code,
                art: None,
                joining: false,
                typed: true,
                other: None,
                accepted: false,
            });
        }
    }
    fn answer_phone(&mut self, yes: bool, cx: &mut Cx) {
        if self.command(self.mesh.answer_device(yes), cx)
            && let Some(linking) = &mut self.linking
        {
            linking.accepted = yes;
        }
    }
    /// This PC no longer belongs to that account. The rest happens at the next start.
    pub(super) fn signed_out(&mut self, cx: &mut Cx) {
        if crate::trust::sign_out(&self.mesh.dir).is_ok() {
            self.restart(cx)
        } else {
            self.notify("Couldn’t sign out. Check your Sandio folder.", cx)
        }
    }
    pub(super) fn progress(id: &'static str, s: impl Into<SharedString>) -> Div {
        row()
            .min_h(px(44.))
            .gap_3()
            .px_4()
            .py_2()
            .rounded(px(14.))
            .bg(rgb(ACCENT).opacity(0.1))
            .child(spinner(id, 17., SAND))
            .child(text(s, 14., SAND).flex_1().min_w_0())
    }
    fn digits(s: &str, n: f32) -> Div {
        row()
            .justify_center()
            .py_3()
            .rounded(px(16.))
            .bg(rgb(BASE))
            .border_1()
            .border_color(rgb(LINE))
            .child(text(s.to_owned(), n, SAND).font_family("Consolas"))
    }
    /// The code while nobody has used it, then the numbers to compare.
    fn linking_steps(&self, linking: &Linking, cx: &mut Cx) -> Div {
        let body = col().gap_3();
        let Some((name, check)) = &linking.other else {
            if linking.typed {
                return body.child(Self::progress("link-wait", "Looking for the other device…"));
            }
            return body
                .when_some(linking.art.clone(), |d, art| {
                    d.child(
                        row().justify_center().child(
                            img(art)
                                .size(px(if linking.joining { 224. } else { 204. }))
                                .rounded(px(14.)),
                        ),
                    )
                })
                .child(Self::digits(&room::format_code(&linking.code), 19.))
                .child(Self::progress(
                    "link-wait",
                    if linking.joining {
                        "Waiting for your phone…"
                    } else {
                        "Waiting for the other device…"
                    },
                ));
        };
        let body = body
            .child(
                row()
                    .gap_3()
                    .child(badge_icon("mobile", 42., SAND))
                    .child(title(
                        if linking.joining {
                            format!("Signing in as {name}")
                        } else {
                            format!("{name} wants to join")
                        },
                        16.,
                    )),
            )
            .child(Self::digits(check, 25.));
        if linking.accepted {
            return body.child(Self::progress(
                "link-confirm",
                "Check that the other device shows the same numbers, then confirm there.",
            ));
        }
        body.child(text(
            "Continue only if the other device shows the same numbers. It will read and write as you in all your rooms.",
            14.,
            GRAY,
        ))
        .child(
            row()
                .gap_2()
                .justify_end()
                .child(button("wrong-phone", "", "Don’t match", RAISED, cx, |v, _, cx| {
                    v.answer_phone(false, cx)
                }))
                .child(button("right-phone", "check", "Numbers match", ACCENT, cx, |v, _, cx| {
                    v.answer_phone(true, cx)
                })),
        )
    }
    /// The first screen of a new PC, for someone who already has Sandio on a phone.
    pub(super) fn sign_in_form(&self, cx: &mut Cx) -> Div {
        let body = col().gap_3().w_full().max_w(px(400.));
        if self.mesh.signed_in() {
            return body
                .child(row().gap_3().child(self.avatar(None, 56., false)).child(
                    col()
                        .child(title(format!("Hi {}", self.config.name), 22.))
                        .child(text("You’re signed in on this PC.", 14., GRAY)),
                ))
                .child(Self::progress(
                    "rooms-wait",
                    "Your rooms show up here as soon as your main device is online. Join or create one there if you have none yet.",
                ))
                .child(row().justify_end().child(self.sign_out_button(cx)));
        }
        let body = body.child(title("Sign in with your phone", 23.));
        let Some(linking) = &self.linking else {
            return body
                .child(text(
                    "Scan a code with Sandio on your phone and this PC has the same name, rooms and messages.",
                    14.,
                    GRAY,
                ))
                .child(
                    button("new-code", "mobile", "Show a code", ACCENT, cx, Self::show_sign_in)
                        .h(px(46.)),
                )
                .child(self.restore_button(cx));
        };
        body.when(linking.other.is_none(), |d| {
            d.child(text(
                "On your phone, open Sandio, then You, Your devices, Sign in on a PC, and point the camera here. You can also type the code.",
                14.,
                GRAY,
            ))
        })
        .child(self.linking_steps(linking, cx))
        .when(linking.other.is_none(), |d| d.child(self.restore_button(cx)))
    }
    fn restore_button(&self, cx: &mut Cx) -> Stateful<Div> {
        button("restore", "lock", "Restore a backup", RAISED, cx, Self::pick_backup).h(px(42.))
    }
    fn sign_out_button(&self, cx: &mut Cx) -> Stateful<Div> {
        self.careful(
            "sign-out".into(),
            "Sign out",
            "Sign out and remove the rooms from this PC?",
            cx,
            |v, _, cx| {
                // The engine tells the other devices first and then says it is done.
                if v.offline || v.mesh.unlink_device("").is_err() {
                    v.signed_out(cx)
                }
            },
        )
    }
    pub(super) fn phone_panel(&self, w: &Window, cx: &mut Cx) -> Div {
        if self.mesh.signed_in() {
            return col()
                .gap_3()
                .child(text(
                    format!(
                        "This PC is signed in as {} from your main device. It has the same rooms and messages, and follows when you add or leave a room there.",
                        self.config.name
                    ),
                    14.,
                    GRAY,
                ))
                .child(row().justify_end().child(self.sign_out_button(cx)));
        }
        let Some(linking) = &self.linking else {
            return self.linked_list(w, cx);
        };
        col()
            .gap_3()
            .when(linking.other.is_none() && !linking.typed, |d| {
                d.child(text(
                    "On your phone, open Sandio, choose “I have Sandio on my PC” and scan this. You can also type the code. It works once, for 10 minutes.",
                    14.,
                    GRAY,
                ))
            })
            .child(self.linking_steps(linking, cx))
            .when(linking.other.is_none(), |d| {
                d.child(row().justify_end().child(button(
                    "cancel-phone",
                    "",
                    "Cancel",
                    RAISED,
                    cx,
                    |v, _, _| v.stop_linking(),
                )))
            })
    }
    fn linked_list(&self, w: &Window, cx: &mut Cx) -> Div {
        let devices = self.mesh.linked();
        let mut body = col().gap_3().child(text(
            "Be yourself on more devices: the same rooms, messages and role.",
            14.,
            GRAY,
        ));
        let full = devices.len() >= 4;
        for d in devices {
            let on = peer_id(&d.key).is_some_and(|id| self.members.contains_key(&id));
            let key = d.key.clone();
            body = body.child(
                row()
                    .gap_3()
                    .p_3()
                    .rounded(px(14.))
                    .bg(rgb(SIDE))
                    .child(badge_icon("mobile", 36., SAND))
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .child(title(d.name.clone(), 15.).truncate())
                            .child(text(
                                if on { "In this room now" } else { "Linked" },
                                13.,
                                if on { GREEN } else { GRAY },
                            )),
                    )
                    .child(self.careful(
                        format!("unlink-{}", d.key),
                        "Unlink",
                        "Unlink it?",
                        cx,
                        move |v, _, cx| {
                            v.command(v.mesh.unlink_device(&key), cx);
                        },
                    )),
            );
        }
        if full {
            return body.child(text("Unlink a device to add another.", 13., GRAY));
        }
        body.child(choice(
            "link-phone",
            "qr",
            "Link a phone",
            "Shows a code to scan with Sandio on your phone",
            cx,
            |v, _, cx| v.show_code(false, cx),
        ))
        .child(div().h(px(1.)).bg(rgb(LINE)))
        .child(text(
            "Linking another PC? Choose Sign in on it and type the code it shows.",
            13.,
            GRAY,
        ))
        .child(
            row()
                .gap_2()
                .child(div().flex_1().min_w_0().child(entry(&self.field, w, cx)))
                .child(button("link-code", "", "Link", RAISED, cx, Self::link_code).h(px(42.))),
        )
    }
}

#[cfg(test)]
#[core::prelude::v1::test]
fn tickets_fit_the_code() {
    let t = ticket(&[0xab; 10], &"0f".repeat(32), true);
    assert_eq!(
        t,
        format!("SANDIO:1:{}:{}:J", "AB".repeat(10), "0F".repeat(32))
    );
    assert!(
        crate::qr::svg(&t)
            .unwrap()
            .contains("viewBox=\"0 0 43 43\"")
    );
}
