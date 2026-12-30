use effects_core::panel::{Action, Availability, BREAK_TITLE, GAUGE_TITLES};
use effects_core::tr;
use objc2::AnyThread;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::{
    NSAttributedStringNSStringDrawing, NSBezierPath, NSColor, NSCompositingOperation, NSFont,
    NSFontAttributeName, NSForegroundColorAttributeName, NSGradient, NSGraphicsContext,
    NSKernAttributeName, NSRectFillUsingOperation, NSShadow,
};
use objc2_foundation::{
    NSAttributedString, NSDictionary, NSNumber, NSPoint, NSRect, NSSize, NSString,
};

use super::art::{self, Art};
use super::layout::{BAR, Control, Group, Layout, RADIUS, SWITCH, inset, rect};

type Color = Retained<NSColor>;

fn color(hex: u32, alpha: f64) -> Color {
    let c = |shift: u32| ((hex >> shift) & 255) as f64 / 255.;
    NSColor::colorWithSRGBRed_green_blue_alpha(c(16), c(8), c(0), alpha)
}

struct Palette {
    canvas: Color,
    card: Color,
    text: Color,
    soft: Color,
    accent: Color,
    on: Color,
    tint: Color,
    track: Color,
    active: Color,
    hair: Color,
    edge: Color,
    shine: Color,
    shade: Color,
}

impl Palette {
    fn new(dark: bool) -> Self {
        let rgb = |day, night| color(if dark { night } else { day }, 1.);
        let line = |day, night| {
            if dark {
                color(0xadcadf, night)
            } else {
                color(0x081f38, day)
            }
        };
        Self {
            canvas: rgb(0xf1f4f9, 0x122135),
            card: rgb(0xffffff, 0x203146),
            text: rgb(0x081f38, 0xf3f9ff),
            soft: rgb(0x3f5f7c, 0xadcadf),
            accent: rgb(0x4364cd, 0x8fa8fc),
            on: rgb(0xffffff, 0x081f38),
            tint: rgb(0xeef2fe, 0x253858),
            track: rgb(0x6c89a3, 0x677e93),
            active: rgb(0x4364cd, 0x5479fa),
            hair: line(0.10, 0.14),
            edge: line(0.16, 0.23),
            shine: if dark {
                color(0xf3f9ff, 0.09)
            } else {
                color(0xffffff, 0.9)
            },
            shade: rgb(0x081f38, 0x000610),
        }
    }

    fn raised(&self, frame: NSRect, radius: f64, fill: &NSColor, alpha: f64) {
        saved(|| {
            let shadow = NSShadow::new();
            shadow.setShadowOffset(NSSize::new(0., -1.));
            shadow.setShadowBlurRadius(2.);
            shadow.setShadowColor(Some(&self.shade.colorWithAlphaComponent(alpha)));
            shadow.set();
            fill.setFill();
            path(frame, radius).fill();
        });
    }

    fn card(&self, frame: NSRect) {
        self.raised(frame, 12., &self.card, 0.07);
        stroke(inset(frame, -0.5), 12.5, 1., &self.hair);
    }

    fn secondary(&self, frame: NSRect) {
        self.raised(frame, 8., &self.card, 0.05);
        stroke(inset(frame, 0.5), 7.5, 1., &self.edge);
    }
}

fn saved(f: impl FnOnce()) {
    NSGraphicsContext::saveGraphicsState_class();
    f();
    NSGraphicsContext::restoreGraphicsState_class();
}

fn path(r: NSRect, radius: f64) -> Retained<NSBezierPath> {
    NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(r, radius, radius)
}

fn stroke(r: NSRect, radius: f64, width: f64, color: &NSColor) {
    let outline = path(r, radius);
    outline.setLineWidth(width);
    color.setStroke();
    outline.stroke();
}

pub fn pressed(frame: NSRect) {
    NSColor::colorWithWhite_alpha(0., 0.1).setFill();
    path(frame, 8.).fill();
}

fn line(frame: NSRect, color: &NSColor) {
    color.setFill();
    NSRectFillUsingOperation(frame, NSCompositingOperation::SourceOver);
}

struct Text(Retained<NSAttributedString>);

impl Text {
    fn new(label: &str, size: f64, weight: f64, ink: &NSColor) -> Self {
        let shortcut = label.starts_with(['⌘', '⌥']);
        let font = if shortcut || label.contains(':') {
            NSFont::monospacedDigitSystemFontOfSize_weight(size, weight)
        } else {
            NSFont::systemFontOfSize_weight(size, weight)
        };
        let kern = NSNumber::new_f64(if size == 18. {
            -0.4
        } else if shortcut {
            0.
        } else {
            -0.1
        });
        let values: [&AnyObject; 3] = [&font, ink, &kern];
        unsafe {
            let attrs = NSDictionary::from_slices(
                &[
                    NSFontAttributeName,
                    NSForegroundColorAttributeName,
                    NSKernAttributeName,
                ],
                &values,
            );
            Self(NSAttributedString::initWithString_attributes(
                NSAttributedString::alloc(),
                &NSString::from_str(label),
                Some(&attrs),
            ))
        }
    }

