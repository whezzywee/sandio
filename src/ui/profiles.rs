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
    pub card: Option<super::markup::Card>,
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
            card: super::markup::parse(&p.html, &p.css).ok(),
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
    // Small illustrated portraits share the same curved silhouette and eye line.
    [
        ("9682fb","262547","f6c1df",r#"M24 56 20 15Q21 8 51 30Q64 27 77 30Q108 8 108 15L104 56"#,0),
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
            0=>r##"<path fill="#9892ef" d="M26 23 40 34 28 42M102 23 88 34 100 42"/><path fill="#fee19e" d="M64 29 67 36 74 39 67 42 64 49 61 42 54 39 61 36Z"/>"##,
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
    }).collect()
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
        let mut faces = row().gap_2();
        for (i, f) in self.faces.iter().enumerate() {
            faces = faces.child(
                div()
                    .id(("face", i))
                    .rounded_full()
                    .border_2()
                    .cursor_pointer()
                    .border_color(rgb(
                        if self.draft.avatar.is_empty() && self.draft.face as usize == i {
                            SAND
                        } else {
                            PANEL
                        },
                    ))
                    .hover(|s| s.border_color(rgb(INK)))
                    .child(Self::portrait(f.clone(), 41., false))
                    .on_click(cx.listener(move |v, _, _, cx| {
                        v.draft.face = i as u8;
                        v.draft.avatar.clear();
                        v.refresh_preview();
                        cx.notify()
                    })),
            );
        }
        let mut themes = row().gap_2();
        for (i, f) in self.themes.iter().enumerate() {
            themes = themes.child(
                div()
                    .id(("theme", i))
                    .w(px(75.))
                    .h(px(46.))
                    .rounded_lg()
                    .overflow_hidden()
                    .cursor_pointer()
                    .border_2()
                    .border_color(rgb(
                        if self.draft.banner.is_empty() && self.draft.theme as usize == i {
                            SAND
                        } else {
                            PANEL
                        },
                    ))
                    .hover(|s| s.border_color(rgb(INK)))
                    .child(img(f.clone()).size_full().object_fit(ObjectFit::Cover))
                    .on_click(cx.listener(move |v, _, _, cx| {
                        v.draft.theme = i as u8;
                        v.draft.banner.clear();
                        v.refresh_preview();
                        cx.notify()
                    })),
            );
        }
        col()
            .gap_3()
            .child(title("Display name", 14.))
            .child(if self.mesh.signed_in() {
                text(
                    format!("{}. Change it on your main device.", self.config.name),
                    14.,
                    GRAY,
                )
            } else {
                entry(&self.name, w, cx)
            })
            .child(title("Profile picture", 14.))
            .child(faces.child(div().flex_1()).child(button(
                "upload-face",
                "plus",
                "Media",
                RAISED,
                cx,
                |v, _, cx| v.choose(Picker::Face, cx),
            )))
            .child(title("Animated banner", 14.))
            .child(themes.child(div().flex_1()).child(button(
                "upload-banner",
                "plus",
                "Media",
                RAISED,
                cx,
                |v, _, cx| v.choose(Picker::Cover, cx),
            )))
            .child(
                text(
                    if self.picking{"Preparing media… Keep this window open."}else{"Banners loop continuously with a smooth transition. Avatars move when you speak. Up to 10 seconds, silent."},
                    13.,
                    GRAY,
                )
                .my_1(),
            )
    }
    pub(super) fn person_card(&self, cx: &mut Cx) -> Div {
        let Some(id) = self.selected else {
            return col();
        };
        let Some(look) = self.look(Some(id)) else {
            return col()
                .child(title(self.who(id), 20.))
                .child(self.voice_level(id, cx));
        };
        let page = self.profile_page(
            look,
            self.who(id),
            Some(id),
            look.card.as_ref().ok_or("Profile unavailable"),
        );
        col()
            .gap_2()
            .child(page)
            .child(self.voice_level(id, cx))
            .child(
                row()
                    .gap_3()
                    .justify_end()
                    .when(
                        !self.apart()
                            && self.members.get(&id).is_some_and(|m| self.callable(m))
                            && self.outgoing.is_empty(),
                        |r| {
                            r.child(button(
                                "ring-person",
                                "phone",
                                "Call in room",
                                ACCENT,
                                cx,
                                move |v, w, cx| {
                                    v.close(w, cx);
                                    v.call(Some(id), w, cx)
                                },
                            ))
                        },
                    )
                    .when(
                        !self.apart() && self.members.get(&id).is_some_and(|m| m.live.is_some()),
                        |r| {
                            r.child(button(
                                "person-watch",
                                "screen",
                                "Watch",
                                ACCENT,
                                cx,
                                move |v, w, cx| {
                                    v.close(w, cx);
                                    v.start_watch(id, w, cx)
                                },
                            ))
                        },
                    ),
            )
    }
    pub(super) fn voice_level(&self, id: PeerId, cx: &mut Cx) -> Div {
        let level = self.config.spatial.volume(id);
        let mut bar = row()
            .gap_1()
            .py_2()
            .child(icon(if level == 0 { "silent" } else { "voice" }, 18., SAND))
            .child(text(format!("Voice   {level}%"), 14., INK).flex_1());
        for (i, (label, value)) in [
            (
                if level == 0 { "Restore" } else { "Mute" },
                if level == 0 { 100 } else { 0 },
            ),
            ("−", level.saturating_sub(10)),
            ("+", (level + 10).min(200)),
            ("Reset", 100),
        ]
        .into_iter()
        .enumerate()
        {
            bar = bar.child(
                button(
                    ("volume", i),
                    "",
                    label,
                    if level == 0 && i == 0 { ACCENT } else { RAISED },
                    cx,
                    move |v, _, cx| {
                        if value == 100 {
                            v.config.spatial.volumes.remove(&id);
                        } else {
                            v.config.spatial.volumes.insert(id, value);
                        }
                        v.sync_positions();
                        v.save(cx)
                    },
                )
                .px_2()
                .min_w(px(32.)),
            );
        }
        bar
    }
    /// Everything larger or smaller, for screens where it comes out tiny.
    fn size_setting(&self, cx: &mut Cx) -> Div {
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
    pub(super) fn settings(&self, cx: &mut Cx) -> Div {
        let head = |s: &'static str| {
            text(s, 12.5, GRAY)
                .font_weight(FontWeight::SEMIBOLD)
                .px_3()
                .mt_3()
                .mb_1()
        };
        col()
            .child(choice(
                "edit",
                "pencil",
                "Your profile",
                "Name, picture and banner",
                cx,
                |v, w, cx| v.show(Panel::Preferences, w, cx),
            ))
            .child(choice(
                "phone",
                "mobile",
                "Your devices",
                "Be yourself on your phone and other PCs",
                cx,
                |v, w, cx| {
                    v.field = input::new(cx, "Code from the other PC", "");
                    v.show(Panel::Phone, w, cx)
                },
            ))
            .child(head("Voice"))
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
            .child(option(
                "spatial",
                "radar",
                "3D sound",
                "Adds a button to calls that places each voice around you",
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
            .child(head("Sharing your screen"))
            .child(option(
                "share-preview",
                "eye",
                "Show what I’m sharing",
                "A small live picture of your own screen in the call",
                self.config.share_preview,
                cx,
                |v, _, cx| {
                    v.config.share_preview = !v.config.share_preview;
                    v.save(cx)
                },
            ))
            .child(head("App"))
            .child(self.size_setting(cx))
            .child(option(
                "motion",
                "motion",
                "Animations",
                "Turn off for a calmer screen",
                !self.config.reduce_motion,
                cx,
                |v, _, cx| {
                    v.config.reduce_motion = !v.config.reduce_motion;
                    cx.set_reduce_motion(v.config.reduce_motion);
                    v.save(cx)
                },
            ))
            .child(option(
                "local-updates",
                "download",
                "Updates from friends",
                "Checks the signature before anything is installed",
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
            .child(head("Connection"))
            .child(choice(
                "network",
                "wifi",
                "Connection help",
                "When you and a friend can’t find each other",
                cx,
                |v, w, cx| v.show(Panel::Help, w, cx),
            ))
            .child(choice(
                "paired",
                "screen",
                "Saved devices",
                "PCs you have met, and blocked ones",
                cx,
                |v, w, cx| v.show(Panel::Devices, w, cx),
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
