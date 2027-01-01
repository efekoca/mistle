//! What the GPU draws for one pose, in order. Each system turns a `Pen` into a pipeline of its own.
use super::{Frame, Posed, SIZE};
use crate::cat::Cat;
use std::ops::Range;

/// Which sides of a surface are left out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cull {
    Front,
    Back,
    Neither,
}

/// One kind of stroke. Everything is tested against the depth that is there, "less or equal".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Pen {
    /// The shadow map, which has depth only.
    Shade,
    /// The ball in the lap is drawn elsewhere. Here it only hides what is behind it, then takes the shade.
    Hide,
    Fur,
    Face,
    Coat,
    Pad,
    Damp,
    Bloom,
    Bead,
    Lap,
}

pub struct Nib {
    pub vertex: &'static str,
    pub fragment: Option<&'static str>,
    /// Premultiplied, over what is there.
    pub blended: bool,
    /// Whether it leaves colour behind, and depth.
    pub seen: bool,
    pub solid: bool,
    pub cull: Cull,
    /// Pulled toward the camera by one step of depth and of slope, as it lies on the surface it was cut from.
    pub nearer: bool,
}

impl Pen {
    pub const ALL: [Self; 10] = [
        Self::Shade,
        Self::Hide,
        Self::Fur,
        Self::Face,
        Self::Coat,
        Self::Pad,
        Self::Damp,
        Self::Bloom,
        Self::Bead,
        Self::Lap,
    ];

