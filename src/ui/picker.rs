//! Choosing what to share: a live picture of every window and screen, side by side.
use super::*;
use crate::sources::{self, Runtime, Target};
use std::sync::atomic::AtomicBool;

const FRESH: Duration = Duration::from_secs(8);
const LIMIT: Duration = Duration::from_millis(250);
const REFRESH: Duration = Duration::from_millis(1500);

pub(super) struct Thumbnail {
    target: Target,
    at: Instant,
    image: Arc<RenderImage>,
}

pub(super) struct Picker {
    screens: Arc<AtomicBool>,
    sources: Option<Vec<Source>>,
    failed: Vec<Target>,
    stop: Arc<AtomicBool>,
}
impl Drop for Picker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release)
    }
}
enum Found {
    List(Vec<Source>),
    Picture(Target, Option<Arc<RenderImage>>),
}

struct Job {
    target: Target,
    started: Option<Instant>,
    last: Option<Instant>,
    outlined: bool,
}

fn next_job(jobs: &mut [Job], screens: bool) -> Option<Target> {
    let job = jobs
        .iter_mut()
        .filter(|j| {
            j.started.is_none() && !j.outlined && (!screens || j.target.process().is_none())
        })
        .filter(|j| j.last.is_none_or(|at| at.elapsed() >= REFRESH))
        .min_by_key(|j| (j.target.process().is_some(), j.last))?;
    job.started = Some(Instant::now());
    Some(job.target)
}

fn look(stop: Arc<AtomicBool>, screens: Arc<AtomicBool>, tx: async_channel::Sender<Found>) {
    let (work, queue) = crossbeam_channel::bounded::<Target>(4);
    let (done, results) = crossbeam_channel::unbounded();
    let mut workers = 0;
    for _ in 0..4 {
        let (queue, done, stop) = (queue.clone(), done.clone(), stop.clone());
        if std::thread::Builder::new()
            .name("Source thumbnail".into())
            .spawn(move || {
                let _runtime = Runtime::start();
                while let Ok(target) = queue.recv() {
                    if stop.load(Ordering::Acquire) {
                        break;
                    }
                    let shot = crate::screen::thumbnail(target);
                    if done.send((target, shot)).is_err() {
                        break;
                    }
                }
            })
            .is_ok()
        {
            workers += 1;
        }
    }
    drop(queue);
    let mut jobs: Vec<Job> = Vec::new();
    let mut refresh = Instant::now();
    let mut active = 0;
    while !stop.load(Ordering::Acquire) {
        if Instant::now() >= refresh {
            let list = sources::list();
            jobs.retain(|j| list.iter().any(|s| s.target == j.target));
            for source in &list {
                if !jobs.iter().any(|j| j.target == source.target) {
                    jobs.push(Job {
                        target: source.target,
                        started: None,
                        last: None,
                        outlined: false,
                    });
                }
            }
            if tx.send_blocking(Found::List(list)).is_err() {
                break;
            }
            if workers == 0 {
                for job in jobs {
                    if tx.send_blocking(Found::Picture(job.target, None)).is_err() {
                        break;
                    }
                }
                return;
            }
            refresh = Instant::now() + REFRESH;
        }
        // A driver can stall even before the timed frame wait starts. Leave
        // that worker alone and let the other slots keep draining the list.
        for job in &mut jobs {
            if let Some(started) = job.started
                && started.elapsed() >= LIMIT
                && job.last != Some(started)
            {
                job.last = Some(started);
                if tx.send_blocking(Found::Picture(job.target, None)).is_err() {
                    return;
                }
            }
        }
        while active < workers {
            let Some(target) = next_job(&mut jobs, screens.load(Ordering::Acquire)) else {
                break;
            };
            if work.send(target).is_err() {
                return;
            }
            active += 1;
        }
        if let Ok((target, shot)) = results.recv_timeout(Duration::from_millis(25)) {
            active -= 1;
            if let Some(job) = jobs.iter_mut().find(|j| j.target == target) {
                job.started = None;
                job.last = Some(Instant::now());
                // Older Windows outlines a capture. Avoid flashing it on every refresh.
                job.outlined = shot.as_ref().is_some_and(|(_, outlined)| *outlined);
                if tx
                    .send_blocking(Found::Picture(target, shot.map(|(image, _)| image)))
                    .is_err()
                {
                    break;
                }
            }
        }
    }
}

