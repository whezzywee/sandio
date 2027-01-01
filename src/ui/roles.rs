//! Roles a room made up itself: a name, a color and a small icon. They only look nice;
//! what someone may do still comes from owner, admin, moderator and member.
use super::*;
use profiles::Artwork;

pub(super) const MOST: usize = 25;
pub(super) const COLORS: [u32; 12] = [
    0xffab6e, 0xff7a82, 0xff8fd0, 0xc79bff, 0x8f9dff, 0x6fc3ff, 0x5fe0d0, 0x6fe08f, 0xc4e36a,
    0xffd75e, 0xd9b38c, 0xc9ccd8,
];
/// Quick icons. Any other emoji can be typed, and any picture chosen.
const ICONS: [&str; 24] = [
    "⭐", "👑", "🔥", "🎮", "🎧", "🎨", "🛠️", "💻", "📚", "🎬", "⚽", "🚀", "🌙", "☕", "🍕", "🐱",
    "🐶", "🦊", "🐸", "🌸", "💎", "🏆", "⚡", "🍀",
];
#[derive(Clone)]
pub(super) enum Sign {
    None,
    Letter(String),
    Art(Artwork),
}
#[derive(Clone)]
pub(super) struct Role {
    pub id: String,
    pub name: String,
    pub color: u32,
    icon: String,
    at: u64,
    sign: Sign,
}
#[derive(Default)]
pub(super) struct Extras {
    pub roles: Vec<Role>,
    /// Role ids by person.
    given: BTreeMap<String, Vec<String>>,
    pub voice: BTreeMap<String, String>,
    pub status: BTreeMap<String, String>,
}
/// A role while it is being made or changed.
pub(super) struct RoleForm {
    id: Option<String>,
    color: u32,
    icon: String,
    sign: Sign,
    at: u64,
}
fn sign(icon: &str) -> Sign {
    use base64::prelude::*;
    match icon.strip_prefix("b64:") {
        Some(data) => BASE64_STANDARD
            .decode(data)
            .ok()
            .and_then(looks::art)
            .map_or(Sign::None, Sign::Art),
        None if icon.is_empty() => Sign::None,
        None => Sign::Letter(icon.to_owned()),
    }
}
impl RoleForm {
    pub(super) fn fresh(&self) -> bool {
        self.id.is_none()
    }
}
impl Extras {
    pub(super) fn read(e: peer::Extras, old: Option<&Self>) -> Self {
        let roles = e
            .roles
            .into_iter()
            .take(MOST)
            .map(|r| Role {
                // Pictures keep their place in memory while they stay the same.
                sign: old
                    .and_then(|o| o.roles.iter().find(|o| o.icon == r.icon))
                    .map_or_else(|| sign(&r.icon), |o| o.sign.clone()),
                id: r.id,
                name: r.name,
                color: r.color,
                icon: r.icon,
                at: r.at,
            })
            .collect();
        Self {
            roles,
            given: e.given,
            voice: e.voice,
            status: e.status,
        }
    }
    pub(super) fn of(&self, person: &str) -> impl Iterator<Item = &Role> {
        let ids = self.given.get(person).map_or(&[][..], Vec::as_slice);
        self.roles.iter().filter(move |r| ids.contains(&r.id))
    }
}
impl Room {
    pub(super) fn room_extras(&self) -> Option<&Extras> {
        self.extras.get(&self.tag()?)
    }
    fn sign_of(&self, id: impl Into<ElementId>, sign: &Sign, n: f32) -> Option<AnyElement> {
        Some(match sign {
            Sign::None => return None,
            Sign::Letter(s) => row()
                .flex_none()
                .text_size(px(n * 0.86))
                .line_height(px(n * 1.2))
                .child(s.clone())
                .into_any_element(),
            Sign::Art(art) => div()
                .relative()
                .size(px(n))
                .flex_none()
                .child(self.cover(id, Some(art), n * 0.2))
                .into_any_element(),
        })
    }
    /// Their first role's color and icon go with the name everywhere.
    pub(super) fn first_role(&self, person: &str) -> Option<&Role> {
        self.room_extras()?.of(person).next()
    }
    pub(super) fn named(
        &self,
        key: impl Into<SharedString>,
        person: Option<&str>,
        name: String,
        n: f32,
    ) -> Div {
        let role = person.and_then(|p| self.first_role(p));
        row()
            .gap(px(5.))
            .min_w_0()
            .child(
                title(name, n)
                    .min_w_0()
                    .truncate()
                    .when_some(role, |d, r| d.text_color(rgb(r.color))),
            )
            .children(role.and_then(|r| {
                let id = SharedString::from(format!("sign-{}-{}", key.into(), r.id));
                let sign = self.sign_of(id.clone(), &r.sign, n + 2.)?;
                let tip = tip(r.name.clone());
                Some(div().id(id).flex_none().tooltip(tip).child(sign))
            }))
    }
    /// The rank in this room and every role, as little labels.
    pub(super) fn chips_of(&self, person: &str, role: Option<&str>) -> Vec<AnyElement> {
        let pill = |color: u32| {
            row()
                .h(px(25.))
                .px(px(9.))
                .gap(px(5.))
                .rounded_full()
                .bg(rgba(0x0c0a1499))
                .border_1()
                .border_color(rgb(color).opacity(0.45))
        };
        let word = |s: &str, color: u32| {
            text(s.to_owned(), 12.5, color).font_weight(FontWeight::SEMIBOLD)
        };
        let mut all = vec![];
        if let Some(role) = role.filter(|r| rank(r) >= 2) {
            all.push(
                pill(SAND)
                    .child(icon(if role == "owner" { "crown" } else { "shield" }, 13., SAND))
                    .child(word(moderation::label(role), SAND))
                    .into_any_element(),
            )
        }
        for (i, r) in self.room_extras().into_iter().flat_map(|e| e.of(person)).enumerate() {
            all.push(
                pill(r.color)
                    .children(self.sign_of(("chip-sign", i), &r.sign, 15.))
                    .child(word(&r.name, r.color))
                    .into_any_element(),
            )
        }
        all
    }
    /// The roles of one person, to switch on and off.
    pub(super) fn role_lines(&self, person: &str, cx: &mut Cx) -> Vec<AnyElement> {
        let Some(e) = self.room_extras() else {
            return vec![];
        };
        let given: Vec<String> = e.of(person).map(|r| r.id.clone()).collect();
        e.roles
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let on = given.contains(&r.id);
                let (mut next, key) = (given.clone(), format!("member:{person}"));
                if on {
                    next.retain(|id| *id != r.id)
                } else {
                    next.push(r.id.clone())
                }
                row()
                    .id(("give-role", i))
                    .h(px(34.))
                    .px_3()
                    .gap_3()
                    .rounded(px(11.))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(RAISED)))
                    .child(
                        row()
                            .size(px(18.))
                            .flex_none()
                            .justify_center()
                            .rounded(px(5.))
                            .border_1()
                            .border_color(rgb(r.color))
                            .when(on, |d| d.bg(rgb(r.color)).child(icon("check", 13., DARK))),
                    )
                    .child(
                        text(r.name.clone(), 14., r.color)
                            .flex_1()
                            .min_w_0()
                            .truncate(),
                    )
                    .children(self.sign_of(("give-sign", i), &r.sign, 17.))
                    .on_click(cx.listener(move |v, _, _, cx| {
                        if next.len() > 10 {
                            v.notify("One person can have up to 10 roles.", cx)
                        } else if let Some(tag) = v.tag() {
                            let sent = v.mesh.extra(tag, &key, serde_json::json!(next));
                            v.command(sent, cx);
                        }
                        cx.stop_propagation();
                        cx.notify()
                    }))
                    .into_any_element()
            })
            .collect()
    }
    pub(super) fn open_roles(&mut self, w: &mut Window, cx: &mut Cx) {
        self.role_form = None;
        self.show(Panel::Roles, w, cx)
    }
    fn edit_role(&mut self, role: Option<&Role>, w: &mut Window, cx: &mut Cx) {
        self.field = input::new(cx, "Role name", role.map_or("", |r| &r.name));
        let count = self.room_extras().map_or(0, |e| e.roles.len());
        self.role_form = Some(match role {
            Some(r) => RoleForm {
                id: Some(r.id.clone()),
                color: r.color,
                icon: r.icon.clone(),
                sign: r.sign.clone(),
                at: r.at,
            },
            None => RoleForm {
                id: None,
                color: COLORS[count % COLORS.len()],
                icon: String::new(),
                sign: Sign::None,
                at: std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |t| t.as_millis() as u64),
            },
        });
        self.field.focus_handle(cx).focus(w, cx)
    }
    pub(super) fn role_icon(&mut self, data: &[u8], cx: &mut Cx) {
        use base64::prelude::*;
        if let Some(form) = &mut self.role_form {
            form.icon = format!("b64:{}", BASE64_STANDARD.encode(data));
            form.sign = sign(&form.icon);
            cx.notify()
        }
    }
    pub(super) fn save_role(&mut self, w: &mut Window, cx: &mut Cx) {
        let name = self.field.read(cx).content.trim().to_owned();
        let Some((tag, form)) = self.tag().zip(self.role_form.as_ref()) else {
            return;
        };
        if name.is_empty() || room::clean_name(&name, "") != name {
            return self.notify("Use a name of 1 to 32 characters.", cx);
        }
        let Some(id) = form.id.clone().or_else(|| {
            let mut id = [0u8; 8];
            getrandom::fill(&mut id).ok()?;
            Some(id.iter().map(|b| format!("{b:02x}")).collect())
        }) else {
            return;
        };
        let value = serde_json::json!({"name":name,"color":form.color,"icon":form.icon,"at":form.at});
        let sent = self.mesh.extra(tag, &format!("role:{id}"), value);
        if self.command(sent, cx) {
            self.role_form = None;
            self.neutral.focus(w, cx);
            cx.notify()
        }
    }
    pub(super) fn roles_panel(&self, w: &Window, cx: &mut Cx) -> Div {
        let Some(form) = &self.role_form else {
            return self.role_list(cx);
        };
        let mut colors = row().flex_wrap().gap_2();
        for (i, c) in COLORS.into_iter().enumerate() {
            colors = colors.child(
                row()
                    .id(("role-color", i))
                    .size(px(34.))
                    .justify_center()
                    .rounded_full()
                    .bg(rgb(c))
                    .cursor_pointer()
                    .hover(|s| s.opacity(0.85))
                    .when(form.color == c, |d| d.child(icon("check", 17., DARK)))
                    .on_click(cx.listener(move |v, _, _, cx| {
                        if let Some(f) = &mut v.role_form {
                            f.color = c
                        }
                        cx.notify()
                    })),
            );
        }
        let set = |v: &mut Room, s: &str| {
            if let Some(f) = &mut v.role_form {
                f.icon = s.to_owned();
                f.sign = sign(s)
            }
        };
        let cell = |id: ElementId| {
            row()
                .id(id)
                .size(px(40.))
                .justify_center()
                .rounded(px(10.))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(RAISED)))
        };
        let mut icons = row().flex_wrap().gap(px(3.)).child(
            cell("role-no-icon".into())
                .tooltip(tip("No icon"))
                .child(icon("close", 16., GRAY))
                .on_click(cx.listener(move |v, _, _, cx| {
                    set(v, "");
                    cx.notify()
                })),
        );
        for (i, c) in ICONS.into_iter().enumerate() {
            icons = icons.child(
                cell(("role-sign", i).into())
                    .text_size(px(22.))
                    .when(form.icon == c, |d| d.bg(rgb(RAISED)))
                    .child(c)
                    .on_click(cx.listener(move |v, _, _, cx| {
                        set(v, c);
                        cx.notify()
                    })),
            );
        }
        let name = self.field.read(cx).content.trim().to_owned();
        let sample = if name.is_empty() { "Role name".to_owned() } else { name };
        col()
            .gap_3()
            .child(
                row()
                    .gap_3()
                    .p_3()
                    .rounded(px(14.))
                    .bg(rgb(SIDE))
                    .child(self.avatar(None, "", 40., false))
                    .child(
                        title(self.config.name.clone(), 15.)
                            .text_color(rgb(form.color))
                            .truncate(),
                    )
                    .children(self.sign_of("role-sample", &form.sign, 18.))
                    .child(div().flex_1())
                    .child(chip(sample, form.color)),
            )
            .child(entry(&self.field, w, cx))
            .child(title("Color", 14.))
            .child(colors)
            .child(
                row().child(title("Icon", 14.).flex_1()).child(if self.picking {
                    spinner("role-busy", 18., SAND).into_any_element()
                } else {
                    button("role-picture", "image", "Use a picture or GIF", RAISED, cx, |v, _, cx| {
                        v.choose(Picker::Role, cx)
                    })
                    .h(px(32.))
                    .into_any_element()
                }),
            )
            .child(icons)
            .child(
                row()
                    .gap_2()
                    .justify_end()
                    .child(button("role-back", "", "Back", RAISED, cx, |v, w, cx| {
                        v.role_form = None;
                        v.neutral.focus(w, cx)
                    }))
                    .child(button("role-save", "check", "Save role", ACCENT, cx, Self::save_role)),
            )
    }
    fn role_list(&self, cx: &mut Cx) -> Div {
        let roles = self.room_extras().map_or(&[][..], |e| &e.roles);
        let mut list = col()
            .id("role-list")
            .gap_2()
            .max_h(px(380.))
            .overflow_y_scroll();
        for (i, r) in roles.iter().enumerate() {
            let has = self.room_extras().map_or(0, |e| {
                let here = self.open().map_or(&[][..], |o| &o.members);
                here.iter().filter(|m| e.of(&m.key).any(|x| x.id == r.id)).count()
            });
            let (edit, gone) = (r.clone(), r.id.clone());
            list = list.child(
                row()
                    .flex_none()
                    .gap_3()
                    .p_2()
                    .pl_3()
                    .rounded(px(13.))
                    .bg(rgb(SIDE))
                    .child(
                        row().size(px(30.)).flex_none().justify_center().child(
                            self.sign_of(("role-line", i), &r.sign, 24.)
                                .unwrap_or_else(|| dot(r.color).size(px(14.)).into_any_element()),
                        ),
                    )
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .child(title(r.name.clone(), 14.5).text_color(rgb(r.color)).truncate())
                            .child(text(
                                match has {
                                    0 => "Nobody yet".to_owned(),
                                    1 => "1 person".into(),
                                    n => format!("{n} people"),
                                },
                                12.5,
                                GRAY,
                            )),
                    )
                    .child(round(
                        ("role-edit", i),
                        "pencil",
                        "Change",
                        32.,
                        (SIDE, INK),
                        cx,
                        move |v, w, cx| v.edit_role(Some(&edit), w, cx),
                    ))
                    .child(
                        self.careful(format!("role-gone-{}", r.id), "Delete", "Delete it?", cx, move |v, _, cx| {
                            if let Some(tag) = v.tag() {
                                let sent =
                                    v.mesh.extra(tag, &format!("role:{gone}"), serde_json::Value::Null);
                                v.command(sent, cx);
                            }
                        })
                        .h(px(30.)),
                    ),
            );
        }
        col()
            .gap_3()
            .child(text(
                "Make roles for your room, like Artist or Night owl, with any color and icon. Give them out from the people list: right-click someone there and pick their roles.",
                13.5,
                GRAY,
            ))
            .child(list)
            .when(roles.len() < MOST, |d| {
                d.child(row().child(button("role-new", "plus", "New role", ACCENT, cx, |v, w, cx| {
                    v.edit_role(None, w, cx)
                })))
            })
    }
}