    fn width(&self) -> f64 {
        self.0.size().width
    }

    fn at(&self, x: f64, center_y: f64) {
        self.0
            .drawAtPoint(NSPoint::new(x, center_y - self.0.size().height / 2.));
    }

    fn centered(&self, x: f64, y: f64) {
        self.at(x - self.width() / 2., y);
    }
}

/// The tiles over "Press [esc] to show everything again", on whatever wallpaper there is.
pub fn bar(bounds: NSRect, tiles: [Control; BAR], art: &Art) {
    const KEY: f64 = 36.;
    let p = &Palette::new(true);
    p.canvas.colorWithAlphaComponent(0.92).setFill();
    path(bounds, RADIUS).fill();
    stroke(inset(bounds, 0.5), RADIUS - 0.5, 1., &p.edge);
    for tile in tiles {
        draw_control(tile, p, art, false);
    }
    let (press, rest) = tr("Press {0} to show everything again")
        .split_once("{0}")
        .expect("the sentence names the key");
    let press = Text::new(press.trim_end(), 13., 0.23, &p.text);
    let key = Text::new("esc", 12., 0.23, &p.soft);
    let rest = Text::new(rest.trim_start(), 13., 0.23, &p.text);
    let width = press.width() + 8. + KEY + 8. + rest.width();
    let start = (bounds.mid().x - width / 2.).round();
    let middle = (tiles[0].frame.max().y + bounds.max().y) / 2.;
    press.at(start, middle);
    let cap = rect(start + press.width() + 8., middle - 12., KEY, 24.);
    p.secondary(cap);
    key.centered(cap.mid().x, middle);
    rest.at(cap.max().x + 8., middle);
}

pub fn draw(layout: &Layout, art: &Art, dark: bool, focus: Option<Action>) {
    let palette = Palette::new(dark);
    let p = &palette;
    let model = &layout.model;
    p.canvas.setFill();
    path(layout.bounds, RADIUS).fill();
    stroke(inset(layout.bounds, 0.5), RADIUS - 0.5, 1., &p.edge);
    saved(|| {
        path(inset(layout.bounds, 1.), RADIUS - 1.).addClip();
        line(rect(1., 1., layout.bounds.size.width - 2., 1.), &p.shine);
    });

    p.card(layout.intro);
    saved(|| {
        path(layout.intro, 12.).addClip();
        NSGradient::initWithStartingColor_endingColor(NSGradient::alloc(), &p.tint, &p.card)
            .expect("sRGB gradient")
            .drawInRect_angle(layout.head, 15.);
    });
    art::draw(
        &art.eolin[dark as usize],
        20.,
        layout.head.mid().y - 44.,
        None,
        false,
    );
    let title = tr(model.status.title());
    let title_y = if model.break_line.is_some() { 40. } else { 38. };
    let mut heading = Text::new(title, 18., 0.35, &p.text);
    if heading.width() > 216. {
        heading = Text::new(title, 15., 0.35, &p.text);
    }
    heading.at(116., title_y);
    let mut y = title_y + 22.;
    if let Some(rest) = &model.break_line {
        let (before, after) = rest.around_time();
        let before = Text::new(before, 12., 0.12, &p.text);
        before.at(116., y);
        let time = if dark {
            color(0xffe49a, 1.)
        } else {
            p.accent.clone()
        };
        let time = Text::new(&rest.time, 12., 0.33, &time);
        time.at(116. + before.width(), y);
        Text::new(after, 12., 0.12, &p.text).at(116. + before.width() + time.width(), y);
        y += 20.;
        if let Some(note) = rest.note {
            Text::new(note, 12., 0.12, &p.text).at(116., y);
            y += 20.;
        }
    } else {
        Text::new(tr(BREAK_TITLE), 12., 0.31, &p.text).at(24., layout.head.max().y + 18.);
    }
    if let Some(warning) = model.status.warning {
        Text::new(tr(warning), 12., 0.31, &p.soft).at(116., y);
    }

    for (gauge, title) in layout.gauges.into_iter().zip(GAUGE_TITLES) {
        Text::new(tr(title), 12., 0.31, &p.text).at(24., gauge.min().y - 18.);
        p.card(gauge);
    }
    p.card(layout.toggles);
    for i in 1..model.switches.len() {
        let y = layout.toggles.min().y + 4. + i as f64 * SWITCH;
        line(rect(24., y, 308., 1.), &p.hair);
    }

    let mut previous = None;
    for &control in &layout.controls {
        draw_control(control, p, art, previous == Some(control.group));
        previous = (!control.button.checked).then_some(control.group);
    }
    if let Some(i) = focus.and_then(|a| layout.index(a)) {
        let control = layout.controls[i];
        let (frame, radius) = match control.button.action {
            Action::Snowfall | Action::Automatic | Action::Dock | Action::Tree => {
                (rect(296., control.frame.mid().y - 14., 36., 28.), 12.)
            }
            _ if control.group == Group::Tiles => (control.frame, 12.),
            _ => (control.frame, 8.),
        };
        stroke(inset(frame, -3.), radius + 3., 2., &p.accent);
    }
}

