//! wgpu path (Metal backend): the same WGSL, drawn into the same IOSurface textures, which are wrapped
//! through wgpu-hal.

use std::cell::RefCell;
use std::time::Instant;

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_metal::{MTLDevice, MTLTexture, MTLTextureType};
use wgpu::hal::api::Metal;

use super::{
    COLS, HEIGHT_BYTES, MAX_PARTICLES, PARTICLE_BYTES, Params, SLOTS, SOURCE, Texture, WORKGROUP,
};

pub struct Scene {
    device: wgpu::Device,
    queue: wgpu::Queue,
    update: wgpu::ComputePipeline,
    relax: wgpu::ComputePipeline,
    accumulation: wgpu::RenderPipeline,
    flakes: wgpu::RenderPipeline,
    params: wgpu::Buffer,
    /// `Queue::write_buffer` allocates a fresh staging buffer on every call; the belt reuses them.
    belt: RefCell<wgpu::util::StagingBelt>,
    /// Per height-buffer parity: (compute bind group, draw bind group).
    bind: [(wgpu::BindGroup, wgpu::BindGroup); 2],
    /// IOSurface textures wrapped so far, by Metal texture address.
    targets: RefCell<Vec<(usize, wgpu::TextureView)>>,
}

impl Scene {
    pub fn new(metal_device: &ProtocolObject<dyn MTLDevice>, params: &Params) -> Self {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::METAL,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = pollster::block_on(instance.request_adapter(&Default::default()))
            .expect("wgpu adapter");
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            required_limits: adapter.limits(),
            ..Default::default()
        }))
        .expect("wgpu device");
        // The IOSurface textures are made on our MTLDevice; wgpu may only wrap its own device's.
        let same = unsafe { device.as_hal::<Metal>() }.is_some_and(|d| {
            std::ptr::eq(
                Retained::as_ptr(d.raw_device()).cast::<u8>(),
                (metal_device as *const ProtocolObject<dyn MTLDevice>).cast::<u8>(),
            )
        });
        assert!(same, "wgpu picked a different MTLDevice");

        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: None,
            source: wgpu::ShaderSource::Wgsl(SOURCE.into()),
        });
        let entry = |binding, visibility, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty,
            count: None,
        };
        let uniform = wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let storage = |read_only| wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only },
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let compute_stage = wgpu::ShaderStages::COMPUTE;
        let compute_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                entry(0, compute_stage, uniform),
                entry(1, compute_stage, storage(false)),
                entry(2, compute_stage, storage(false)),
                entry(3, compute_stage, storage(false)),
            ],
        });
        let draw_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT, uniform),
                entry(4, wgpu::ShaderStages::VERTEX, storage(true)),
                entry(5, wgpu::ShaderStages::FRAGMENT, storage(true)),
            ],
        });
        let pipeline_layout = |layout: &wgpu::BindGroupLayout| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: None,
                bind_group_layouts: &[Some(layout)],
                immediate_size: 0,
            })
        };
        let compute_pipeline_layout = pipeline_layout(&compute_layout);
        let draw_pipeline_layout = pipeline_layout(&draw_layout);
        let compute = |name: &str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(name),
                layout: Some(&compute_pipeline_layout),
                module: &module,
                entry_point: Some(name),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let blend = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
            operation: wgpu::BlendOperation::Add,
        };
        let target = [Some(wgpu::ColorTargetState {
            format: wgpu::TextureFormat::Bgra8UnormSrgb,
            blend: Some(wgpu::BlendState {
                color: blend,
                alpha: blend,
            }),
            write_mask: wgpu::ColorWrites::ALL,
        })];
        let render = |vertex: &str, fragment: &str| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(fragment),
                layout: Some(&draw_pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some(vertex),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(fragment),
                    compilation_options: Default::default(),
                    targets: &target,
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let buffer = |size: usize, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: size as u64,
                usage,
                mapped_at_creation: false,
            })
        };
        let params_buffer = buffer(
            size_of::<Params>(),
            wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        );
        let particles = buffer(MAX_PARTICLES * PARTICLE_BYTES, wgpu::BufferUsages::STORAGE);
        let heights = [0, 1].map(|_| buffer(HEIGHT_BYTES, wgpu::BufferUsages::STORAGE));
        let bind = [0, 1].map(|current| {
            let (now, next) = (&heights[current], &heights[1 - current]);
            let group = |layout, entries: &[(u32, &wgpu::Buffer)]| {
                let entries: Vec<_> = entries
                    .iter()
                    .map(|&(binding, buffer)| wgpu::BindGroupEntry {
                        binding,
                        resource: buffer.as_entire_binding(),
                    })
                    .collect();
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: None,
                    layout,
                    entries: &entries,
                })
            };
            (
                group(
                    &compute_layout,
                    &[(0, &params_buffer), (1, &particles), (2, now), (3, next)],
                ),
                group(
                    &draw_layout,
                    &[(0, &params_buffer), (4, &particles), (5, next)],
                ),
            )
        });

        queue.write_buffer(&params_buffer, 0, params.bytes());
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_bind_group(0, &bind[0].0, &[]);
            pass.set_pipeline(&compute("init"));
            pass.dispatch_workgroups(groups(MAX_PARTICLES.max(SLOTS * COLS)), 1, 1);
        }
        let index = queue.submit([encoder.finish()]);
        wait(&device, index);

        Self {
            update: compute("update"),
            relax: compute("relax"),
            accumulation: render("snow_vs", "snow_fs"),
            flakes: render("flake_vs", "flake_fs"),
            params: params_buffer,
            belt: RefCell::new(wgpu::util::StagingBelt::new(
                device.clone(),
                size_of::<Params>() as u64,
            )),
            bind,
            targets: RefCell::default(),
            device,
            queue,
        }
    }

    pub fn render(&self, target: &Texture, params: &Params, current: usize) -> f64 {
        let view = self.view(target);
        let (compute, draw) = &self.bind[current];
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let mut belt = self.belt.borrow_mut();
        let size = wgpu::BufferSize::new(size_of::<Params>() as u64).unwrap();
        belt.write_buffer(&mut encoder, &self.params, 0, size)
            .copy_from_slice(params.bytes());
        belt.finish_and_recall_on_submit(&encoder);
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_bind_group(0, compute, &[]);
            pass.set_pipeline(&self.update);
            pass.dispatch_workgroups(groups(params.count as usize), 1, 1);
            pass.set_pipeline(&self.relax);
            pass.dispatch_workgroups(groups(SLOTS * COLS), 1, 1);
        }
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_bind_group(0, draw, &[]);
            pass.set_pipeline(&self.accumulation);
            pass.draw(0..4, 0..SLOTS as u32);
            pass.set_pipeline(&self.flakes);
            pass.draw(0..4, 0..params.count);
        }
        let index = self.queue.submit([encoder.finish()]);
        let waited = Instant::now();
        wait(&self.device, index);
        waited.elapsed().as_secs_f64() * 1e3
    }

    fn view(&self, target: &Texture) -> wgpu::TextureView {
        let key = Retained::as_ptr(target) as *const u8 as usize;
        if let Some((_, view)) = self.targets.borrow().iter().find(|(k, _)| *k == key) {
            return view.clone();
        }
        let (width, height) = (target.width() as u32, target.height() as u32);
        let hal = unsafe {
            wgpu::hal::metal::Device::texture_from_raw(
                target.clone(),
                wgpu::TextureFormat::Bgra8UnormSrgb,
                MTLTextureType::Type2D,
                1,
                1,
                wgpu::hal::CopyExtent {
                    width,
                    height,
                    depth: 1,
                },
                None,
            )
        };
        let texture = unsafe {
            self.device.create_texture_from_hal::<Metal>(
                hal,
                &wgpu::TextureDescriptor {
                    label: None,
                    size: wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Bgra8UnormSrgb,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                    view_formats: &[],
                    texture_binding_view_dimension: None,
                },
                wgpu::wgt::TextureUses::UNINITIALIZED,
                false,
            )
        };
        let view = texture.create_view(&Default::default());
        self.targets.borrow_mut().push((key, view.clone()));
        view
    }
}

fn groups(threads: usize) -> u32 {
    threads.div_ceil(WORKGROUP) as u32
}

/// wgpu has no "scheduled" notification; waiting for completion is the closest safe point before
/// the compositor may read the surface.
fn wait(device: &wgpu::Device, index: Option<wgpu::SubmissionIndex>) {
    device
        .poll(wgpu::PollType::Wait {
            submission_index: index,
            timeout: None,
        })
        .expect("wgpu poll");
}
