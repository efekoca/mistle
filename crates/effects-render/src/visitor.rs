//! What Hesper is drawn from: posed joints in paint order.

use effects_core::visit::{BACK, FRONT, Frame, HEIGHT, SCALE};
use effects_core::visitor::PARTS;

use crate::character::{Joints, Sprite};
use crate::{DOCK, Params};

/// [x, y, width, height] in atlas points. The last three replace a tile in place.
const TILES: [[f32; 4]; PARTS + 3] = [
    [87., 49., 31., 16.],  // scarf tail
    [120., 49., 24., 13.], // far arm
    [43., 24., 22., 22.],  // light
    [91., 24., 16., 22.],  // lantern
    [31., 61., 11., 8.],   // hand
    [55., 64., 7., 15.],   // far thigh
    [147., 24., 7., 20.],  // far shin
    [16., 61., 13., 11.],  // far boot
    [64., 64., 7., 15.],   // near thigh
    [146., 49., 7., 20.],  // near shin
    [1., 61., 13., 11.],   // near boot
    [109., 24., 21., 20.], // torso
    [1., 24., 40., 23.],   // cloak
    [132., 24., 13., 20.], // near arm
    [1., 1., 32., 21.],    // head
    [103., 1., 52., 21.],  // hat
    [1., 49., 52., 10.],   // snow
    [44., 61., 5., 5.],    // glint
    [55., 49., 30., 13.],  // scarf
    [35., 1., 32., 21.],   // blink
    [69., 1., 32., 21.],   // happy
    [67., 24., 22., 22.],  // steady light
];

/// What the cat stands before and what stands before her.
pub struct Halves {
    pub front: Joints,
    /// The sleeve around the cat.
    pub behind: Option<Joints>,
}

/// The joints of `frame`, or `None` when nothing of it shows. `gates` stand at the ends of the
/// lane, and their near rim cuts it off.
pub fn halves(frame: &Frame, params: &Params, gates: bool) -> Option<Halves> {
    let behind = frame.pose.behind().map(|pose| Frame { pose, ..*frame });
    Some(Halves {
        front: joints(frame, params, gates)?,
        behind: behind.and_then(|frame| joints(&frame, params, gates)),
    })
}

fn joints(frame: &Frame, params: &Params, gates: bool) -> Option<Joints> {
    if hidden(frame, params) || !frame.pose.parts.iter().any(|part| part.opacity > 0.) {
        return None;
    }
    let Frame { anchor, clip, .. } = *frame;
    // Taper only where the moving silhouette can cross an end of the Dock. A negative feather
    // asks for the curved near rim of the gate.
    let feather = if gates {
        -1.
    } else if frame.on_dock {
        let left = BACK as f32 - (anchor[0] - clip[0]);
        let right = FRONT as f32 - (clip[1] - anchor[0]);
        left.max(right).clamp(0., 16.)
    } else {
        0.
    };
    let sprite = |part| Sprite::new(part, &TILES, anchor, SCALE as f32, clip, feather);
    Some(frame.pose.paint().map(sprite))
}

/// Past the ends of the lane, off the screen or wholly behind the Dock. The bounds have room for
/// the lantern and a deep bed.
fn hidden(frame: &Frame, params: &Params) -> bool {
    let [x, y] = frame.anchor;
    let left = (x - BACK as f32).max(frame.clip[0]).max(0.);
    let right = (x + FRONT as f32).min(frame.clip[1]).min(params.screen[0]);
    let top = (y - HEIGHT as f32 - 32.).max(0.);
    let bottom = (y + 2.).min(params.screen[1]);
    let [dock_x, dock_y, width, height] = params.rect[0];
    left >= right
        || top >= bottom
        || (params.surface[DOCK].width > 0.
            && dock_x <= left
            && dock_x + width >= right
            && dock_y <= top
            && dock_y + height >= bottom)
}
