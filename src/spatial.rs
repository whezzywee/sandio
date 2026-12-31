//! Listener-relative speaker positions. Only the listener hears their layout.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
#[derive(Serialize, Deserialize, Default, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Line,
    #[default]
    Arc,
    Grid,
    Manual,
}
impl Mode {
    pub const ALL: [Self; 4] = [Self::Line, Self::Arc, Self::Grid, Self::Manual];
}
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(default)]
pub struct Spatial {
    pub enabled: bool,
    pub mode: Mode,
    pub width: f32,
    pub room: f32,
    pub distance: f32,
    pub angle: f32,
    pub manual: BTreeMap<u64, (f32, f32)>,
    #[serde(default)]
    pub volumes: BTreeMap<u64, u16>,
}
impl Default for Spatial {
    fn default() -> Self {
        Self {
            enabled: false,
            mode: Mode::Arc,
            width: 0.9,
            room: 25.,
            distance: 0.72,
            angle: 120.,
            manual: Default::default(),
            volumes: Default::default(),
        }
    }
}
impl Spatial {
    // x spans -1..1. Depth runs from the listener (0) to the far wall (1).
    pub fn position(&self, id: u64, i: usize, n: usize) -> (f32, f32) {
        let d = self.distance.clamp(0.15, 1.);
        let across = |k: usize, count: usize| {
            if count <= 1 {
                0.
            } else {
                2. * k as f32 / (count - 1) as f32 - 1.
            }
        };
        let arc = || {
            let theta = across(i, n) * self.angle.clamp(15., 180.).to_radians() / 2.;
            (theta.sin() * d, theta.cos() * d)
        };
        match self.mode {
            Mode::Line => (across(i, n) * 0.86, d),
            Mode::Arc => arc(),
            Mode::Grid => {
                let cols = (n as f32).sqrt().ceil().max(1.) as usize;
                let row = i / cols;
                let count = (n - row * cols).min(cols);
                (
                    across(i % cols, count) * 0.85,
                    d * (1. - row as f32 / n.div_ceil(cols).max(1) as f32 * 0.85),
                )
            }
            Mode::Manual => self
                .manual
                .get(&id)
                .copied()
                .map(|(x, y)| (x.clamp(-1., 1.), y.clamp(0., 1.)))
                .unwrap_or_else(arc),
        }
    }
    pub fn layout(&self, ids: &[u64]) -> BTreeMap<u64, Location> {
        if !self.enabled && self.volumes.is_empty() {
            return BTreeMap::new();
        }
        ids.iter()
            .enumerate()
            .map(|(i, &id)| {
                let volume = f32::from(self.volume(id)) / 100.;
                if !self.enabled {
                    return (
                        id,
                        Location {
                            pan: 0.,
                            gain: volume,
                        },
                    );
                }
                let (x, y) = self.position(id, i, ids.len());
                let r = x.hypot(y);
                let pan = x / r.max(0.15) * self.width.clamp(0., 1.);
                let meters = r * self.room.clamp(4., 100.).sqrt() * 0.5;
                (
                    id,
                    Location {
                        pan,
                        gain: volume / (1. + 0.16 * meters),
                    },
                )
            })
            .collect()
    }
    pub fn volume(&self, id: u64) -> u16 {
        self.volumes.get(&id).copied().unwrap_or(100).min(200)
    }
}
#[derive(Clone, Copy)]
pub struct Location {
    pub pan: f32,
    pub gain: f32,
}
impl Default for Location {
    fn default() -> Self {
        Self { pan: 0., gain: 1. }
    }
}
#[test]
fn placement_and_distance() {
    let mut s = Spatial {
        enabled: true,
        ..Default::default()
    };
    for mode in Mode::ALL {
        s.mode = mode;
        for n in 1..32 {
            for i in 0..n {
                let (x, y) = s.position(i as u64, i, n);
                assert!(x.abs() <= 1. && (-0.001..=1.).contains(&y))
            }
        }
    }
    s.manual.insert(7, (-1., 0.));
    assert!(s.layout(&[7])[&7].pan < 0.);
    s.mode = Mode::Arc;
    let a = s.layout(&[8, 9, 10]);
    assert!(a[&8].pan < 0. && a[&9].pan == 0. && a[&10].pan > 0.);
    s.room = 100.;
    assert!(a[&8].gain > s.layout(&[8, 9, 10])[&8].gain);
    s.enabled = false;
    assert!(s.layout(&[8]).is_empty());
}
