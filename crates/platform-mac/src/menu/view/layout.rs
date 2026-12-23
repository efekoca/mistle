use effects_core::panel::{Action, Button, Panel};
use objc2_foundation::{NSPoint, NSRect, NSSize};

pub const WIDTH: f64 = 356.;
pub const RADIUS: f64 = 20.;
pub const SWITCH: f64 = 34.;

pub fn rect(x: f64, y: f64, w: f64, h: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(w, h))
}

pub fn inset(r: NSRect, by: f64) -> NSRect {
    rect(
        r.origin.x + by,
        r.origin.y + by,
        r.size.width - 2. * by,
        r.size.height - 2. * by,
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Primary,
    Single,
    Density,
    Wind,
    Tiles,
}

#[derive(Clone, Copy)]
pub struct Control {
    pub button: Button,
    pub frame: NSRect,
    pub group: Group,
}

pub struct Layout {
    pub model: Panel,
    pub bounds: NSRect,
    pub intro: NSRect,
    pub head: NSRect,
    pub gauges: [NSRect; 2],
    pub toggles: NSRect,
    pub controls: Vec<Control>,
}

#[derive(Clone, Copy)]
pub enum Move {
    Tab(bool),
    Left,
    Right,
    Up,
    Down,
}

impl Layout {
    pub fn new(model: Panel) -> Self {
        let resting = model.break_line.is_some();
        let mut height = if resting { 120. } else { 96. };
        if model.end_break.is_some() {
            height += 64.;
        }
        if model.status.warning.is_some() {
            height += 20.;
        }
        let head = rect(12., 12., 332., height);
        let intro = rect(12., 12., 332., height + if resting { 0. } else { 80. });
        let base = intro.origin.y + intro.size.height;
        let extra = 32. * (model.undo_remove.iter().count() + model.update.iter().count()) as f64;
        let switches = 8. + SWITCH * model.switches.len() as f64;
        let tiles = base + 208. + switches;
        let bounds = rect(0., 0., WIDTH, tiles + 248. + extra);
        let gauges = [40., 132.].map(|offset| rect(12., base + offset, 332., 52.));
        let toggles = rect(12., base + 196., 332., switches);
        let mut controls = Vec::with_capacity(23);
        let mut add = |button, frame, group| {
            controls.push(Control {
                button,
                frame,
                group,
            })
        };
        let primary_y = height
            - if resting { 40. } else { 38. }
            - if model.end_break.is_some() { 44. } else { 0. };
        add(
            model.primary,
            rect(116., primary_y, 176., 36.),
            Group::Primary,
        );
        if let Some(button) = model.end_break {
            add(
                button,
                rect(116., primary_y + 44., 176., 36.),
                Group::Single,
            );
        }
        if let Some(durations) = model.durations() {
            for (i, button) in durations.into_iter().enumerate() {
                add(
                    button,
                    rect(
                        24. + 108. * i as f64,
                        base - 44.,
                        if i == 2 { 92. } else { 100. },
                        32.,
                    ),
                    Group::Single,
                );
            }
        }
        let mut x = 16.;
        for (button, width) in model.density.into_iter().zip([72., 44., 72., 52., 84.]) {
            add(
                button,
                rect(x, gauges[0].origin.y + 4., width, 44.),
                Group::Density,
            );
            x += width;
        }
        for (i, button) in model.wind.into_iter().enumerate() {
            add(
                button,
                rect(16. + 81. * i as f64, gauges[1].origin.y + 4., 81., 44.),
                Group::Wind,
            );
        }
        for (i, button) in model.switches.into_iter().enumerate() {
            add(
                button,
                rect(24., toggles.origin.y + 4. + i as f64 * SWITCH, 308., SWITCH),
                Group::Single,
            );
        }
        for (i, button) in model.tiles.into_iter().enumerate() {
            add(
                button,
                rect(
                    12. + 170. * (i % 2) as f64,
                    tiles + 88. * (i / 2) as f64,
                    162.,
                    80.,
                ),
                Group::Tiles,
            );
        }
        for (i, button) in model
            .undo_remove
            .into_iter()
            .chain(model.update)
            .chain([model.settings, model.quit])
            .enumerate()
        {
            add(
                button,
                rect(24., tiles + 176. + 32. * i as f64, 268., 32.),
                Group::Single,
            );
        }
        Self {
            model,
            bounds,
            intro,
            head,
            gauges,
            toggles,
            controls,
        }
    }

    pub fn index(&self, action: Action) -> Option<usize> {
        self.controls
            .iter()
            .position(|c| c.button.action == action && c.button.enabled())
    }

    pub fn next(&self, focus: Option<Action>, movement: Move) -> Option<Action> {
        let items = &self.controls;
        let count = items.len();
        let current = focus.and_then(|a| self.index(a));
        let reverse = matches!(movement, Move::Tab(true) | Move::Left | Move::Up);
        let start = current.unwrap_or(if reverse { 0 } else { count - 1 });
        let group = current.map(|i| items[i].group);
        if matches!(movement, Move::Up | Move::Down)
            && group == Some(Group::Tiles)
            && let Some(other_row) = items.iter().find(|c| {
                c.group == Group::Tiles
                    && c.frame.origin.x == items[start].frame.origin.x
                    && Some(c.button.action) != focus
                    && c.button.enabled()
            })
        {
            return Some(other_row.button.action);
        }
        // Tab enters a group at its choice, or at its first button when there is none.
        let entry = |group| {
            let mut buttons = items
                .iter()
                .filter(|c| c.group == group && c.button.enabled())
                .map(|c| c.button);
            let first = buttons.clone().next();
            buttons.find(|b| b.checked).or(first).map(|b| b.action)
        };
        for step in 1..=count {
            let i = (start + if reverse { count - step } else { step }) % count;
            let c = items[i];
            if !c.button.enabled() {
                continue;
            }
            let target = match movement {
                Move::Tab(_) => match c.group {
                    Group::Single | Group::Primary => true,
                    _ => group != Some(c.group) && Some(c.button.action) == entry(c.group),
                },
                _ => {
                    group == Some(c.group)
                        && matches!(c.group, Group::Density | Group::Wind | Group::Tiles)
                }
            };
            if target {
                return Some(c.button.action);
            }
        }
        focus
    }
}
