use super::*;
use crate::profile;

#[derive(Copy, Clone, PartialEq)]
pub(super) enum Picker {
    File,
    Face,
    Cover,
    Page,
    /// A room's picture and banner.
    Icon,
    Banner,
    Emoji,
    /// The icon of a role.
    Role,
}
#[derive(Clone)]
pub(super) struct Artwork {
    still: Arc<Image>,
    motion: Option<Arc<Image>>,
}
impl Artwork {
    pub(super) fn new(image: Arc<Image>) -> Self {
        if image.format == ImageFormat::Gif
            && let Ok(frame) =
                image::load_from_memory_with_format(&image.bytes, image::ImageFormat::Gif)
        {
            let mut png = std::io::Cursor::new(Vec::new());
            if frame.write_to(&mut png, image::ImageFormat::Png).is_ok() {
                return Self {
                    still: Arc::new(Image::from_bytes(ImageFormat::Png, png.into_inner())),
                    motion: Some(image),
                };
            }
        }
        Self {
            still: image,
            motion: None,
        }
    }
    pub(super) fn frame(&self, playing: bool) -> Arc<Image> {
        if playing && let Some(m) = &self.motion {
            return m.clone();
        }
        self.still.clone()
    }
}
#[derive(Clone)]
pub(super) struct Look {
    pub face: Artwork,
    pub cover: Artwork,
    pub page: Arc<crate::markup::Page>,
}

