//! Keep the footprint under the resident until the load comes off the snow.
use super::*;

#[derive(PartialEq, Eq)]
enum Posture {
    Seated,
    Front,
    Folded,
    Asleep,
}

pub(super) struct Rest {
    pub(super) anchor: f32,
    slot: PawSlot,
    since: u64,
    posture: Posture,
    span: [f32; 2],
    fore: Option<[f32; 2]>,
}

impl Rest {
    fn capture(drawing: &Drawing, slot: PawSlot, posture: Posture, since: u64) -> Option<Self> {
        let u = &drawing.uniforms;
        let bounds = |part: effects_core::objects::CatPart| {
            let x = part.center[0] as f32;
            let r = part.axes[0] as f32;
            [x - r, x + r]
        };
        let [mut left, mut right] = bounds(drawing.parts[2]?);
        let fore = if matches!(posture, Posture::Seated | Posture::Front) {
            // The rear feet tuck against the haunches. The forefeet stay separate.
            left = left.min(u.paws[1]).min(u.paws[3]);
            right = right.max(u.paws[1]).max(u.paws[3]);
            Some([u.paws[0], u.paws[2]])
        } else {
            let [a, b] = bounds(drawing.parts[1]?);
            left = left.min(a);
            right = right.max(b);
            for (&x, &load) in u.paws.iter().zip(&u.weights) {
                if load > 0. {
                    left = left.min(x);
                    right = right.max(x);
                }
            }
            None
        };
        Some(Self {
            anchor: u.anchor[0],
            slot,
            posture,
            since,
            span: [left, right],
            fore,
        })
    }

    fn release(self, now: u64, out: &mut PawPrints) {
        let elapsed = now.saturating_sub(self.since);
        // A transition through a rest pose doesn't have time to pack the snow.
        if elapsed < 500 {
            return;
        }
        let [left, right] = self.span;
        let depth = 0.45 + 0.45 * (elapsed as f32 / 10_000.).min(1.);
        out.push(PawPrint {
            slot: self.slot,
            x: self.anchor + (left + right) * 0.5,
            shape: Impression::Rest {
                radius: (right - left) * 0.5,
                depth,
            },
        });
        if let Some(paws) = self.fore {
            for (i, x) in paws.into_iter().enumerate() {
                out.push(PawPrint {
                    slot: self.slot,
                    x: self.anchor + x,
                    shape: Impression::Paw { near: i == 0 },
                });
            }
        }
    }
}

pub(super) fn update(
    rest: &mut Option<Rest>,
    frame: &Frame<'_>,
    now: u64,
    support: Option<PawSlot>,
    drawing: &Drawing,
    out: &mut PawPrints,
) {
    use State::*;
    let posture = match (frame.state, frame.stage) {
        (Sit, Stage::Hold) => Posture::Seated,
        (SitFront, Stage::Hold) => Posture::Front,
        (Loaf, Stage::Hold) | (LieDown, _) => Posture::Folded,
        (Sleep, _) => Posture::Asleep,
        // Grooming and turning don't take the weight off the seat.
        (Petted | Yawn | Shake | SitFront | Sit, _) | (Loaf, Stage::Clip) => return,
        (Turn, _) if frame.seated_turn => return,
        _ => {
            if let Some(print) = rest.take() {
                print.release(now, out);
            }
            return;
        }
    };
    let Some(slot) = support else { return };
    if let Some(last) = rest
        && last.slot == slot
        && last.posture == posture
    {
        return;
    }
    // Folding down extends the same contact. Breathing, glances and blinks
    // must not shift its centre or restart the clock.
    let since = rest
        .as_ref()
        .filter(|r| r.slot == slot)
        .map_or(now, |r| r.since);
    *rest = Rest::capture(drawing, slot, posture, since);
}
