use super::*;

/// The one-time code on screen, then the numbers to compare with the phone.
pub(super) struct Linking {
    code: NetworkRoom,
    phone: Option<(String, String)>,
    accepted: bool,
}

impl Room {
    pub(super) fn stop_linking(&mut self) {
        if self.linking.take().is_some() {
            let _ = self.mesh.cancel_device();
        }
    }
    pub(super) fn pair_event(&mut self, event: peer::Pairing, cx: &mut Cx) {
        let Some(linking) = &mut self.linking else {
            return;
        };
        match event.state.as_str() {
            "check" => {
                if let Ok(check) = peer::decode(&event.check) {
                    linking.phone = Some((event.name, crate::mesh::pairing::numbers(check)));
                }
            }
            "done" => {
                self.linking = None;
                self.notify(
                    format!("{} is linked. Your rooms are on it now.", event.name),
                    cx,
                );
            }
            _ => {
                self.linking = None;
                self.notify("That code has ended. Show a new one to try again.", cx);
            }
        }
    }
    fn start_linking(&mut self, _: &mut Window, cx: &mut Cx) {
        let Ok(code) = NetworkRoom::create("Phone") else {
            self.notify("Couldn’t create a code.", cx);
            return;
        };
        if self.command(self.mesh.invite_device(&code.secret), cx) {
            self.linking = Some(Linking {
                code,
                phone: None,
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
    pub(super) fn phone_panel(&self, cx: &mut Cx) -> Div {
        let body = col().gap_3();
        let Some(linking) = &self.linking else {
            return self.linked_list(body, cx);
        };
        let digits = |s: &str| {
            row()
                .justify_center()
                .py_4()
                .rounded(px(16.))
                .bg(rgb(BASE))
                .border_1()
                .border_color(rgb(LINE))
                .child(text(s.to_owned(), 25., SAND).font_family("Consolas"))
        };
        let progress = |id: &'static str, s: &'static str| {
            row()
                .h(px(44.))
                .gap_3()
                .px_4()
                .rounded(px(14.))
                .bg(rgb(ACCENT).opacity(0.1))
                .child(spinner(id, 17., SAND))
                .child(text(s, 14., SAND))
        };
        let Some((name, check)) = &linking.phone else {
            return body
                .child(text(
                    "Open Sandio on your phone, choose Link this phone and type this code. It works once, for 10 minutes.",
                    14.,
                    GRAY,
                ))
                .child(digits(&linking.code.code()))
                .child(progress("phone-wait", "Waiting for your phone…"))
                .child(row().justify_end().child(button(
                    "cancel-phone",
                    "",
                    "Cancel",
                    RAISED,
                    cx,
                    |v, _, _| v.stop_linking(),
                )));
        };
        let body = body
            .child(
                row()
                    .gap_3()
                    .child(badge_icon("mobile", 42., SAND))
                    .child(title(format!("{name} found this PC"), 16.)),
            )
            .child(digits(check));
        if linking.accepted {
            return body.child(progress(
                "phone-confirm",
                "Now confirm on the phone. Your rooms follow right after.",
            ));
        }
        body.child(text(
            "Continue only if your phone shows the same numbers. It will read and write as you in all your rooms.",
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
    fn linked_list(&self, body: Div, cx: &mut Cx) -> Div {
        let devices = self.mesh.linked();
        let mut body = body.child(text(
            "Link a phone to be yourself on it: the same rooms, messages and role. Everyone in your rooms needs Sandio 0.12 first.",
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
        body.child(row().justify_end().child(button(
            "link-phone",
            "",
            "Link a phone",
            ACCENT,
            cx,
            Self::start_linking,
        )))
    }
}
