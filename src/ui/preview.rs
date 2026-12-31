//! One local, silent source preview. No network, encoder or file output.
use super::*;
use crate::{
    rubylight::{self, Duplication},
    sources::{Runtime, Target},
};
use std::sync::atomic::AtomicBool;

#[derive(IntoElement)]
struct Preview(Target);
impl RenderOnce for Preview {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let key = match self.0 {
            Target::Primary => "preview-primary".to_string(),
            Target::Monitor(id) => format!("preview-monitor-{id}"),
            Target::Window { handle, pid } => format!("preview-window-{handle}-{pid}"),
        };
        let view = w.use_keyed_state(SharedString::from(key), cx, move |w, cx| {
            cx.new(|cx| Local::new(self.0, w, cx))
        });
        view.read(cx).clone()
    }
}
struct Local {
    image: Option<Arc<RenderImage>>,
    message: &'static str,
    visible: Arc<AtomicBool>,
}
enum Update {
    Frame(image::RgbaImage),
    Status(&'static str),
}
impl Local {
    fn new(target: Target, w: &mut Window, cx: &mut Context<Self>) -> Self {
        let visible = Arc::new(AtomicBool::new(w.is_visible()));
        cx.observe_window_visibility(w, |v, _, w, _| {
            v.visible.store(w.is_visible(), Ordering::Release)
        })
        .detach();
        let (tx, rx) = async_channel::bounded(1);
        cx.on_release({
            let rx = rx.clone();
            move |v, cx| {
                rx.close();
                if let Some(image) = v.image.take() {
                    cx.drop_image(image, None)
                }
            }
        })
        .detach();
        let shown = visible.clone();
        cx.spawn(async move |this, cx| {
            // Ignore sources which the pointer only passes across.
            cx.background_executor()
                .timer(Duration::from_millis(160))
                .await;
            if tx.is_closed() {
                return;
            }
            if std::thread::Builder::new()
                .name("Source preview".into())
                .spawn(move || run(target, shown, tx))
                .is_err()
            {
                let _ = this.update(cx, |v, cx| {
                    v.message = "Preview unavailable";
                    cx.notify()
                });
                return;
            }
            while let Ok(update) = rx.recv().await {
                if this
                    .update(cx, |v, cx| {
                        if let Some(old) = v.image.take() {
                            cx.drop_image(old, None)
                        }
                        match update {
                            Update::Frame(frame) => {
                                v.image =
                                    Some(Arc::new(RenderImage::new([image::Frame::new(frame)])))
                            }
                            Update::Status(msg) => v.message = msg,
                        }
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        Self {
            image: None,
            message: "Opening preview…",
            visible,
        }
    }
}
fn run(target: Target, visible: Arc<AtomicBool>, tx: async_channel::Sender<Update>) {
    let _runtime = Runtime::start();
    let mut capture = None;
    let mut status = None;
    let mut waiting = Instant::now();
    let mut loaded = false;
    while !tx.is_closed() {
        let start = Instant::now();
        let message = if !target.available() {
            Some("Source closed")
        } else if !visible.load(Ordering::Acquire) || !rubylight::desktop_active() {
            Some("Preview paused")
        } else if target.minimized() {
            Some("Restore window to preview")
        } else {
            if capture.is_none() {
                capture = Duplication::open(target).ok()
            }
            match capture.as_mut().map(Duplication::preview) {
                Some(Ok(Some(frame))) if rubylight::desktop_active() && target.available() => {
                    if tx.try_send(Update::Frame(frame)).is_ok() {
                        loaded = true;
                    }
                    None
                }
                Some(Ok(None)) if !loaded && waiting.elapsed() > Duration::from_secs(2) => {
                    Some("Preview unavailable")
                }
                Some(Ok(None)) => None,
                _ => Some("Preview unavailable"),
            }
        };
        if let Some(msg) = message {
            capture = None;
            loaded = false;
            waiting = Instant::now();
            if status != message && tx.try_send(Update::Status(msg)).is_ok() {
                status = message;
            }
            if msg == "Source closed" && status == message {
                break;
            }
        } else {
            status = None
        }
        let wait = if message.is_some() { 650 } else { 250 };
        // Release desktop duplication promptly on confirm. A second stream on
        // the same output may fail while the preview still owns the surface.
        let interval = Duration::from_millis(wait);
        while !tx.is_closed() && start.elapsed() < interval {
            std::thread::sleep(
                interval
                    .saturating_sub(start.elapsed())
                    .min(Duration::from_millis(25)),
            );
        }
    }
}
impl Render for Local {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        if let Some(image) = &self.image {
            img(image.clone())
                .size_full()
                .object_fit(ObjectFit::Contain)
                .into_any_element()
        } else {
            col()
                .size_full()
                .items_center()
                .justify_center()
                .gap_1()
                .child(icon("screen", 21., GRAY))
                .child(text(self.message, 12., GRAY))
                .into_any_element()
        }
    }
}
impl Room {
    pub(super) fn source_preview(&self, target: Target, width: f32) -> Div {
        let mut panel = div()
            .flex_none()
            .w(px(width))
            .h(px(width * 9. / 16.))
            .rounded(px(9.))
            .bg(rgb(0x090a10))
            .overflow_hidden()
            .border_1()
            .border_color(rgb(LINE));
        // A monitor already being shared could include this picker itself.
        if self.live.is_some() && self.live_source.target.process().is_none() {
            panel = panel.child(
                col()
                    .size_full()
                    .items_center()
                    .justify_center()
                    .gap_1()
                    .child(icon("lock", 18., GRAY))
                    .child(text("Hidden while sharing a display", 12., GRAY)),
            )
        } else {
            panel = panel.child(Preview(target))
        }
        panel
    }
}
