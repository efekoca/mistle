use objc2::AnyThread;
use objc2::rc::Retained;
use objc2_app_kit::{
    NSBitmapImageRep, NSColor, NSCompositingOperation as Op, NSGraphicsContext, NSImage,
    NSRectFillUsingOperation,
};
use objc2_core_graphics::CGContext;
use objc2_foundation::{NSData, NSRect, NSSize, ns_string};

use super::layout::rect;

type Image = Retained<NSImage>;

fn image(reps: &[&[u8]], size: NSSize, template: bool) -> Image {
    let image = NSImage::initWithSize(NSImage::alloc(), size);
    for bytes in reps {
        let rep = NSBitmapImageRep::imageRepWithData(&NSData::with_bytes(bytes))
            .expect("bundled panel image must decode");
        rep.setSize(size);
        image.addRepresentation(&rep);
    }
    image.setTemplate(template);
    image
}

macro_rules! reps {
    ($name:expr) => {
        [
            include_bytes!(concat!("../../../../../assets/art/", $name, "@1x.png")).as_slice(),
            include_bytes!(concat!("../../../../../assets/art/", $name, "@2x.png")).as_slice(),
            include_bytes!(concat!("../../../../../assets/art/", $name, "@3x.png")).as_slice(),
        ]
    };
}

pub fn glyphs() -> [Image; 2] {
    [
        reps!("brand/menubar/glyph"),
        reps!("brand/menubar/glyph-paused"),
    ]
    .map(|reps| {
        let glyph = image(&reps, NSSize::new(18., 18.), true);
        glyph.setAccessibilityDescription(Some(ns_string!("Mistle")));
        glyph
    })
}

macro_rules! asset {
    ($name:literal, $w:expr, $h:expr, $template:expr) => {
        image(
            &reps!(concat!("ui/png/", $name)),
            NSSize::new($w, $h),
            $template,
        )
    };
    ($name:literal) => {
        asset!($name, 18., 18., true)
    };
}

pub struct Art {
    pub eolin: [Image; 2],
    pub pause: Image,
    pub play: Image,
    pub timer: Image,
    pub fall: Image,
    pub weather: Image,
    pub dock: Image,
    pub fir: Image,
    pub settings: Image,
    pub power: Image,
    pub undo: Image,
    pub update: Image,
    pub hide: Image,
    pub show: Image,
    pub density: [Image; 5],
    pub wind: [Image; 4],
    pub ball: Image,
    pub clear: Image,
    pub plow: Image,
    pub hesper: Image,
}

impl Art {
    pub fn new() -> Self {
        Self {
            eolin: [
                asset!("eolin-on-light", 88., 88., false),
                asset!("eolin-on-dark", 88., 88., false),
            ],
            pause: asset!("pause"),
            play: asset!("play"),
            timer: asset!("timer"),
            fall: asset!("fall"),
            weather: asset!("weather"),
            dock: asset!("dock"),
            fir: asset!("fir"),
            settings: asset!("settings"),
            power: asset!("power"),
            undo: asset!("revert", 16., 16., true),
            update: asset!("update"),
            hide: asset!("hide"),
            show: asset!("show"),
            density: [
                asset!("d0", 28., 16., true),
                asset!("d1", 28., 16., true),
                asset!("d2", 28., 16., true),
                asset!("d3", 28., 16., true),
                asset!("d4", 28., 16., true),
            ],
            wind: [
                asset!("w0", 28., 16., true),
                asset!("w1", 28., 16., true),
                asset!("w2", 28., 16., true),
                asset!("w3", 28., 16., true),
            ],
            ball: asset!("tile-ball", 48., 32., false),
            clear: asset!("tile-clear", 48., 32., false),
            plow: asset!("tile-plow", 48., 32., false),
            hesper: asset!("tile-hesper", 48., 32., false),
        }
    }
}

pub fn draw(image: &NSImage, x: f64, y: f64, tint: Option<&NSColor>, muted: bool) {
    let size = image.size();
    let r = rect(x.round(), y.round(), size.width, size.height);
    let paint = |op| unsafe {
        image.drawInRect_fromRect_operation_fraction_respectFlipped_hints(
            r,
            NSRect::default(),
            op,
            1.,
            true,
            None,
        )
    };
    if tint.is_none() && !muted {
        paint(Op::SourceOver);
        return;
    }
    let context = NSGraphicsContext::currentContext().expect("drawing context");
    let cg = context.CGContext();
    context.saveGraphicsState();
    if muted {
        CGContext::set_alpha(Some(&cg), 0.5);
    }
    // Keep template tint and desaturation inside the image's alpha mask.
    unsafe { CGContext::begin_transparency_layer_with_rect(Some(&cg), r, None) };
    paint(Op::SourceOver);
    if let Some(color) = tint {
        color.setFill();
        NSRectFillUsingOperation(r, Op::SourceIn);
    } else {
        NSColor::colorWithWhite_alpha(0.5, 0.45).setFill();
        NSRectFillUsingOperation(r, Op::Saturation);
        paint(Op::DestinationIn);
    }
    CGContext::end_transparency_layer(Some(&cg));
    context.restoreGraphicsState();
}
