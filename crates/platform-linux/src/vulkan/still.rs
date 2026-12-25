//! Draws snow without a window and checks its pixels, like the stills on the other systems.

use ash::vk;
use effects_core::DENSITIES;
use effects_render::{
    BED_SIZE, COLS, DEBRIS, MAX_PARTICLES, PARTICLE_BYTES, Params, SLOTS, Snow, WORKGROUP,
    flake_atlas,
};

use super::*;

const SIZE: [u32; 2] = [480, 320];
const FORMAT: vk::Format = vk::Format::B8G8R8A8_UNORM;

fn groups(threads: usize) -> u32 {
    threads.div_ceil(WORKGROUP) as u32
}

fn dispatch(
    d: &ash::Device,
    c: vk::CommandBuffer,
    pipeline: &Pipeline,
    sets: &[vk::DescriptorSet],
    groups: u32,
) {
    // SAFETY: `c` is recording; the pipeline and sets belong to this device.
    unsafe {
        d.cmd_bind_pipeline(c, pipeline.bind_point, pipeline.pipeline);
        d.cmd_bind_descriptor_sets(c, pipeline.bind_point, pipeline.layout, 0, sets, &[]);
        d.cmd_dispatch(c, groups, 1, 1);
    }
}

fn draw(
    d: &ash::Device,
    c: vk::CommandBuffer,
    pipeline: &Pipeline,
    sets: &[vk::DescriptorSet],
    vertices: u32,
    instances: u32,
) {
    // SAFETY: as above, inside a render pass.
    unsafe {
        d.cmd_bind_pipeline(c, pipeline.bind_point, pipeline.pipeline);
        d.cmd_bind_descriptor_sets(c, pipeline.bind_point, pipeline.layout, 0, sets, &[]);
        d.cmd_draw(c, vertices, instances, 0, 0);
    }
}

fn upload_atlas(gpu: &Gpu) -> Image {
    let pixels = flake_atlas::bake();
    let side = flake_atlas::SIDE as u32;
    let layers = flake_atlas::COUNT as u32;
    let atlas = gpu
        .image(
            [side, side],
            layers,
            vk::Format::R8G8B8A8_UNORM,
            vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST,
        )
        .unwrap();
    let staging = gpu
        .buffer(pixels.len(), vk::BufferUsageFlags::TRANSFER_SRC)
        .unwrap();
    gpu.write(&staging, 0, &pixels);
    let transition = |old, new, src, dst| {
        vk::ImageMemoryBarrier::default()
            .old_layout(old)
            .new_layout(new)
            .src_access_mask(src)
            .dst_access_mask(dst)
            .image(atlas.image)
            .subresource_range(colour_range(layers))
    };
    gpu.run(|d, c| {
        let copy = vk::BufferImageCopy::default()
            .image_subresource(
                vk::ImageSubresourceLayers::default()
                    .aspect_mask(vk::ImageAspectFlags::COLOR)
                    .layer_count(layers),
            )
            .image_extent(vk::Extent3D {
                width: side,
                height: side,
                depth: 1,
            });
        // SAFETY: `c` is recording; the image and buffer belong to this device.
        unsafe {
            d.cmd_pipeline_barrier(
                c,
                vk::PipelineStageFlags::TOP_OF_PIPE,
                vk::PipelineStageFlags::TRANSFER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[transition(
                    vk::ImageLayout::UNDEFINED,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    vk::AccessFlags::empty(),
                    vk::AccessFlags::TRANSFER_WRITE,
                )],
            );
            d.cmd_copy_buffer_to_image(
                c,
                staging.buffer,
                atlas.image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                &[copy],
            );
            d.cmd_pipeline_barrier(
                c,
                vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::FRAGMENT_SHADER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[transition(
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                    vk::AccessFlags::TRANSFER_WRITE,
                    vk::AccessFlags::SHADER_READ,
                )],
            );
        }
    })
    .unwrap();
    gpu.destroy_buffer(staging);
    atlas
}

