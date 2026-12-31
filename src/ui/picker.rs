//! Choosing what to share: a live picture of every window and screen, side by side.
use super::*;
use crate::{
    rubylight::{self, Duplication},
    sources::{self, Runtime, Target},
};
use std::sync::{Mutex, atomic::AtomicBool};

pub(super) struct Picker {
    screens: bool,
    sources: Option<Vec<Source>>,
    thumbs: Vec<(Target, Arc<RenderImage>)>,
    stop: Arc<AtomicBool>,
    /// Held during a capture. Two captures of one screen can't run together.
    capture: Arc<Mutex<()>>,
}
impl Drop for Picker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release)
    }
}
enum Found {
    List(Vec<Source>),
    Picture(Target, Arc<RenderImage>),
}

fn look(stop: &AtomicBool, capture: &Mutex<()>, displays: bool, tx: &async_channel::Sender<Found>) {
    let _runtime = Runtime::start();
    // Older Windows always outlines what is captured. Take one picture there, not a live one.
    let mut once: Vec<Target> = vec![];
    while !stop.load(Ordering::Acquire) {
        let list = sources::list();
        let targets: Vec<_> = list.iter().map(|s| s.target).collect();
        if tx.send_blocking(Found::List(list)).is_err() {
            return;
        }
        for target in targets {
            if !rubylight::desktop_active()
                || target.minimized()
                || (!displays && target.process().is_none())
                || once.contains(&target)
            {
                continue;
            }
            let guard = capture.lock().unwrap();
            if stop.load(Ordering::Acquire) {
                return;
            }
            let mut picture = None;
            if let Ok(mut source) = Duplication::peek(target) {
                if source.outlined() {
                    once.push(target)
                }
                // The first surface can take a moment to arrive.
                for _ in 0..4 {
                    match source.preview() {
                        Ok(Some(frame)) => {
                            picture = Some(frame);
                            break;
                        }
                        Ok(None) if !stop.load(Ordering::Acquire) => {}
                        _ => break,
                    }
                }
            }
            drop(guard);
            if let Some(frame) = picture {
                let image = Arc::new(RenderImage::new([image::Frame::new(frame)]));
                if tx.send_blocking(Found::Picture(target, image)).is_err() {
                    return;
                }
            }
        }
        let next = Instant::now() + Duration::from_millis(1500);
        while Instant::now() < next && !stop.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_millis(40));
        }
    }
}

