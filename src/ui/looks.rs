//! A room's own picture and banner. Admins choose them, everyone sees them.
use super::*;
use profiles::Artwork;

#[derive(Clone, Default)]
pub(super) struct RoomLook {
    pub icon: Option<Artwork>,
    pub banner: Option<Artwork>,
}
/// Other people chose these pictures: nothing that grows huge once it is unpacked.
fn check(bytes: &[u8]) -> Option<ImageFormat> {
    let (format, kind) = match bytes.first_chunk::<4>()? {
        b"GIF8" => (ImageFormat::Gif, image::ImageFormat::Gif),
        [0xff, 0xd8, ..] => (ImageFormat::Jpeg, image::ImageFormat::Jpeg),
        [0x89, b'P', b'N', b'G'] => (ImageFormat::Png, image::ImageFormat::Png),
        _ => return None,
    };
    let reader = image::ImageReader::with_format(std::io::Cursor::new(bytes), kind);
    let (w, h) = reader.into_dimensions().ok()?;
    if w == 0 || h == 0 || w > 2048 || h > 2048 {
        return None;
    }
    if format == ImageFormat::Gif {
        let mut opts = gif::DecodeOptions::new();
        opts.skip_frame_decoding(true);
        let mut info = opts.read_info(bytes).ok()?;
        let mut pixels = 0u64;
        while info.read_next_frame().ok()?.is_some() {
            pixels += u64::from(w) * u64::from(h);
            if pixels > 12_000_000 {
                return None;
            }
        }
    }
    Some(format)
}
pub(super) fn load(path: Option<PathBuf>) -> Option<Artwork> {
    art(std::fs::read(path?).ok()?)
}
pub(super) fn art(bytes: Vec<u8>) -> Option<Artwork> {
    let format = check(&bytes)?;
    Some(Artwork::new(Arc::new(Image::from_bytes(format, bytes))))
}
impl Room {
    pub(super) fn look_event(&mut self, tag: Tag, look: peer::Look, cx: &mut Cx) {
        // A big picture that was replaced in the meantime can finish loading last.
        let turn = Arc::new(());
        let mine = Arc::downgrade(&turn);
        self.look_turns.insert(tag, turn);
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
                if mine.strong_count() > 0 {
                    v.room_looks.insert(tag, look);
                    cx.notify()
                }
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
            Some(art) => div()
                .relative()
                .size(px(n))
                .flex_none()
                .rounded(px(n * 0.32))
                .overflow_hidden()
                .child(self.cover(("tile", u64::from_le_bytes(tag)), Some(art), n * 0.32))
                .into_any_element(),
            None => tile(name, tag, n).into_any_element(),
        }
    }
    pub(super) fn set_look(&mut self, tag: Tag, banner: bool, data: Option<&str>, cx: &mut Cx) {
        use base64::prelude::*;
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
                            move |v, _, cx| {
                                if let Some(tag) = v.tag() {
                                    v.set_look(tag, banner, None, cx)
                                }
                            },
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

#[cfg(test)]
#[core::prelude::v1::test]
fn pictures_from_others_stay_small() {
    let png = |w, h| {
        let mut out = std::io::Cursor::new(vec![]);
        image::GrayImage::new(w, h)
            .write_to(&mut out, image::ImageFormat::Png)
            .unwrap();
        out.into_inner()
    };
    assert_eq!(check(&png(256, 256)), Some(ImageFormat::Png));
    assert_eq!(check(&png(3000, 20)), None);
    assert_eq!(check(b"RIFFxxxxWEBP"), None);
    let film = |frames| {
        let mut out = vec![];
        {
            let mut gif = gif::Encoder::new(&mut out, 1000, 1000, &[0, 0, 0]).unwrap();
            for _ in 0..frames {
                let frame = gif::Frame::from_indexed_pixels(1000, 1000, vec![0; 1_000_000], None);
                gif.write_frame(&frame).unwrap();
            }
        }
        out
    };
    assert_eq!(check(&film(3)), Some(ImageFormat::Gif));
    assert_eq!(check(&film(13)), None);
}