impl Look {
    pub fn load(p: &Profile, faces: &[Arc<Image>], themes: &[Arc<Image>]) -> Self {
        let get = |s: &str, b: bool, fallback: &Arc<Image>| {
            Artwork::new(
                profile::bytes(s, b)
                    .map(|data| {
                        Arc::new(Image::from_bytes(
                            if data.starts_with(b"GIF") {
                                ImageFormat::Gif
                            } else {
                                ImageFormat::Jpeg
                            },
                            data,
                        ))
                    })
                    .unwrap_or_else(|| fallback.clone()),
            )
        };
        Self {
            page: Arc::new(crate::markup::parse(&p.html, &p.css)),
            face: get(&p.avatar, false, &faces[p.face as usize % faces.len()]),
            cover: get(&p.banner, true, &themes[p.theme as usize % themes.len()]),
        }
    }
}
/// A ring with a soft light around whoever is speaking.
fn glow() -> Vec<BoxShadow> {
    let ring = |spread: f32, blur: f32, alpha: f32| BoxShadow {
        color: rgb(GREEN).opacity(alpha).into(),
        offset: point(px(0.), px(0.)),
        blur_radius: px(blur),
        spread_radius: px(spread),
        inset: false,
    };
    vec![ring(2., 0., 1.), ring(4., 10., 0.45)]
}
fn vector(svg: String) -> Arc<Image> {
    Arc::new(Image::from_bytes(ImageFormat::Svg, svg.into_bytes()))
}
pub(super) fn faces() -> Vec<Arc<Image>> {
    // Everyone starts with the first one. The others were there to choose from before 0.16,
    // and stay with the people who chose them.
    let first = vector(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="192" height="192" viewBox="0 0 128 128">
        <defs><linearGradient id="g" x1="0" y1="0" x2=".35" y2="1"><stop stop-color="#4b3b7a"/><stop offset=".62" stop-color="#b0668f"/><stop offset="1" stop-color="#ffab6e"/></linearGradient>
        <linearGradient id="p" x1="0" y1="0" x2="0" y2="1"><stop stop-color="#fff1e2"/><stop offset="1" stop-color="#ffd3ae"/></linearGradient></defs>
        <rect width="128" height="128" fill="url(#g)"/><circle cx="98" cy="26" r="46" fill="white" opacity=".08"/>
        <circle cx="64" cy="51" r="23" fill="url(#p)"/><path d="M20 128Q22 84 64 84T108 128Z" fill="url(#p)"/></svg>"##
            .into(),
    );
    let chosen = [
        ("ffc971","e76038","fff0ce","M21 59 23 12 56 33H72L105 12 107 59",1),
        ("81deca","c3f080","24374d","M22 58C-3 14 54 8 54 40H74C74 8 131 14 106 58",2),
        ("f2a8ce","fff3e9","2e244b","M26 53C6 0 55 -10 54 39H74C73 -10 122 0 102 53",3),
        ("80b8fd","253450","aafff6","M14 64V48Q14 39 26 41H102Q114 39 114 48V64M60 40V13H68V40",4),
        ("f48e78","fff7ea","272443","M26 56C-14 35 26 -1 47 33L81 33C102 -1 142 35 102 56",5)
    ].into_iter().map(|(bg,fur,eye,ears,kind)|{
        let accent=match kind{
            1=>r##"<path fill="#fff0ce" d="M19 66Q52 60 64 95Q76 60 109 66Q98 109 64 108Q30 109 19 66"/>"##,
            4=>r##"<rect x="23" y="48" width="82" height="42" rx="16" fill="#111633"/><circle cx="64" cy="14" r="8" fill="#aefffb"/>"##,
            5=>r##"<g fill="#292744"><circle cx="43" cy="65" r="15"/><circle cx="85" cy="65" r="15"/></g>"##,
            _=>""
        };
        let eyes=match kind{1=>"31283e",5=>"ffffff",_=>eye};
        let ear=if kind==5{"292744"}else{fur};
        vector(format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="192" height="192" viewBox="0 0 128 128">
        <rect width="128" height="128" fill="#{bg}"/><circle cx="90" cy="20" r="60" fill="white" opacity=".11"/>
        <path d="M15 132Q26 78 64 82Q102 78 113 132" fill="#{fur}"/>
        <path d="{ears}" fill="#{ear}" stroke="#{ear}" stroke-linejoin="round" stroke-width="5"/>
        <rect x="16" y="29" width="96" height="76" rx="36" fill="#{fur}"/>{accent}
        <g fill="#{eyes}"><ellipse cx="43" cy="64" rx="6" ry="8"/><ellipse cx="85" cy="64" rx="6" ry="8"/></g>
        <path d="M56 78Q64 87 72 78" stroke="#{eye}" stroke-width="4" fill="none" stroke-linecap="round"/>
        <g fill="#ff99ad" opacity=".7"><ellipse cx="32" cy="78" rx="7" ry="4"/><ellipse cx="96" cy="78" rx="7" ry="4"/></g>
        </svg>"##))
    });
    std::iter::once(first).chain(chosen).collect()
}
pub(super) fn themes() -> Vec<Arc<Image>> {
    [("242046","7165dc","faa0c5","ffddc0","27254d"),("042d50","168eaa","80fddc","d6ffdb","11274e"),
    ("672654","dd5c70","ffbe71","fff3be","41224c"),("101c43","395eae","b8c4fe","e6fbff","121b39")]
    .into_iter().enumerate().map(|(i,(a,b,c,d,e))|{
        let mut stars=String::new();
        for j in 0..74{stars+=&format!(r#"<circle cx="{}" cy="{}" r="{}" fill="white" opacity=".58"/>"#,(j*197+41)%720,(j*j*13+17)%150,if j%8==0{1.7}else{0.85});}
        let x=[528,246,456,365][i];
        vector(format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="960" height="320" viewBox="0 0 720 240">
        <defs><linearGradient id="g" x1="0" y1="0" x2=".18" y2="1"><stop stop-color="#{a}"/><stop offset=".55" stop-color="#{b}"/><stop offset="1" stop-color="#{c}"/></linearGradient>
        <radialGradient id="halo"><stop stop-color="#{d}" stop-opacity=".7"/><stop offset="1" stop-color="#{d}" stop-opacity="0"/></radialGradient></defs>
        <rect width="720" height="240" fill="url(#g)"/>{stars}
        <circle cx="{x}" cy="114" r="122" fill="url(#halo)"/><circle cx="{x}" cy="114" r="51" fill="#{d}"/>
        <ellipse cx="{x}" cy="114" rx="97" ry="14" stroke="#{d}" fill="none" stroke-width="3" opacity=".8" transform="rotate(-17 {x} 114)"/>
        <path fill="#{e}" opacity=".37" d="M0 110 112 169 180 146 280 195 440 148 484 166 574 125 603 137 720 90V240H0Z"/>
        <path fill="#{e}" opacity=".66" d="M0 83 119 129 216 190 285 185 355 206 521 176 620 115 720 170V240H0Z"/>
        <path fill="#{e}" d="M0 154Q88 159 152 190T376 217L499 207 586 173 676 152 720 129V240H0Z"/>
        </svg>"##))
    }).collect()
}
impl Room {
    pub(super) fn import_page(&mut self, path: PathBuf, cx: &mut Cx) {
        if self.picking {
            return;
        }
        self.picking = true;
        let generation = self.mesh.generation();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { profile::read_page(&path) })
                .await;
            let _ = this.update(cx, |v, cx| {
                v.picking = false;
                if v.modal == Some(Panel::Preferences) && generation == v.mesh.generation() {
                    match result {
                        Ok((h, s)) => v.set_code(&h, &s, cx),
                        Err(_) => v.notify("Choose a UTF-8 HTML profile under 8 KB.", cx),
                    }
                }
                cx.notify()
            });
        })
        .detach()
    }
    pub(super) fn choose(&mut self, kind: Picker, cx: &mut Cx) {
        if self.picking {
            return;
        }
        self.picking = true;
        let generation = self.mesh.generation();
        // Another room may be on screen by the time the picture is ready.
        let room = self.tag();
        // GPUI owns the dialog and dispatches it on Windows' dialog thread.
        // Never run a nested native message loop in a GPUI listener.
        let request = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(
                if kind == Picker::File {
                    "Attach"
                } else if kind == Picker::Page {
                    "Load profile"
                } else {
                    "Choose photo, GIF or video"
                }
                .into(),
            ),
        });
        cx.spawn(async move |this, cx| {
            let picked = match request.await {
                Ok(Ok(paths)) => Ok(paths.and_then(|mut paths| paths.pop())),
                _ => Err("Couldn’t open the file picker. Try dropping the file into chat."),
            };
            if kind == Picker::Page
                && let Ok(Some(path)) = &picked
            {
                let path = path.clone();
                let _ = this.update(cx, |v, cx| {
                    v.picking = false;
                    if v.modal == Some(Panel::Preferences) && generation == v.mesh.generation() {
                        v.import_page(path, cx);
                    }
                });
                return;
            }
            if matches!(kind, Picker::Emoji | Picker::Role) {
                let path = picked.ok().flatten();
                let made = match path.clone() {
                    Some(p) => Some(
                        cx.background_executor()
                            .spawn(async move {
                                if kind == Picker::Role {
                                    profile::role_icon(&p)
                                } else {
                                    profile::emoji(&p)
                                }
                            })
                            .await,
                    ),
                    None => None,
                };
                let _ = this.update(cx, |v, cx| {
                    v.picking = false;
                    cx.notify();
                    match made {
                        Some(Ok(data)) if kind == Picker::Role => v.role_icon(&data, cx),
                        Some(Ok(data)) if room == v.tag() => {
                            v.draft_emoji(&path.unwrap(), data, cx)
                        }
                        Some(Err(_)) => v.notify("Try a PNG, JPG, WebP or GIF.", cx),
                        _ => {}
                    }
                });
                return;
            }
            let mut thumbnail = None;
            if kind != Picker::File
                && let Ok(Some(path)) = &picked
            {
                let p = path.clone();
                thumbnail = Some(
                    cx.background_executor()
                        .spawn(async move {
                            if matches!(kind, Picker::Icon | Picker::Banner) {
                                profile::room_picture(&p, kind == Picker::Banner)
                            } else {
                                profile::thumbnail(&p, kind == Picker::Cover)
                            }
                        })
                        .await,
                );
            }
            let _ = this.update(cx, |v, cx| {
                v.picking = false;
                cx.notify();
                match picked {
                    Ok(None) => {}
                    Err(error) => v.notify(error, cx),
                    Ok(Some(path)) if kind == Picker::File => {
                        if room == v.tag() {
                            v.stage_file(path, cx)
                        }
                    }
                    Ok(Some(_)) if matches!(kind, Picker::Icon | Picker::Banner) => match thumbnail
                    {
                        Some(Ok(data)) => {
                            if let Some(tag) = room {
                                v.set_look(tag, kind == Picker::Banner, Some(&data), cx)
                            }
                        }
                        _ => v.notify("Try a GIF, H.264 MP4, JPG, PNG or WebP under 150 MB.", cx),
                    },
                    _ if v.modal != Some(Panel::Preferences) => {}
                    _ => match thumbnail {
                        Some(Ok(data)) => {
                            if kind == Picker::Cover {
                                v.draft.banner = data
                            } else {
                                v.draft.avatar = data
                            }
                            v.refresh_preview()
                        }
                        _ => v.notify("Try a GIF, H.264 MP4, JPG, PNG or WebP under 150 MB.", cx),
                    },
                }
            });
        })
        .detach()
    }
    fn refresh_preview(&mut self) {
        self.preview = Look::load(&self.draft, &self.faces, &self.themes)
    }
    pub(super) fn portrait(image: Arc<Image>, n: f32, speaking: bool) -> Div {
        row()
            .size(px(n))
            .flex_none()
            .rounded_full()
            .when(speaking, |d| d.shadow(glow()))
            .child(
                img(image.clone())
                    .id(if image.format == ImageFormat::Gif {
                        "face-animated"
                    } else {
                        "face-still"
                    })
                    .size_full()
                    .rounded_full()
                    .object_fit(ObjectFit::Cover),
            )
    }
    pub(super) fn look(&self, id: Option<PeerId>) -> Option<&Look> {
        match id {
            None => Some(&self.mine),
            Some(p) => self.looks.get(&p),
        }
    }
    pub(super) fn avatar(&self, id: Option<PeerId>, name: &str, n: f32, speaking: bool) -> Div {
        if let Some(look) = self.look(id) {
            return Self::portrait(
                look.face.frame(speaking && !self.config.reduce_motion),
                n,
                speaking,
            );
        }
        row()
            .size(px(n))
            .flex_none()
            .rounded_full()
            .justify_center()
            .when(speaking, |d| d.shadow(glow()))
            .bg(rgb(0x8a5a78))
            .child(title(
                name.chars().take(1).collect::<String>().to_uppercase(),
                n * 0.42,
            ))
    }
    pub(super) fn cover(&self, id: impl Into<ElementId>, art: Option<&Artwork>, r: f32) -> Div {
        let poster = art
            .map(|a| a.still.clone())
            .unwrap_or_else(|| self.themes[0].clone());
        let layer = if !self.config.reduce_motion
            && let Some(source) = art.and_then(|a| a.motion.clone())
        {
            super::banner::Animated {
                source,
                poster,
                radius: px(r),
            }
            .into_any_element()
        } else {
            img(poster)
                .size_full()
                .rounded(px(r))
                .object_fit(ObjectFit::Cover)
                .into_any_element()
        };
        div()
            .absolute()
            .inset_0()
            .overflow_hidden()
            .child(div().id(id).size_full().child(layer))
    }
    pub(super) fn appearance(&self, w: &Window, cx: &mut Cx) -> Div {
        let art = |own: bool, small: AnyElement, name: &'static str, pick: Picker, cx: &mut Cx| {
            let id = if pick == Picker::Cover { "banner" } else { "face" };
            row()
                .gap_3()
                .p_2()
                .rounded(px(14.))
                .bg(rgb(SIDE))
                .child(small)
                .child(title(name, 14.).flex_1().min_w_0().truncate())
                .when(own, |d| {
                    d.child(
                        round(
                            SharedString::from(format!("remove-{id}")),
                            "trash",
                            "Back to the default",
                            32.,
                            (SIDE, GRAY),
                            cx,
                            move |v, _, _| {
                                if pick == Picker::Cover {
                                    v.draft.banner.clear();
                                    v.draft.theme = 0
                                } else {
                                    v.draft.avatar.clear();
                                    v.draft.face = 0
                                }
                                v.refresh_preview()
                            },
                        ),
                    )
                })
                .child(
                    button(
                        SharedString::from(format!("upload-{id}")),
                        "image",
                        "Choose",
                        RAISED,
                        cx,
                        move |v, _, cx| v.choose(pick, cx),
                    )
                    .h(px(32.)),
                )
        };
        let face = Self::portrait(self.preview.face.frame(false), 44., false).into_any_element();
        let cover = div()
            .relative()
            .w(px(104.))
            .h(px(44.))
            .flex_none()
            .child(self.cover("small-cover", Some(&self.preview.cover), 10.))
            .into_any_element();
        let own_face = !self.draft.avatar.is_empty() || self.draft.face > 0;
        let own_cover = !self.draft.banner.is_empty() || self.draft.theme > 0;
        col()
            .gap_3()
            .child(title("Name", 14.))
            .child(if self.mesh.signed_in() {
                text(
                    format!("{}. Change it on your main device.", self.config.name),
                    14.,
                    GRAY,
                )
            } else {
                entry(&self.name, w, cx)
            })
            .when(self.config.room().is_some(), |d| {
                d.child(title("Status", 14.)).child(entry(&self.status, w, cx))
            })
            .child(title("Picture and banner", 14.))
            .child(art(own_face, face, "Picture", Picker::Face, cx))
            .child(art(own_cover, cover, "Banner", Picker::Cover, cx))
            .child(if self.picking {
                row()
                    .gap_2()
                    .child(spinner("media-busy", 15., SAND))
                    .child(text("Preparing it…", 13., SAND))
            } else {
                text(
                    "Photos, GIFs and short videos work. A moving picture plays while you talk.",
                    13.,
                    GRAY,
                )
            })
    }
    /// Everything larger or smaller, for screens where it comes out tiny.
    pub(super) fn size_setting(&self, cx: &mut Cx) -> Div {
        let screen = self.window.map(crate::scale::screen);
        let mut all = vec![0];
        all.extend(
            crate::scale::CHOICES
                .into_iter()
                .filter(|n| screen.is_none_or(|s| s.fits(*n))),
        );
        let names: Vec<_> = all
            .iter()
            .map(|n| match n {
                0 => "Auto".to_owned(),
                n => format!("{n}%"),
            })
            .collect();
        let labels: Vec<_> = names.iter().map(|n| ("", n.as_str())).collect();
        let chosen = all
            .iter()
            .position(|n| *n == self.config.scale)
            .unwrap_or(0);
        col()
            .px_3()
            .py(px(10.))
            .gap_2()
            .child(
                row().gap_3().child(badge_icon("size", 34., SAND)).child(
                    col()
                        .flex_1()
                        .child(title("Interface size", 14.5))
                        .child(text(
                            screen.map_or(String::new(), |s| {
                                format!("Auto is {}% on this screen", s.automatic())
                            }),
                            12.5,
                            GRAY,
                        )),
                ),
            )
            .child(segments(
                "ui-size",
                &labels,
                chosen,
                cx,
                move |v, i, _, cx| {
                    v.config.scale = all[i];
                    v.save(cx)
                },
            ))
    }
}

#[cfg(test)]
#[core::prelude::v1::test]
fn artwork_has_idle_still_and_original_motion() {
    for banner in [false, true] {
        let data = profile::bytes(&profile::sample_animation(banner), banner).unwrap();
        let art = Artwork::new(Arc::new(Image::from_bytes(ImageFormat::Gif, data.clone())));
        assert_eq!(art.frame(true).bytes, data);
        assert_eq!(art.frame(false).format, ImageFormat::Png);
        assert_eq!(
            image::load_from_memory(&art.frame(false).bytes)
                .unwrap()
                .to_rgba8(),
            image::load_from_memory(&data).unwrap().to_rgba8()
        );
    }
}
