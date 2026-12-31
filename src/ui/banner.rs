//! Visible covers have their own clock, independent of the mic and of room repaints.
use super::*;

#[derive(IntoElement)]
pub(super) struct Animated {
    pub source: Arc<Image>,
    pub poster: Arc<Image>,
    pub radius: Pixels,
}
impl RenderOnce for Animated {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        // Scope both the view and decoded textures to the displayed artwork.
        // The outer state never notifies the entire room on a frame tick.
        let owner = w.use_keyed_state(("banner", self.source.id()), cx, move |w, cx| {
            cx.new(|cx| Banner::new(self, w, cx))
        });
        owner.read(cx).clone()
    }
}

struct Banner {
    still: Arc<Image>,
    radius: Pixels,
    frames: Vec<(u32, Arc<RenderImage>)>,
    start: Instant,
    scheduled: bool,
}
impl Banner {
    fn new(art: Animated, w: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe_window_visibility(w, |_, _, _, cx| cx.notify())
            .detach();
        cx.on_release(|v, cx| {
            let mut released = HashSet::new();
            for (_, image) in v.frames.drain(..) {
                if released.insert(Arc::as_ptr(&image)) {
                    cx.drop_image(image, None);
                }
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            let frames = cx
                .background_executor()
                .spawn(async move {
                    crate::banner::timeline(&art.source.bytes, |mut pixels| {
                        for p in pixels.as_mut().as_chunks_mut::<4>().0 {
                            p.swap(0, 2);
                        }
                        Arc::new(RenderImage::new([image::Frame::new(pixels)]))
                    })
                    .unwrap_or_default()
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                v.frames = frames;
                v.start = Instant::now();
                cx.notify()
            });
        })
        .detach();
        Self {
            still: art.poster,
            radius: art.radius,
            frames: vec![],
            start: Instant::now(),
            scheduled: false,
        }
    }
}
impl Render for Banner {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some((period, _)) = self.frames.last() else {
            return img(self.still.clone())
                .size_full()
                .rounded(self.radius)
                .object_fit(ObjectFit::Cover)
                .into_any_element();
        };
        let phase = (self.start.elapsed().as_millis() % u128::from(*period)) as u32;
        let index = self.frames.partition_point(|(end, _)| *end <= phase);
        let (end, image) = &self.frames[index];
        if self.frames.len() > 1 && !self.scheduled && w.is_visible() {
            self.scheduled = true;
            let delay = Duration::from_millis(u64::from(*end - phase));
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(delay).await;
                let _ = this.update(cx, |v, cx| {
                    v.scheduled = false;
                    cx.notify()
                });
            })
            .detach();
        }
        img(image.clone())
            .size_full()
            .rounded(self.radius)
            .object_fit(ObjectFit::Cover)
            .into_any_element()
    }
}