#[test]
fn snow_still() {
    let gpu = match Gpu::new() {
        Ok(gpu) => gpu,
        Err(e) if std::env::var_os("MISTLE_REQUIRE_VULKAN").is_none() => {
            println!("SKIP snow_still: {e}");
            return;
        }
        Err(e) => panic!("{e}"),
    };
    println!("drawing on {}", gpu.name);
    let storage = vk::BufferUsageFlags::STORAGE_BUFFER;
    let make = |size, usage| gpu.buffer(size, usage).unwrap();
    let params = make(size_of::<Params>(), vk::BufferUsageFlags::UNIFORM_BUFFER);
    let particles = make((MAX_PARTICLES + DEBRIS) * PARTICLE_BYTES, storage);
    let heights = make(BED_SIZE * 4, storage);
    let relaxed = make(BED_SIZE * 4, storage);
    let scooped = make(4, storage);
    let tracks = make(SLOTS * COLS * 4, storage);
    let [width, height] = SIZE;
    let readback = make(
        (width * height * 4) as usize,
        vk::BufferUsageFlags::TRANSFER_DST,
    );
    let atlas = upload_atlas(&gpu);
    let sampler = gpu.linear_sampler().unwrap();
    let resources = |b: Binding| match (b.group, b.binding) {
        (0, 0) => Resource::Buffer(params.buffer),
        (0, 1 | 4) => Resource::Buffer(particles.buffer),
        (0, 2) => Resource::Buffer(heights.buffer),
        (0, 3 | 5) => Resource::Buffer(relaxed.buffer),
        (0, 6) => Resource::Buffer(scooped.buffer),
        (0, 10 | 11) => Resource::Buffer(tracks.buffer),
        (1, 2) => Resource::Image(atlas.view),
        (1, 3) => Resource::Sampler(sampler),
        other => panic!("nothing to bind at {other:?}"),
    };

    let pass = gpu.render_pass(FORMAT).unwrap();
    let pipelines = [
        gpu.compute("init").unwrap(),
        gpu.compute("update").unwrap(),
        gpu.compute("relax").unwrap(),
        gpu.graphics("snow_vs", "snow_fs", pass).unwrap(),
        gpu.graphics("flake_vs", "flake_fs", pass).unwrap(),
    ];
    let sets: Vec<_> = pipelines
        .iter()
        .map(|p| gpu.bind(p, &resources).unwrap())
        .collect();
    let [init, update, relax, piles, flakes] = &pipelines;
    let target = gpu
        .image(
            SIZE,
            1,
            FORMAT,
            vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_SRC,
        )
        .unwrap();
    let framebuffer = gpu.framebuffer(pass, &target, SIZE).unwrap();

    let mut snow = Snow::new(width as f32, height as f32, DENSITIES[2].1, 30.0);
    gpu.write(&params, 0, bytemuck::bytes_of(snow.params()));
    let seeded = (MAX_PARTICLES + DEBRIS).max(BED_SIZE);
    gpu.run(|d, c| dispatch(d, c, init, &sets[0], groups(seeded)))
        .unwrap();
    // Four seconds of snow: enough for flakes everywhere and a first pile on the floor.
    let frames = 120;
    for frame in 0..frames {
        let p = *snow.step(&[], &[]);
        gpu.write(&params, 0, bytemuck::bytes_of(&p));
        let last = frame + 1 == frames;
        gpu.run(|d, c| {
            let active = (p.count + p.debris) as usize;
            if active > 0 {
                dispatch(d, c, update, &sets[1], groups(active));
                barrier(d, c, vk::PipelineStageFlags::COMPUTE_SHADER);
            }
            dispatch(d, c, relax, &sets[2], groups(SLOTS * COLS));
            if !last {
                return;
            }
            barrier(
                d,
                c,
                vk::PipelineStageFlags::VERTEX_SHADER | vk::PipelineStageFlags::FRAGMENT_SHADER,
            );
            let area = vk::Rect2D::default().extent(vk::Extent2D { width, height });
            let clear = [vk::ClearValue::default()];
            // SAFETY: `c` is recording and every handle belongs to this device.
            unsafe {
                d.cmd_begin_render_pass(
                    c,
                    &vk::RenderPassBeginInfo::default()
                        .render_pass(pass)
                        .framebuffer(framebuffer)
                        .render_area(area)
                        .clear_values(&clear),
                    vk::SubpassContents::INLINE,
                );
                d.cmd_set_viewport(
                    c,
                    0,
                    &[vk::Viewport::default()
                        .width(width as f32)
                        .height(height as f32)
                        .max_depth(1.0)],
                );
                d.cmd_set_scissor(c, 0, &[area]);
            }
            draw(d, c, piles, &sets[3], 4, SLOTS as u32);
            if active > 0 {
                draw(d, c, flakes, &sets[4], 4, active as u32);
            }
            let copy = vk::BufferImageCopy::default()
                .image_subresource(
                    vk::ImageSubresourceLayers::default()
                        .aspect_mask(vk::ImageAspectFlags::COLOR)
                        .layer_count(1),
                )
                .image_extent(vk::Extent3D {
                    width,
                    height,
                    depth: 1,
                });
            // SAFETY: as above; the render pass leaves the image ready to copy from.
            unsafe {
                d.cmd_end_render_pass(c);
                d.cmd_copy_image_to_buffer(
                    c,
                    target.image,
                    vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    readback.buffer,
                    &[copy],
                );
            }
        })
        .unwrap();
    }

    let pixels = gpu.read(&readback);
    let (translucent, over) = effects_render::premultiplied_check(&pixels);
    let drawn = pixels.chunks_exact(4).filter(|px| px[3] > 0).count();
    let floor = pixels[((height - 2) * width * 4) as usize..]
        .chunks_exact(4)
        .filter(|px| px[3] > 0)
        .count();
    println!(
        "{drawn} pixels drawn, {translucent} translucent, {over} over their alpha, {floor} on the floor row"
    );
    write_png(&pixels, "linux_snow.png");
    assert_eq!(over, 0, "colour above alpha: not premultiplied");
    assert!(drawn > 500, "only {drawn} pixels drawn");

    // SAFETY: the GPU finished every submission above.
    unsafe {
        gpu.device.destroy_framebuffer(framebuffer, None);
        gpu.device.destroy_render_pass(pass, None);
        gpu.device.destroy_sampler(sampler, None);
    }
    for p in pipelines {
        gpu.destroy_pipeline(p);
    }
    for b in [
        params, particles, heights, relaxed, scooped, tracks, readback,
    ] {
        gpu.destroy_buffer(b);
    }
    gpu.destroy_image(target);
    gpu.destroy_image(atlas);
}

/// Writes BGRA as RGBA, premultiplied as drawn, to `target/stills`.
fn write_png(bgra: &[u8], name: &str) {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/stills");
    std::fs::create_dir_all(&dir).unwrap();
    let rgba: Vec<u8> = bgra
        .chunks_exact(4)
        .flat_map(|px| [px[2], px[1], px[0], px[3]])
        .collect();
    let file = std::fs::File::create(dir.join(name)).unwrap();
    let mut encoder = png::Encoder::new(file, SIZE[0], SIZE[1]);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&rgba)
        .unwrap();
}
