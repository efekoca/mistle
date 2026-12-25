//! What the desktop's Christmas tree is drawn from, piece by piece.

use bytemuck::{Pod, Zeroable};
use effects_core::tree::{Lights, MAX_GIFTS, Tree, TreeGifts};

use crate::atlas::{TREE_SIZE, gift_sprite_spec};
use crate::lights::{self, BULBS};

/// Body centres in tree.svg, in slot order.
const SLOTS: [[f32; 2]; 13] = [
    [53., 52.],
    [75., 53.],
    [42., 79.],
    [66., 86.],
    [87., 79.],
    [34., 107.5],
    [62., 117.],
    [94., 110.],
    [26., 136.],
    [67., 148.],
    [96., 141.],
    [37., 168.],
    [93., 168.],
];

/// The most sprites `tree.wgsl` takes: the tree, the gifts, the wire, the star, every bulb with
/// its light and every ornament with the twig before it.
pub const CAPACITY: usize = 3 + MAX_GIFTS + 2 * BULBS.len() + 2 * SLOTS.len();

/// Mirrors `TreeSprite` in `tree.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct Sprite {
    pub origin: [f32; 2],
    pub size: [f32; 2],
    pub tile: [f32; 2],
    pub glow: f32,
    pub scale: f32,
}

/// Where a tree stands on its screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stand {
    /// The middle of its foot.
    pub base: [f64; 2],
    pub scale: f64,
}

/// The pieces of `tree` back to front, its lights as they burn at `now` seconds. With `reduced`
/// motion they burn steadily. The gifts' own picture lies right below the tree's.
pub fn sprites(
    tree: &Tree,
    gifts: &TreeGifts,
    stand: Stand,
    reduced: bool,
    now: f64,
) -> Vec<Sprite> {
    let Stand {
        base: [x, y],
        scale,
    } = stand;
    let origin = [(x - 65. * scale) as f32, (y - 200. * scale) as f32];
    let scale = scale as f32;
    let mut sprites = Vec::with_capacity(CAPACITY);
    let mut push = |[x, y]: [f32; 2], [u, v, w, h]: [f32; 4], glow| {
        sprites.push(Sprite {
            origin: [origin[0] + x * scale, origin[1] + y * scale],
            size: [w, h],
            tile: [u, v],
            glow,
            scale,
        });
    };
    let base = if tree.snow { 133. } else { 1. };
    push([0., 0.], [base, 1., 130., 200.], 0.);
    if tree.plain {
        return sprites;
    }
    if *gifts == TreeGifts::default() {
        push([0., 160.], [265., 163., 130., 40.], 0.);
    } else if gifts.enabled {
        for gift in gifts.items() {
            if let Some(([u, v, w, h], half, y)) = gift_sprite_spec(gift.style) {
                let below = (TREE_SIZE[1] / 3) as f32;
                push([gift.x - half, y], [u, below + v, w, h], 0.);
            }
        }
    }
    if tree.lights != Lights::Off {
        push([0., 0.], [265., 1., 130., 160.], 0.);
        for (i, (at, tile)) in lights::sprites(tree.lights, base).enumerate() {
            let glow = lights::glow(tree, reduced, i % BULBS.len(), now);
            push(at, tile, glow[i / BULBS.len()]);
        }
    }
    for (i, ([x, y], id)) in SLOTS.into_iter().zip(tree.ornaments).enumerate() {
        if (1..=12).contains(&id) {
            let at = [x - 7., y - 10.];
            // Shorter twigs and recessed branches take the smaller atlas row.
            let (u, v) = match i {
                0 | 1 | 4 | 5 | 7 | 11 => (193., 225.),
                _ => (1., 204.),
            };
            push(at, [u + 16. * f32::from(id - 1), v, 14., 17.], 0.);
            // The foreground needles cover the hanger and vary by slot.
            let (col, row) = ((i % 7) as f32, (i / 7) as f32);
            push(at, [230. + 16. * col, 204. + 10. * row, 14., 8.], 0.);
        }
    }
    if tree.star {
        push([54., -19.], [200., 204., 22., 22.], 0.);
    }
    sprites
}

#[cfg(test)]
mod tests {
    use super::*;
    use effects_core::tree::{LightMode, TreeGift};

    const STAND: Stand = Stand {
        base: [100., 300.],
        scale: 1.5,
    };

    fn full() -> Tree {
        Tree {
            enabled: true,
            ornaments: [1; 13],
            ..Tree::default()
        }
    }

    #[test]
    fn a_full_tree_fits_the_shader_and_a_plain_one_is_only_itself() {
        assert_eq!(size_of::<Sprite>(), 32);
        let own = TreeGifts::default();
        let all = sprites(&full(), &own, STAND, false, 0.);
        assert_eq!(all.len(), CAPACITY + 1 - MAX_GIFTS);
        let many = TreeGifts::new(true, &[TreeGift { style: 3, x: 40. }; MAX_GIFTS + 1]);
        assert_eq!(sprites(&full(), &many, STAND, false, 0.).len(), CAPACITY);
        let shader = include_str!("../../../shaders/tree.wgsl");
        assert!(shader.contains(&format!("array<TreeSprite, {CAPACITY}>")));
        let plain = Tree {
            plain: true,
            ..full()
        };
        assert_eq!(sprites(&plain, &many, STAND, false, 0.), all[..1]);
        assert_eq!(all[0].origin, [2.5, 0.]);
    }

    #[test]
    fn chosen_gifts_stand_where_they_were_put() {
        let gifts = |enabled| TreeGifts::new(enabled, &[TreeGift { style: 1, x: 65. }]);
        let shown = |gifts: &TreeGifts| sprites(&full(), gifts, STAND, false, 0.);
        let [with, without] = [true, false].map(|on| shown(&gifts(on)));
        let gift = with[1];
        assert_eq!((gift.tile, gift.size), ([1., 252.], [34., 34.]));
        // Its middle is the tree's, and its foot on the same floor.
        assert_eq!(gift.origin[0] + 17. * 1.5, STAND.base[0] as f32);
        assert_eq!(gift.origin[1] + 34. * 1.5, STAND.base[1] as f32);
        assert_eq!(with.len(), without.len() + 1);
    }

    #[test]
    fn every_bulb_has_the_glow_of_its_place_on_the_wire() {
        let mut tree = full();
        tree.light_mode = LightMode::Chase;
        let burning = |reduced| {
            let all = sprites(&tree, &TreeGifts::new(false, &[]), STAND, reduced, 2.5);
            all[2..2 + 2 * BULBS.len()].to_vec()
        };
        let lit = burning(false);
        for i in 0..BULBS.len() {
            let [thrown, bulb] = lights::glow(&tree, false, i, 2.5);
            assert_eq!((lit[i].glow, lit[i + BULBS.len()].glow), (thrown, bulb));
        }
        assert!(burning(true)[BULBS.len()..].iter().all(|s| s.glow == 1.));
    }
}
