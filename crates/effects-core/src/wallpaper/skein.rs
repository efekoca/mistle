//! The geese that cross the sky of a wallpaper every few minutes. Lengths are metres from the
//! viewer, so size, pace and the way to the horizon belong together.

use super::motion::FRAME_DUE_SLACK;

/// Number of `f32` lanes in the `Skein` shader uniform buffer.
pub const UNIFORM_FLOATS: usize = 16;

/// A wing beats about four times a second, too fast for the 15 fps of the other motion.
const FRAME_PERIOD: f64 = 1.0 / 30.0;

/// Seconds from one take-off to the next.
const EVERY: f64 = 240.0;
/// Metres a second, as in skein.wgsl.
const CRUISE: f64 = 14.5;
/// Metres from the place of a bird to its raised wing tips, with its bobbing and weaving.
const REACH: f64 = 1.3;
/// The eye behind the drawings: focal length and horizon in their units.
const FOCAL: f64 = 2600.0;
const HORIZON: f64 = 1230.0;

struct Route {
    distance: f64,
    height: f64,
    /// Degrees from flying straight across the view. Positive leads away from the viewer.
    away: f64,
    climb: f64,
    birds: f64,
    leftward: bool,
}

const ROUTES: [Route; 4] = [
    Route {
        distance: 70.0,
        height: 25.0,
        away: 22.0,
        climb: 3.5,
        birds: 11.0,
        leftward: false,
    },
    Route {
        distance: 115.0,
        height: 23.5,
        away: -14.0,
        climb: 1.0,
        birds: 9.0,
        leftward: true,
    },
    Route {
        distance: 95.0,
        height: 31.0,
        away: 12.0,
        climb: 2.0,
        birds: 13.0,
        leftward: false,
    },
    Route {
        distance: 80.0,
        height: 27.0,
        away: 24.0,
        climb: 4.5,
        birds: 7.0,
        leftward: true,
    },
];

impl Route {
    fn heading(&self) -> [f64; 3] {
        let (away, climb) = (self.away.to_radians(), self.climb.to_radians());
        let side = if self.leftward { -1.0 } else { 1.0 };
        [
            side * away.cos() * climb.cos(),
            climb.sin(),
            away.sin() * climb.cos(),
        ]
    }

    /// The leader takes off just beyond the edge of a drawing of this `width`.
    fn leader(&self, width: f64, age: f64) -> [f64; 3] {
        let heading = self.heading();
        let edge = width / 2.0 / FOCAL * self.distance + 1.5;
        let start = [-heading[0].signum() * edge, self.height, self.distance];
        std::array::from_fn(|i| start[i] + heading[i] * CRUISE * age)
    }

    /// The leader and the last bird of each arm, placed as in skein.wgsl.
    fn tips(&self, leader: [f64; 3]) -> [[f64; 3]; 3] {
        let ahead = self.heading();
        let level = ahead[0].hypot(ahead[2]);
        let right = [ahead[2] / level, 0.0, -ahead[0] / level];
        let short = ((self.birds - 1.0) * 0.4).floor();
        [0.0, self.birds - 1.0 - short, -short].map(|rank: f64| {
            let (behind, aside) = (2.45 * rank.abs(), 1.65 * rank);
            std::array::from_fn(|i| leader[i] - behind * ahead[i] + aside * right[i])
        })
    }

    /// Seconds until the last bird has left the other edge.
    fn duration(&self, width: f64) -> f64 {
        let [across, _, away] = self.heading();
        let slope = width / 2.0 / FOCAL;
        let gaps = self
            .tips(self.leader(width, 0.0))
            .map(|[x, _, distance]| slope * distance - x * across.signum() + REACH);
        gaps.into_iter().fold(0.0, f64::max) / (across.abs() - slope * away) / CRUISE
    }
}

/// A band of sky on the screen, in pixels, and the part of the 16:9 drawing behind it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Strip {
    pub top: f32,
    pub height: f32,
    pub crop: [f32; 4],
}

/// What a screen does about the geese now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sky {
    Empty,
    /// The last frame of this flight still stands.
    Unchanged,
    /// Draw these uniforms on this strip, which stays the same for the whole flight.
    Frame(Strip, [f32; UNIFORM_FLOATS]),
}

/// Follows the flights over one screen.
#[derive(Clone, Copy, Debug, Default)]
pub struct Watch {
    /// The flight in the sky and when it set out on this screen.
    airborne: Option<(u64, f64)>,
    drawn: f64,
}