    pub fn nib(self) -> Nib {
        let solid = |vertex, fragment| Nib {
            vertex,
            fragment: Some(fragment),
            blended: false,
            seen: true,
            solid: true,
            cull: Cull::Back,
            nearer: false,
        };
        let film = |vertex, fragment, cull| Nib {
            blended: true,
            solid: false,
            cull,
            ..solid(vertex, fragment)
        };
        match self {
            // The far sides throw the shadow.
            Self::Shade => Nib {
                fragment: None,
                seen: false,
                cull: Cull::Front,
                ..solid("shade_vs", "")
            },
            Self::Hide => Nib {
                seen: false,
                ..solid("kiri_vs", "kiri_fs")
            },
            Self::Fur => solid("kiri_vs", "kiri_fs"),
            Self::Face => solid("kiri_vs", "face_fs"),
            Self::Coat => solid("kiri_vs", "pelt_fs"),
            Self::Pad => film("pad_vs", "pad_fs", Cull::Neither),
            Self::Damp => Nib {
                nearer: true,
                ..film("damp_vs", "damp_fs", Cull::Back)
            },
            Self::Bloom => film("bloom_vs", "bloom_fs", Cull::Neither),
            Self::Bead => film("bead_vs", "bead_fs", Cull::Back),
            Self::Lap => Nib {
                blended: true,
                ..solid("kiri_vs", "lap_fs")
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stroke {
    /// Triangles, a run of `Mesh::indices`.
    Run(Range<u32>),
    /// This many strips of four vertices, each an instance from 0 on.
    Quads(u32),
}

impl Posed {
    /// `software` takes fewer triangles and leaves out thin whiskers, for a machine without a graphics card.
    pub fn new(software: bool) -> Self {
        Self {
            lighter: software,
            ..Self::default()
        }
    }

    /// The picture of all of her, or of what lies before the ball in the lap.
    pub fn view(&self, front: bool) -> Option<&Frame> {
        if front { &self.front } else { &self.frame }.as_deref()
    }

    /// What fills the shadow map, with `Pen::Shade`.
    pub fn casters(&self) -> &[Range<u32>] {
        &self.casters
    }

    /// The strokes of a picture.
    pub fn strokes(&self, front: bool) -> impl Iterator<Item = (Pen, Stroke)> {
        let run = |pen, run: &Range<u32>| (pen, Stroke::Run(run.clone()));
        let ball = move |pen| front.then(|| run(pen, &self.ball));
        let quads = |pen, count: usize| (count > 0).then_some((pen, Stroke::Quads(count as u32)));
        ball(Pen::Hide)
            .into_iter()
            .chain(self.solid.iter().map(move |r| run(Pen::Fur, r)))
            .chain([run(Pen::Face, &self.face), run(Pen::Coat, &self.coat)])
            .chain(quads(Pen::Pad, self.shadows))
            .chain(self.damp.iter().map(move |r| run(Pen::Damp, r)))
            .chain(quads(Pen::Bloom, usize::from(self.bloom)))
            .chain(self.bead.iter().map(move |r| run(Pen::Bead, r)))
            .chain(ball(Pen::Lap))
    }

    /// The pixels around the ball, left, top, right and bottom. The picture before it is drawn there
    /// only: elsewhere its edges would lie twice over the same ones.
    pub fn around_ball(&self, density: f32) -> [u32; 4] {
        const HALF: f32 = 10.;
        let edge = |at: f32, side: usize| (at.clamp(0., SIZE[side]) * density).round() as u32;
        let [x, y] = self.lap;
        [
            edge(x - HALF, 0),
            edge(y - HALF, 1),
            edge(x + HALF, 0),
            edge(y + HALF, 1),
        ]
    }
}

/// The pixels of a picture at `density`.
pub fn pixels(density: f32) -> [u32; 2] {
    SIZE.map(|n| (n * density).round() as u32)
}

/// The pose, and how many pixels there are in a point.
type Key = (usize, f32);

/// Which pose the picture on the GPU shows. It is drawn again only when that has changed.
#[derive(Default)]
pub struct Sitting {
    posed: Posed,
    shown: Option<Key>,
    /// The same, before the GPU has the commands.
    next: Option<Key>,
}

impl Sitting {
    pub fn new(software: bool) -> Self {
        Self {
            posed: Posed::new(software),
            ..Self::default()
        }
    }

    /// Works out a pose whose picture is still to be drawn, with its pixels per point. `scale` is the
    /// display's.
    pub fn pose(&mut self, cat: &Cat, scale: f32) -> Option<(f32, &Posed)> {
        let drawing = cat.visible()?;
        let (pose, _) = drawing.preview_frame()?;
        // The screen takes the mean of two by two pixels, so that her edges stay smooth as she moves.
        let density = 2. * scale * cat.size() as f32;
        let key = (pose, density);
        if self.shown == Some(key) {
            return None;
        }
        (self.shown, self.next) = (None, None);
        drawing.pose(density, &mut self.posed)?;
        self.next = Some(key);
        Some((density, &self.posed))
    }

    /// The commands that draw it could not be made.
    pub fn refused(&mut self) {
        self.next = None;
    }

    /// The GPU has the commands.
    pub fn submitted(&mut self) {
        self.shown = self.shown.or(self.next.take());
    }

    /// Whether there is a picture to put on the screen.
    pub fn ready(&self) -> bool {
        self.shown.or(self.next).is_some()
    }

    /// The GPU has lost the picture.
    pub fn forget(&mut self) {
        (self.shown, self.next) = (None, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pen_is_where_its_number_says() {
        for (i, pen) in Pen::ALL.into_iter().enumerate() {
            assert_eq!(pen as usize, i);
            let nib = pen.nib();
            assert!(super::super::WGSL.contains(&format!("fn {}(", nib.vertex)));
            if let Some(fragment) = nib.fragment {
                assert!(super::super::WGSL.contains(&format!("fn {fragment}(")));
            }
        }
    }

    #[test]
    fn the_ball_hides_first_and_takes_the_shade_last() {
        let posed = Posed {
            solid: vec![10..20, 30..40],
            face: 40..50,
            coat: 50..60,
            ball: 60..70,
            damp: Some(0..5),
            bead: Some(5..10),
            shadows: 3,
            bloom: true,
            lap: [5., 40.],
            ..Posed::default()
        };
        let pens = |front| posed.strokes(front).map(|(pen, _)| pen).collect::<Vec<_>>();
        use Pen::*;
        let all = [Fur, Fur, Face, Coat, Pad, Damp, Bloom, Bead];
        assert_eq!(pens(false), all);
        assert_eq!(pens(true), [&[Hide][..], &all, &[Lap]].concat());
        assert!(posed.strokes(false).any(|s| s == (Pad, Stroke::Quads(3))));
        assert!(posed.strokes(false).any(|s| s == (Bloom, Stroke::Quads(1))));
        assert_eq!(posed.around_ball(2.), [0, 60, 30, 100]);
        assert_eq!(pixels(4.), [448, 288]);
    }
}
