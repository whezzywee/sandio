//! Sharp pictures in chat. The log only holds a small preview, so the picture itself is
//! fetched from its sender while it is on screen, and kept until better use for the space.
use super::*;
use crate::attachment::{self, Kind, Player, Source};

/// Larger pictures wait for a click.
const LIMIT: u64 = 24 << 20;
const KEEP: usize = 36;

pub(super) enum Still {
    Loading(Arc<Player>),
    Ready(Arc<RenderImage>),
    /// Not possible now. Worth another try from this moment.
    Failed(Instant),
}
impl Drop for Still {
    fn drop(&mut self) {
        if let Self::Loading(session) = self {
            session.cancel()
        }
    }
}

impl Room {
    pub(super) fn still(&self, id: &str) -> Option<&Arc<RenderImage>> {
        match self.stills.get(id)? {
            Still::Ready(image) => Some(image),
            _ => None,
        }
    }
    pub(super) fn clear_stills(&mut self, cx: &mut Cx) {
        for (_, still) in std::mem::take(&mut self.stills) {
            if let Still::Ready(image) = &still {
                cx.drop_image(image.clone(), None)
            }
        }
    }
    /// Starts loading what is on screen, two pictures at a time.
    pub(super) fn load_stills(&mut self, cx: &mut Cx) {
        let Some(tag) = self.mesh.tag() else { return };
        let lines = self.lines();
        let (top, end) = (self.scroll.top_item(), lines.len());
        let first = top.min(end.saturating_sub(20)).saturating_sub(4);
        let last = if self.scroll.offset().y == px(0.) && top == 0 {
            end
        } else {
            (self.scroll.bottom_item() + 6).min(end)
        };
        let near = |i: usize| (first..last.max(first)).contains(&i) || i + 20 >= end;
        let mut wanted = vec![];
        for (i, line) in lines.iter().enumerate().rev() {
            if !near(i) {
                continue;
            }
            if let Some(card) = &line.media
                && card.post.info.kind() == Kind::Image
                && card.post.info.size <= LIMIT
            {
                wanted.push((line.data.id.clone(), card.post.clone(), self.holders(line)));
            }
        }
        if self.stills.len() > KEEP {
            let gone: Vec<_> = self
                .stills
                .keys()
                .filter(|id| !wanted.iter().any(|w| w.0 == **id))
                .cloned()
                .collect();
            for id in gone {
                if let Some(Still::Ready(image)) = self.stills.remove(&id).as_ref() {
                    cx.drop_image(image.clone(), None)
                }
            }
        }
        let mut busy = self
            .stills
            .values()
            .filter(|s| matches!(s, Still::Loading(_)))
            .count();
        for (id, post, holders) in wanted {
            let again = match self.stills.get(&id) {
                None => true,
                Some(Still::Failed(at)) => *at <= Instant::now(),
                _ => false,
            };
            let seen = self.shelf.seen(tag, &id);
            let reach = post.local.is_some() || !holders.is_empty();
            if busy >= 2 || !again || (seen.is_none() && !reach) {
                continue;
            }
            busy += 1;
            let session = Arc::new(Player::default());
            let mine = post.local.is_some();
            let source = Source::new(self.mesh.clone(), holders, post, session.clone());
            let place = self.shelf.place(tag, &id);
            self.stills
                .insert(id.clone(), Still::Loading(session.clone()));
            cx.spawn(async move |this, cx| {
                let image = cx
                    .background_executor()
                    .spawn(async move {
                        if let Some(img) = seen.and_then(|p| attachment::load_still(&p).ok()) {
                            return Ok((attachment::texture(img, true), true));
                        }
                        let img = source.still(960, 720)?;
                        // Stays sharp later, when the sender is offline.
                        let kept = !mine && attachment::save_still(&img, &place).is_ok();
                        anyhow::Ok((attachment::texture(img, true), kept))
                    })
                    .await;
                let _ = this.update(cx, |v, cx| {
                    let current = matches!(v.stills.get(&id), Some(Still::Loading(s)) if Arc::ptr_eq(s, &session));
                    if current {
                        let next = match image {
                            Ok((image, kept)) => {
                                if kept {
                                    v.shelf.keep(tag, &id)
                                }
                                Still::Ready(image)
                            }
                            Err(_) => Still::Failed(Instant::now() + Duration::from_secs(20)),
                        };
                        v.stills.insert(id, next);
                        cx.notify()
                    }
                });
            })
            .detach();
        }
    }
}
