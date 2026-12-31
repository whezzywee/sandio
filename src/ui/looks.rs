//! A room's own picture and banner. Admins choose them, everyone sees them.
use super::*;
use profiles::Artwork;

#[derive(Clone, Default)]
pub(super) struct RoomLook {
    pub icon: Option<Artwork>,
    pub banner: Option<Artwork>,
}
fn load(path: Option<PathBuf>) -> Option<Artwork> {
    let bytes = std::fs::read(path?).ok()?;
    let format = match bytes.first_chunk::<4>()? {
        b"GIF8" => ImageFormat::Gif,
        [0xff, 0xd8, ..] => ImageFormat::Jpeg,
        [0x89, b'P', b'N', b'G'] => ImageFormat::Png,
        b"RIFF" => ImageFormat::Webp,
        _ => return None,
    };
    Some(Artwork::new(Arc::new(Image::from_bytes(format, bytes))))
}
impl Room {
    pub(super) fn look_event(&mut self, tag: Tag, look: peer::Look, cx: &mut Cx) {
        cx.spawn(async move |this, cx| {
            let look = cx
                .background_executor()
                .spawn(async move {
                    RoomLook {
                        icon: load(look.icon),
                        banner: load(look.banner),
                    }
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                v.room_looks.insert(tag, look);
                cx.notify()
            });
        })
        .detach()
    }
    pub(super) fn room_look(&self) -> Option<&RoomLook> {
        self.room_looks.get(&self.tag()?)
    }
    /// The room's picture, or its letter on the room's own colour.
    pub(super) fn room_tile(&self, name: &str, tag: Tag, n: f32) -> AnyElement {
        match self.room_looks.get(&tag).and_then(|l| l.icon.as_ref()) {
            Some(art) => img(art.frame(false))
                .size(px(n))
                .flex_none()
                .rounded(px(n * 0.32))
                .object_fit(ObjectFit::Cover)
                .into_any_element(),
            None => tile(name, tag, n).into_any_element(),
        }
    }
    pub(super) fn set_look(&mut self, banner: bool, data: Option<&str>, cx: &mut Cx) {
        use base64::prelude::*;
        let Some(tag) = self.tag() else { return };
        let data = match data.map(|d| BASE64_STANDARD.decode(d)).transpose() {
            Ok(data) => data,
            Err(_) => return,
        };
        let kind = if banner { "banner" } else { "icon" };
        let sent = self.mesh.set_look(tag, kind, data.as_deref());
        self.command(sent, cx);
    }
    pub(super) fn look_panel(&self, cx: &mut Cx) -> Div {
        let Some(room) = self.config.room() else {
            return col();
        };
        let look = self.room_look().cloned().unwrap_or_default();
        let cover = div()
            .relative()
            .h(px(170.))
            .w_full()
            .rounded(px(18.))
            .overflow_hidden()
            .bg(rgb(BASE))
            .map(|d| match &look.banner {
                Some(art) => d.child(self.cover("look-banner", Some(art), 18.)),
                None => d.child(
                    col()
                        .size_full()
                        .items_center()
                        .justify_center()
                        .gap_2()
                        .child(icon("image", 28., GRAY))
                        .child(text("No banner yet", 13.5, GRAY)),
                ),
            });
        let line = |sym: AnyElement, name: &'static str, hint: &'static str| {
            row()
                .gap_3()
                .p_3()
                .rounded(px(16.))
                .bg(rgb(SIDE))
                .child(sym)
                .child(
                    col()
                        .flex_1()
                        .min_w_0()
                        .child(title(name, 14.5))
                        .child(text(hint, 12.5, GRAY)),
                )
        };
        let change =
            |id: &'static str, clear: &'static str, banner: bool, there: bool, cx: &mut Cx| {
                row()
                    .gap_2()
                    .when(there, |d| {
                        d.child(round(
                            clear,
                            "trash",
                            "Remove",
                            36.,
                            (RAISED, ROSE),
                            cx,
                            move |v, _, cx| v.set_look(banner, None, cx),
                        ))
                    })
                    .child(button(
                        id,
                        "image",
                        if there { "Change" } else { "Choose" },
                        ACCENT,
                        cx,
                        move |v, _, cx| {
                            v.choose(if banner { Picker::Banner } else { Picker::Icon }, cx)
                        },
                    ))
            };
        col()
            .gap_3()
            .child(cover)
            .child(
                line(
                    self.room_tile(&room.name, room.tag(), 46.),
                    "Room picture",
                    "Shown on the room’s tab",
                )
                .child(change(
                    "room-icon",
                    "clear-icon",
                    false,
                    look.icon.is_some(),
                    cx,
                )),
            )
            .child(
                line(
                    badge_icon("image", 46., SAND).into_any_element(),
                    "Banner",
                    "Shown above the channels",
                )
                .child(change(
                    "room-banner",
                    "clear-banner",
                    true,
                    look.banner.is_some(),
                    cx,
                )),
            )
            .child(if self.picking {
                row()
                    .gap_2()
                    .child(spinner("look-busy", 15., SAND))
                    .child(text("Preparing your picture…", 13., SAND))
            } else {
                text(
                    "Pictures, GIFs and short videos work. Everyone in the room sees the change.",
                    13.,
                    GRAY,
                )
            })
    }
}