impl Room {
    pub(super) fn open_picker(&mut self, cx: &mut Cx) {
        self.close_picker(cx);
        let (tx, rx) = async_channel::bounded(2);
        let picker = Picker {
            screens: self.source.target.process().is_none(),
            sources: None,
            thumbs: vec![],
            stop: Default::default(),
            capture: Default::default(),
        };
        let (stop, capture) = (picker.stop.clone(), picker.capture.clone());
        let mine = picker.stop.clone();
        self.picker = Some(picker);
        // A screen that is already shared would show this picker inside itself.
        let displays = self.live.is_none() || self.live_source.target.process().is_some();
        let started = std::thread::Builder::new()
            .name("Source pictures".into())
            .spawn(move || look(&stop, &capture, displays, &tx));
        if started.is_err() {
            self.notify("Couldn’t look for windows to share.", cx);
            return;
        }
        cx.spawn(async move |this, cx| {
            while let Ok(found) = rx.recv().await {
                let keep = this.update(cx, |v, cx| {
                    let Some(p) = v.picker.as_mut().filter(|p| Arc::ptr_eq(&p.stop, &mine)) else {
                        return false;
                    };
                    match found {
                        Found::List(list) => {
                            let mut old = vec![];
                            p.thumbs.retain(|(t, image)| {
                                let stay = list.iter().any(|s| s.target == *t);
                                if !stay {
                                    old.push(image.clone())
                                }
                                stay
                            });
                            p.sources = Some(list);
                            for image in old {
                                cx.drop_image(image, None)
                            }
                        }
                        Found::Picture(target, image) => {
                            if let Some(slot) = p.thumbs.iter_mut().find(|(t, _)| *t == target) {
                                cx.drop_image(std::mem::replace(&mut slot.1, image), None)
                            } else {
                                p.thumbs.push((target, image))
                            }
                        }
                    }
                    cx.notify();
                    true
                });
                if !keep.unwrap_or(false) {
                    return;
                }
            }
        })
        .detach();
    }
    /// Ends the previews. Returns once no screen is being captured for them.
    pub(super) fn close_picker(&mut self, cx: &mut Cx) {
        if let Some(mut p) = self.picker.take() {
            p.stop.store(true, Ordering::Release);
            drop(p.capture.lock());
            for (_, image) in p.thumbs.drain(..) {
                cx.drop_image(image, None)
            }
        }
    }
    fn source_card(
        &self,
        i: usize,
        s: &Source,
        picture: Option<&Arc<RenderImage>>,
        cx: &mut Cx,
    ) -> AnyElement {
        let on = s.target == self.source.target;
        let source = s.clone();
        let minimized = s.target.minimized();
        let art = row()
            .relative()
            .w_full()
            .h(px(132.))
            .justify_center()
            .rounded(px(13.))
            .bg(rgb(BASE))
            .map(|d| match picture {
                Some(image) => d.child(
                    img(image.clone())
                        .size_full()
                        .rounded(px(13.))
                        .object_fit(ObjectFit::Contain),
                ),
                None if minimized => d.child(text("Minimized", 12.5, GRAY)),
                None => d.child(spinner(("source-busy", i), 20., GRAY)),
            })
            .when(on, |d| {
                d.child(
                    row()
                        .absolute()
                        .top_2()
                        .right_2()
                        .size(px(24.))
                        .justify_center()
                        .rounded_full()
                        .bg(rgb(ACCENT))
                        .child(icon("check", 15., DARK)),
                )
            });
        col()
            .id(("source", i))
            .w(relative(0.333))
            .p(px(5.))
            .cursor_pointer()
            .child(
                col()
                    .gap_2()
                    .p(px(6.))
                    .rounded(px(18.))
                    .border_2()
                    .border_color(rgb(if on { ACCENT } else { PANEL }))
                    .bg(rgb(if on { RAISED } else { PANEL }))
                    .hover(|d| d.bg(rgb(RAISED)))
                    .child(art)
                    .child(
                        col()
                            .px(px(4.))
                            .pb(px(3.))
                            .child(title(s.title.clone(), 13.).truncate())
                            .when(s.target.process().is_none(), |d| {
                                d.child(text(format!("{} × {}", s.size.0, s.size.1), 12., GRAY))
                            }),
                    ),
            )
            .on_click(cx.listener(move |v, _, _, cx| {
                if source.target.available() {
                    v.source = source.clone()
                } else {
                    v.notify("That window was closed. Choose another.", cx)
                }
                cx.notify()
            }))
            .into_any_element()
    }
    pub(super) fn share_options(&self, cx: &mut Cx) -> Div {
        let Some(picker) = &self.picker else {
            return col();
        };
        let app = !picker.screens;
        // What was chosen on the other tab isn’t what this page shows.
        let ready = self.source.target.process().is_some() == app;
        let count = |screens: bool| {
            let list = picker.sources.iter().flatten();
            match list
                .filter(|s| s.target.process().is_none() == screens)
                .count()
            {
                0 => String::new(),
                n => format!(" · {n}"),
            }
        };
        let (windows, screens) = (
            format!("Windows{}", count(false)),
            format!("Screens{}", count(true)),
        );
        let tabs = segments(
            "source-kind",
            &[("pop", &windows), ("screen", &screens)],
            usize::from(picker.screens),
            cx,
            |v, i, _, _| {
                if let Some(p) = &mut v.picker {
                    p.screens = i == 1
                }
            },
        );
        let mut grid = div()
            .id(if picker.screens { "screens" } else { "windows" })
            .h(px(326.))
            .overflow_y_scroll()
            .flex()
            .flex_wrap()
            .content_start();
        let mut empty = true;
        for (i, s) in picker.sources.iter().flatten().enumerate() {
            if s.target.process().is_none() != picker.screens {
                continue;
            }
            empty = false;
            let picture = picker.thumbs.iter().find(|(t, _)| *t == s.target);
            grid = grid.child(self.source_card(i, s, picture.map(|(_, p)| p), cx));
        }
        if empty {
            grid = grid.child(
                row()
                    .size_full()
                    .justify_center()
                    .gap_2()
                    .when(picker.sources.is_none(), |d| {
                        d.child(spinner("sources-busy", 18., SAND))
                    })
                    .child(text(
                        if picker.sources.is_none() {
                            "Looking for windows…"
                        } else {
                            "Open the app you want to share. It shows up here."
                        },
                        14.,
                        GRAY,
                    )),
            );
        }
        let (w, h) = self.source.size;
        let size = crate::screen::fit(w.max(1) as usize, h.max(1) as usize, self.pick);
        let chosen = Preset::ALL
            .iter()
            .position(|p| *p == self.pick)
            .unwrap_or(1);
        let speed = match &self.probe {
            Some(t) if t.at.elapsed().as_secs() < 300 => {
                if t.values.len() >= t.count {
                    let speed = t.values.values().copied().fold(f64::INFINITY, f64::min);
                    let rec = if speed * 0.75 >= 32. { "1080p" } else { "720p" };
                    Some((
                        format!("Slowest connection ≈ {speed:.0} Mbps. {rec} suits it."),
                        false,
                    ))
                } else if t.at.elapsed().as_secs() < 5 {
                    Some(("Testing your connections…".into(), true))
                } else {
                    Some(("The test took too long. Try again.".into(), false))
                }
            }
            _ => None,
        };
        let quality = col()
            .gap_2()
            .child(segments(
                "quality",
                &[
                    ("wifi", "Low data"),
                    ("motion", "Gaming"),
                    ("detail", "Fine detail"),
                ],
                chosen,
                cx,
                |v, i, _, _| v.pick = Preset::ALL[i],
            ))
            .child(
                row()
                    .px_2()
                    .gap_2()
                    .child(
                        text(
                            format!(
                                "{} × {} at {} FPS, up to {} Mbps for each viewer",
                                size.0,
                                size.1,
                                self.pick.fps(),
                                self.pick.gpu_mbps()
                            ),
                            13.,
                            GRAY,
                        )
                        .flex_1(),
                    )
                    .map(|d| match &speed {
                        Some((s, busy)) => d
                            .when(*busy, |d| d.child(spinner("probe-busy", 14., SAND)))
                            .child(text(s.clone(), 13., SAND)),
                        None => d.child(
                            text("Test my connection", 13., SAND)
                                .id("probe")
                                .cursor_pointer()
                                .hover(|s| s.text_color(rgb(INK)))
                                .on_click(cx.listener(|v, _, w, cx| {
                                    v.test_lan(w, cx);
                                    cx.notify()
                                })),
                        ),
                    }),
            );
        let live = self.live.is_some();
        col()
            .gap_3()
            .child(tabs)
            .child(grid)
            .when(!live, |d| d.child(quality))
            .child(
                row()
                    .gap_3()
                    .child(div().flex_1().min_w_0().child(option(
                        "audio-choice",
                        "voice",
                        if app {
                            "Share its sound"
                        } else {
                            "Share this PC’s sound"
                        },
                        if app {
                            "Also plays other windows of the same app."
                        } else {
                            "Your voice chat is left out."
                        },
                        self.share_audio,
                        cx,
                        |v, _, _| v.share_audio = !v.share_audio,
                    )))
                    .child(
                        button(
                            "go-live",
                            "screen",
                            if !ready {
                                if app {
                                    "Choose a window"
                                } else {
                                    "Choose a screen"
                                }
                            } else if live {
                                "Switch to this"
                            } else {
                                "Start sharing"
                            },
                            if ready { ACCENT } else { RAISED },
                            cx,
                            move |v, w, cx| {
                                if ready {
                                    v.start_share(w, cx)
                                }
                            },
                        )
                        .h(px(46.))
                        .px_5(),
                    ),
            )
    }
}