impl Watch {
    /// `artwork` is the visible rectangle of the drawing, then the size of the whole drawing, as
    /// in `motion_uniforms`. Power saving finishes a flight but starts none.
    pub fn look(
        &mut self,
        now: f64,
        artwork: [f32; 6],
        screen: [f32; 2],
        daylight: f32,
        power_saving: bool,
    ) -> Sky {
        let flying = self.airborne.is_some();
        let flight = Flight::at(now, artwork[4], self.airborne)
            .filter(|_| daylight > 0.0 && (flying || !power_saving));
        let Some(flight) = flight else {
            self.airborne = None;
            return Sky::Empty;
        };
        if flying && now - self.drawn < FRAME_PERIOD - FRAME_DUE_SLACK {
            return Sky::Unchanged;
        }
        self.airborne = Some((flight.number, flight.start));
        self.drawn = if flying {
            (self.drawn + FRAME_PERIOD).max(now - FRAME_PERIOD)
        } else {
            now
        };
        let strip = flight.strip(artwork, screen);
        Sky::Frame(strip, flight.uniforms(strip.crop, daylight))
    }

    /// When the next frame is due, while a flight is in the sky.
    pub fn next_frame(&self) -> Option<f64> {
        self.airborne.map(|_| self.drawn + FRAME_PERIOD)
    }
}

/// One crossing of the sky.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Flight {
    number: u64,
    start: f64,
    age: f64,
    width: f64,
}

impl Flight {
    /// The flight in the sky at monotonic time `now` over a drawing of this `width`. One that is
    /// not `airborne` yet is only picked up soon after its time, and sets out from the edge then,
    /// so no bird ever appears in mid-air.
    fn at(now: f64, width: f32, airborne: Option<(u64, f64)>) -> Option<Self> {
        let number = (now / EVERY) as u64;
        let (on_time, start) = match airborne {
            Some((flying, start)) => (flying == number, start),
            None => (now - number as f64 * EVERY < 0.5, now),
        };
        let flight = Self {
            number,
            start,
            age: now - start,
            width: width.into(),
        };
        (on_time && flight.age < flight.route().duration(flight.width)).then_some(flight)
    }

