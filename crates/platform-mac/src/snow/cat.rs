use super::*;
use effects_core::cat::art::ATLAS_SIZE;
use objc2_metal::{MTLCopyAllDevices, MTLResource};

#[test]
fn each_cat_coat_fits_one_texture() {
    let [w, h] = ATLAS_SIZE;
    let coats: [(&str, &[u8]); 4] = [
        (
            "ginger",
            include_bytes!(concat!(env!("OUT_DIR"), "/cat-ginger.bgra")),
        ),
        (
            "grey",
            include_bytes!(concat!(env!("OUT_DIR"), "/cat-grey.bgra")),
        ),
        (
            "black",
            include_bytes!(concat!(env!("OUT_DIR"), "/cat-black.bgra")),
        ),
        (
            "white",
            include_bytes!(concat!(env!("OUT_DIR"), "/cat-white.bgra")),
        ),
    ];
    let devices = MTLCopyAllDevices();
    assert!(devices.count() > 0);
    for device in devices.iter() {
        let library = device
            .newLibraryWithData_error(&DispatchData::from_static_bytes(LIBRARY))
            .unwrap();
        for (i, (coat, pixels)) in coats.iter().enumerate() {
            assert!(coats[..i].iter().all(|(_, p)| p != pixels));
            let texture = atlas_texture(&library, w, h, pixels);
            let bytes = texture.allocatedSize();
            println!(
                "{} {coat} {w} × {h}: {} BGRA8 bytes, {bytes} allocated",
                device.name(),
                pixels.len()
            );
            assert!(pixels.len() <= 2_000_000 && bytes <= 2_000_000);
        }
    }
}
