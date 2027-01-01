use super::{BTreeMap, Deserialize, Desk, Rect, Window, settle};

// Ignore a bad position without losing other objects or screens.
pub(super) fn saved_positions<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
    minimum: f64,
) -> Result<BTreeMap<String, f64>, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    let mut positions = BTreeMap::new();
    if let Some(map) = value.as_object() {
        for (key, value) in map {
            if let Some(coord) = value.as_f64().filter(|&v| v >= minimum) {
                positions.insert(key.clone(), coord);
            }
        }
    }
    Ok(positions)
}

/// The distance still to travel to the new support, and the speed relative to it.
#[derive(Default)]
pub(super) struct Motion {
    by: [f64; 2],
    speed: [f64; 2],
    started: bool,
    pub(super) by_hand: bool,
}

impl Motion {
    pub(super) fn at_rest() -> Self {
        Self {
            started: true,
            ..Self::default()
        }
    }

    pub(super) fn is_over(&self) -> bool {
        self.by == [0.0; 2]
    }

    pub(super) fn following_hand(&self) -> bool {
        self.by_hand && !self.is_over()
    }

    pub(super) fn shown(&self, [x, y]: [f64; 2]) -> [f64; 2] {
        [x + self.by[0], y + self.by[1]]
    }

    /// Follow a moving edge by up to 'push'. Glide or fall the rest of the way.
    pub(super) fn moved(&mut self, from: Option<[f64; 2]>, to: Option<[f64; 2]>, push: [f64; 2]) {
        let Some((from, to)) = from.zip(to).filter(|_| self.started) else {
            *self = Self::default();
            return;
        };
        for i in 0..2 {
            let (off, was) = (from[i] - to[i], self.by[i].abs());
            self.by[i] = if off.abs() > was + push[i] {
                off
            } else {
                off.clamp(-was, was)
            };
            if self.by[i] == 0.0 {
                self.speed[i] = 0.0;
            }
        }
    }

    pub(super) fn step(&mut self, dt: f64) {
        self.started = true;
        if self.is_over() {
            self.by_hand = false;
            return;
        }
        let [aside, below] = &mut self.by;
        let [across, down] = &mut self.speed;
        glide(aside, across, dt);
        if *below < 0.0 {
            *below = settle(*below, down, 0.0, dt);
        } else {
            // A support that returns mid-fall stops the descent.
            *down = down.min(0.);
            glide(below, down, dt);
        }
    }
}

const PULL: f64 = 12.0;

fn glide(off: &mut f64, speed: &mut f64, dt: f64) {
    let pulled = (*speed + PULL * *off) * dt;
    let left = (-PULL * dt).exp();
    (*off, *speed) = ((*off + pulled) * left, (*speed - PULL * pulled) * left);
    if off.abs() < 0.1 && speed.abs() < 1.0 {
        (*off, *speed) = (0.0, 0.0);
    }
}

impl Desk {
    pub(super) fn blocked(
        &self,
        y: f64,
        height: f64,
        skip: Option<u64>,
        obstacle: Option<Rect>,
        windows: &[Window],
    ) -> Vec<(f64, f64)> {
        let mut blocked = Vec::new();
        for r in obstacle.iter().chain(windows.iter().map(|w| &w.frame)) {
            if r.y < y && r.y + r.height > y - height {
                blocked.push((r.x, r.x + r.width));
            }
        }
        for o in self.objects.iter().filter(|o| Some(o.id) != skip) {
            let (x, r) = (o.bottom().x, o.widest());
            blocked.push((x - r, x + r));
        }
        blocked
    }
}

/// Prefer separation but allow an exact fit on a crowded desktop.
pub(super) fn free_x(
    preferred: f64,
    [left, right]: [f64; 2],
    [before, after]: [f64; 2],
    mut blocked: Vec<(f64, f64)>,
) -> Option<f64> {
    blocked.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    for pad in [16.0, 0.0] {
        let mut start = left + pad + before;
        let mut best = None;
        for &(lo, hi) in blocked.iter().chain(&[(right, right)]) {
            let end = lo.min(right) - pad - after;
            if start <= end {
                let x = preferred.clamp(start, end);
                if best.is_none_or(|was: f64| (x - preferred).abs() < (was - preferred).abs()) {
                    best = Some(x);
                }
            }
            start = start.max(hi + pad + before);
        }
        if best.is_some() {
            return best;
        }
    }
    None
}