    fn route(&self) -> &'static Route {
        &ROUTES[(self.number % ROUTES.len() as u64) as usize]
    }

    /// The strip this flight needs on a screen that shows the `artwork` rectangle.
    fn strip(&self, artwork: [f32; 6], [across, down]: [f32; 2]) -> Strip {
        let [x, y, w, h, _, full] = artwork;
        // The 16:10 drawings add sky above the 16:9 one.
        let above = if full == 2400.0 { 144.0 } else { 0.0 };
        let unit = h / down;
        let [first, last] = self.rows().map(|row| (row + above - y) / unit);
        let top = first.floor().clamp(0.0, down - 1.0);
        let height = last.ceil().clamp(top + 1.0, down) - top;
        Strip {
            top,
            height,
            crop: [
                x,
                y - above + top * unit,
                w * (across.ceil() / across),
                height * unit,
            ],
        }
    }

    /// The rows of the 16:9 drawing this flight stays within. Every bird only climbs or only
    /// sinks on the way, so the first and the last moment bound them all.
    fn rows(&self) -> [f32; 2] {
        let route = self.route();
        let moments = [0.0, route.duration(self.width)];
        let tips = moments.map(|age| route.tips(route.leader(self.width, age)));
        let rows = tips.as_flattened().iter().map(|&[_, height, distance]| {
            let row = HORIZON - FOCAL * height / distance;
            (row, FOCAL * REACH / distance)
        });
        rows.fold([f32::MAX, f32::MIN], |[first, last], (row, reach)| {
            [
                first.min((row - reach) as f32),
                last.max((row + reach) as f32),
            ]
        })
    }

    /// Packs the `Skein` uniform buffer.
    fn uniforms(&self, crop: [f32; 4], daylight: f32) -> [f32; UNIFORM_FLOATS] {
        let route = self.route();
        let leader = route.leader(self.width, self.age).map(|v| v as f32);
        let heading = route.heading().map(|v| v as f32);
        let mut lanes = [0.0; UNIFORM_FLOATS];
        lanes[..4].copy_from_slice(&crop);
        lanes[4..8].copy_from_slice(&[
            FOCAL as f32,
            (self.width / 2.0) as f32,
            HORIZON as f32,
            daylight,
        ]);
        lanes[8..11].copy_from_slice(&leader);
        lanes[11] = self.age as f32;
        lanes[12..15].copy_from_slice(&heading);
        lanes[15] = route.birds as f32;
        lanes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ARTWORK: [f32; 6] = [0.0, 0.0, 3840.0, 2400.0, 3840.0, 2400.0];
    const SCREEN: [f32; 2] = [3024.0, 1890.0];

    fn frame(sky: Sky) -> Option<(Strip, [f32; UNIFORM_FLOATS])> {
        match sky {
            Sky::Frame(strip, uniforms) => Some((strip, uniforms)),
            _ => None,
        }
    }

    #[test]
    fn a_flight_is_seen_from_its_start_or_not_at_all() {
        for start in [0.0, EVERY, 7.0 * EVERY] {
            let mut late = Watch::default();
            for age in [0.6, 5.0, 9.0] {
                let sky = late.look(start + age, ARTWORK, SCREEN, 1.0, false);
                assert_eq!((sky, late.next_frame()), (Sky::Empty, None));
            }
            let mut watch = Watch::default();
            for age in [0.4, 5.0, 9.0] {
                let sky = watch.look(start + age, ARTWORK, SCREEN, 1.0, false);
                assert!(frame(sky).is_some());
            }
            // The machine slept until the next flight was over the middle of the screen.
            let sky = watch.look(start + EVERY + 6.0, ARTWORK, SCREEN, 1.0, false);
            assert_eq!(sky, Sky::Empty);
        }
    }

    #[test]
    fn a_flight_noticed_late_still_enters_from_the_edge() {
        let art = [0.0, 0.0, 3840.0, 2160.0, 3840.0, 2160.0];
        for number in 0..ROUTES.len() {
            let start = number as f64 * EVERY;
            let mut watch = Watch::default();
            let mut ages = Vec::new();
            for age in [0.4, 0.9, 1.4] {
                let sky = watch.look(start + age, art, SCREEN, 1.0, false);
                let (_, u) = frame(sky).unwrap();
                ages.push(u[11]);
                if ages.len() == 1 {
                    // The leader's place across the drawing, from its middle.
                    let across = u[4] * u[8] / u[10];
                    assert!(across.abs() > u[5], "{across} of {}", u[5]);
                }
            }
            assert_eq!(ages, [0.0, 0.5, 1.0]);
        }
    }

    #[test]
    fn geese_fly_by_day_and_only_finish_a_flight_on_low_power() {
        let mut watch = Watch::default();
        assert_eq!(watch.look(0.1, ARTWORK, SCREEN, 0.0, false), Sky::Empty);
        assert_eq!(watch.look(0.2, ARTWORK, SCREEN, 1.0, true), Sky::Empty);
        assert!(frame(watch.look(0.3, ARTWORK, SCREEN, 1.0, false)).is_some());
        assert!(frame(watch.look(4.0, ARTWORK, SCREEN, 1.0, true)).is_some());
        assert_eq!(watch.look(5.0, ARTWORK, SCREEN, 0.0, true), Sky::Empty);
    }

    #[test]
    fn a_flight_runs_at_thirty_frames_on_one_strip() {
        for number in 0..ROUTES.len() {
            for artwork in [ARTWORK, [640.0, 0.0, 3840.0, 2160.0, 5120.0, 2160.0]] {
                let mut watch = Watch::default();
                let start = number as f64 * EVERY;
                let strips: Vec<_> = (0..300)
                    .map(|tick| start + f64::from(tick) / 60.0)
                    .filter_map(|now| {
                        let drawn = frame(watch.look(now, artwork, SCREEN, 1.0, false));
                        let next = watch.next_frame().unwrap() - now;
                        assert!((-0.001..0.034).contains(&next), "{next}");
                        drawn
                    })
                    .map(|(strip, _)| strip)
                    .collect();
                assert!((150..=151).contains(&strips.len()), "{}", strips.len());
                let strip = strips[0];
                assert!(strips.iter().all(|other| *other == strip));
                assert!(strip.top >= 0.0 && strip.top + strip.height <= SCREEN[1]);
                assert!(strip.height < 0.4 * SCREEN[1], "{strip:?}");
            }
        }
    }
}