impl Room {
    pub(super) fn open_picker(&mut self, cx: &mut Cx) {
        self.close_picker(cx);
        self.thumbs.retain(|t| t.at.elapsed() < FRESH);
        let (tx, rx) = async_channel::bounded(2);
        let picker = Picker {
            screens: Arc::new(AtomicBool::new(self.source.target.process().is_none())),
            sources: None,
            failed: vec![],
            stop: Default::default(),
        };
        let (stop, screens) = (picker.stop.clone(), picker.screens.clone());
        let mine = picker.stop.clone();
        self.picker = Some(picker);
        let started = std::thread::Builder::new()
            .name("Source pictures".into())
            .spawn(move || look(stop, screens, tx));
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
                            let present = |t: Target| list.iter().any(|s| s.target == t);
                            p.failed.retain(|t| present(*t));
                            v.thumbs.retain(|thumb| {
                                if present(thumb.target)
                                    && !thumb.target.minimized()
                                    && (thumb.at.elapsed() < FRESH
                                        || !p.failed.contains(&thumb.target))
                                {
                                    return true;
                                }
                                cx.drop_image(thumb.image.clone(), None);
                                false
                            });
                            p.sources = Some(list);
                        }
                        Found::Picture(target, Some(image)) => {
                            p.failed.retain(|t| *t != target);
                            let thumb = Thumbnail {
                                target,
                                image,
                                at: Instant::now(),
                            };
                            if let Some(slot) = v.thumbs.iter_mut().find(|t| t.target == target) {
                                cx.drop_image(std::mem::replace(slot, thumb).image, None)
                            } else {
                                v.thumbs.push(thumb)
                            }
                        }
                        Found::Picture(target, None) => {
                            if !p.failed.contains(&target) {
                                p.failed.push(target);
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
    pub(super) fn close_picker(&mut self, cx: &mut Cx) {
        if self.picker.take().is_some() {
            for thumb in &self.thumbs {
                cx.drop_image(thumb.image.clone(), None)
            }
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(FRESH).await;
                let _ = this.update(cx, |v, _| {
                    if v.picker.is_none() {
                        v.thumbs.retain(|t| t.at.elapsed() < FRESH);
                    }
                });
            })
            .detach();
        }
    }
    fn source_card(&self, i: usize, s: &Source, picker: &Picker, cx: &mut Cx) -> AnyElement {
        let on = s.target == self.source.target;
        let source = s.clone();
        let picture = self.thumbs.iter().find(|t| t.target == s.target);
        let art = row()
            .relative()
            .w_full()
            .h(px(132.))
            .justify_center()
            .rounded(px(13.))
            .bg(rgb(BASE))
            .map(|d| match picture {
                _ if s.target.minimized() => d.child(text("Minimized", 12.5, GRAY)),
                Some(thumb) => d.child(
                    img(thumb.image.clone())
                        .size_full()
                        .rounded(px(13.))
                        .object_fit(ObjectFit::Contain),
                ),
                None if picker.failed.contains(&s.target) => {
                    d.child(text("Preview unavailable", 12.5, GRAY))
                }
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
        let displays = picker.screens.load(Ordering::Acquire);
        let app = !displays;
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
            usize::from(displays),
            cx,
            |v, i, _, _| {
                if let Some(p) = &mut v.picker {
                    p.screens.store(i == 1, Ordering::Release)
                }
            },
        );
        let mut grid = div()
            .id(if displays { "screens" } else { "windows" })
            .h(px(326.))
            .overflow_y_scroll()
            .flex()
            .flex_wrap()
            .content_start();
        let mut empty = true;
        for (i, s) in picker.sources.iter().flatten().enumerate() {
            if s.target.process().is_none() != displays {
                continue;
            }
            empty = false;
            grid = grid.child(self.source_card(i, s, picker, cx));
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
        let size = crate::screen::fit(w.max(1) as usize, h.max(1) as usize, self.pick.preset);
        let speed = match &self.probe {
            Some(t) if t.at.elapsed().as_secs() < 300 => {
                if t.values.len() >= t.count {
                    let speed = t.values.values().copied().fold(f64::INFINITY, f64::min);
                    let rec = match speed * 0.75 {
                        s if s >= 60. => "4K",
                        s if s >= 38. => "1440p",
                        s if s >= 14. => "1080p",
                        _ => "720p",
                    };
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
            .child(self.quality_choices(cx))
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
                                self.pick.fps,
                                self.pick.mbps()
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
            .child(quality)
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
                    .when(live, |d| {
                        d.child(button(
                            "stop-sharing",
                            "stop",
                            "Stop sharing",
                            RED,
                            cx,
                            Self::stop_share,
                        ))
                    })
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
    /// Size, pictures per second and data. A running share changes at once.
    pub(super) fn quality_choices(&self, cx: &mut Cx) -> Div {
        let q = self.pick;
        let at = |found: Option<usize>| found.unwrap_or(0);
        col()
            .gap_2()
            .child(segments(
                "quality",
                &Preset::ALL.map(|p| ("", p.name())),
                at(Preset::ALL.iter().position(|p| *p == q.preset)),
                cx,
                |v, i, _, cx| {
                    let preset = Preset::ALL[i];
                    v.set_quality(Quality { preset, ..v.pick }, cx)
                },
            ))
            .child(segments(
                "quality-fps",
                &[("detail", "30 FPS"), ("motion", "60 FPS")],
                usize::from(q.fps > 30),
                cx,
                |v, i, _, cx| {
                    let fps = [30, 60][i];
                    v.set_quality(Quality { fps, ..v.pick }, cx)
                },
            ))
            .child(segments(
                "quality-limit",
                &[("", "Auto"), ("", "5"), ("", "10"), ("", "20"), ("", "40 Mbps")],
                at(Quality::LIMITS.iter().position(|l| *l == q.limit)),
                cx,
                |v, i, _, cx| {
                    let limit = Quality::LIMITS[i];
                    v.set_quality(Quality { limit, ..v.pick }, cx)
                },
            ))
    }
}

#[cfg(test)]
mod tests {
    use super::{Instant, Job, REFRESH, Target, next_job};

    fn job(target: Target) -> Job {
        Job {
            target,
            started: None,
            last: None,
            outlined: false,
        }
    }

    #[test]
    fn displays_first_then_windows_without_waiting() {
        let first = Target::Window { handle: 1, pid: 2 };
        let next = Target::Window { handle: 2, pid: 2 };
        let mut jobs = [
            job(first),
            job(Target::Primary),
            job(next),
            job(Target::Monitor(3)),
        ];
        assert_eq!(next_job(&mut jobs, false), Some(Target::Primary));
        assert_eq!(next_job(&mut jobs, false), Some(Target::Monitor(3)));
        assert_eq!(next_job(&mut jobs, true), None);
        assert_eq!(next_job(&mut jobs, false), Some(first));
        assert_eq!(next_job(&mut jobs, false), Some(next));
        assert_eq!(next_job(&mut jobs, false), None);
    }

    #[test]
    fn skips_recent_and_outlined_sources() {
        let mut jobs = [job(Target::Primary), job(Target::Monitor(3))];
        jobs[0].last = Some(Instant::now());
        jobs[1].outlined = true;
        assert_eq!(next_job(&mut jobs, true), None);
        jobs[0].last = Some(Instant::now() - REFRESH);
        assert_eq!(next_job(&mut jobs, true), Some(Target::Primary));
    }
}