fn draw_control(control: Control, p: &Palette, art: &Art, divider: bool) {
    use Action::*;
    let Control {
        button,
        frame: r,
        group,
    } = control;
    let center = r.mid();
    let x = r.min().x;
    let y = r.min().y;
    let checked = button.checked;
    let muted = button.availability == Availability::Disabled;
    let ink = match button.availability {
        Availability::Enabled => &p.text,
        Availability::Disabled => &p.soft,
        Availability::Busy => &p.accent,
    };
    let shortcut = |label| {
        let text = Text::new(label, 12., 0.23, &p.soft);
        text.at(332. - text.width(), center.y);
    };
    match button.action {
        Pause | Resume | EndBreak => {
            let primary = group == Group::Primary;
            let ink = if primary {
                p.raised(r, 8., &p.accent, 0.1);
                stroke(inset(r, 0.5), 7.5, 1., &p.hair);
                shortcut("⌘P");
                &p.on
            } else {
                p.secondary(r);
                ink
            };
            let icon = match button.action {
                Pause => &art.pause,
                Resume => &art.play,
                _ => &art.timer,
            };
            let label = Text::new(button.label, 13., if primary { 0.30 } else { 0.23 }, ink);
            let start = center.x - (label.width() + 26.) / 2.;
            art::draw(icon, start, center.y - 9., Some(ink), false);
            label.at(start + 26., center.y);
        }
        StartBreak(_) => {
            p.secondary(r);
            Text::new(button.label, 11., 0.23, ink).centered(center.x, center.y);
        }
        Density(i) | Wind(i) => {
            let icon = if group == Group::Density {
                &art.density[i]
            } else {
                &art.wind[i]
            };
            if checked {
                p.raised(r, 8., &p.accent, 0.12);
            } else if divider {
                line(rect(x, y + 12., 1., 20.), &p.edge);
            }
            art::draw(
                icon,
                center.x - 14.,
                y + 4.,
                Some(if checked { &p.on } else { &p.soft }),
                false,
            );
            let (weight, ink) = if checked { (0.30, &p.on) } else { (0.23, ink) };
            Text::new(button.label, 11., weight, ink).centered(center.x, y + 32.);
        }
        Snowfall | Automatic | Dock | Tree => {
            let icon = match button.action {
                Snowfall => &art.fall,
                Automatic => &art.weather,
                Dock => &art.dock,
                _ => &art.fir,
            };
            art::draw(icon, x, center.y - 9., Some(&p.soft), false);
            Text::new(button.label, 12., 0.12, ink).at(x + 26., center.y);
            let track = rect(296., center.y - 10., 36., 20.);
            if checked { &p.active } else { &p.track }.setFill();
            path(track, 10.).fill();
            stroke(inset(track, 0.5), 9.5, 1., &p.hair);
            let thumb = rect(if checked { 314. } else { 298. }, center.y - 8., 16., 16.);
            p.raised(thumb, 8., &NSColor::whiteColor(), 0.23);
        }
        Make | Remove | Plow | Invite | EndVisit => {
            p.card(r);
            let image = match button.action {
                Make => &art.ball,
                Remove => &art.clear,
                Plow => &art.plow,
                _ => &art.hesper,
            };
            art::draw(image, center.x - 24., y + 7., None, muted);
            // Every tile's label is two short lines.
            let (first, second) = button.label.rsplit_once(' ').unwrap_or((button.label, ""));
            Text::new(first, 11., 0.23, ink).centered(center.x, y + 49.);
            Text::new(second, 11., 0.23, ink).centered(center.x, y + 62.);
        }
        UndoRemove | InstallUpdate | HideElse | ShowElse | Settings | Quit => {
            let (icon, key) = match button.action {
                UndoRemove => (&art.undo, None),
                InstallUpdate => (&art.update, None),
                HideElse => (&art.hide, Some("⌥⌘H")),
                ShowElse => (&art.show, Some("esc")),
                Settings => (&art.settings, Some("⌘,")),
                _ => (&art.power, Some("⌘Q")),
            };
            let half = icon.size().width / 2.;
            art::draw(icon, x + 9. - half, center.y - half, Some(&p.soft), muted);
            Text::new(button.label, 12., 0.23, ink).at(x + 26., center.y);
            if let Some(key) = key {
                shortcut(key);
            }
        }
    }
}
