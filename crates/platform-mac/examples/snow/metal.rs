//! Direct Metal path: naga translates the WGSL to MSL at startup.

use std::cell::RefCell;
use std::ffi::c_void;
use std::ptr::NonNull;
use std::time::Instant;

use naga::back::msl;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_foundation::NSString;
use objc2_metal::{
    MTLBlendFactor, MTLBuffer, MTLClearColor, MTLCommandBuffer, MTLCommandEncoder, MTLCommandQueue,
    MTLComputeCommandEncoder, MTLComputePipelineState, MTLDevice, MTLLibrary, MTLLoadAction,
    MTLPixelFormat, MTLPrimitiveType, MTLRenderCommandEncoder, MTLRenderPassDescriptor,
    MTLRenderPipelineDescriptor, MTLRenderPipelineState, MTLResourceOptions, MTLSize,
    MTLStoreAction,
};

use super::{
    COLS, HEIGHT_BYTES, MAX_PARTICLES, PARTICLE_BYTES, Params, SLOTS, SOURCE, Texture, WORKGROUP,
};

type Buffer = Retained<ProtocolObject<dyn MTLBuffer>>;
type Compute = Retained<ProtocolObject<dyn MTLComputePipelineState>>;
type Render = Retained<ProtocolObject<dyn MTLRenderPipelineState>>;
type Commands = Retained<ProtocolObject<dyn MTLCommandBuffer>>;

pub struct Scene {
    update: Compute,
    relax: Compute,
    accumulation: Render,
    flakes: Render,
    particles: Buffer,
    heights: [Buffer; 2],
    last: RefCell<Option<Commands>>,
    pub gpu_ms: RefCell<Vec<f64>>,
}

impl Scene {
    pub fn new(
        device: &ProtocolObject<dyn MTLDevice>,
        queue: &ProtocolObject<dyn MTLCommandQueue>,
        params: &Params,
    ) -> Self {
        let (source, names) = translate();
        let library = device
            .newLibraryWithSource_options_error(&NSString::from_str(&source), None)
            .expect("MSL library");
        let function = |name: &str| {
            let msl_name = &names.iter().find(|(wgsl, _)| wgsl == name).expect(name).1;
            library
                .newFunctionWithName(&NSString::from_str(msl_name))
                .expect(name)
        };
        let compute = |name: &str| {
            device
                .newComputePipelineStateWithFunction_error(&function(name))
                .expect(name)
        };
        let render = |vertex: &str, fragment: &str| {
            let desc = MTLRenderPipelineDescriptor::new();
            desc.setVertexFunction(Some(&function(vertex)));
            desc.setFragmentFunction(Some(&function(fragment)));
            let color = unsafe { desc.colorAttachments().objectAtIndexedSubscript(0) };
            color.setPixelFormat(MTLPixelFormat::BGRA8Unorm_sRGB);
            color.setBlendingEnabled(true);
            color.setSourceRGBBlendFactor(MTLBlendFactor::One);
            color.setSourceAlphaBlendFactor(MTLBlendFactor::One);
            color.setDestinationRGBBlendFactor(MTLBlendFactor::OneMinusSourceAlpha);
            color.setDestinationAlphaBlendFactor(MTLBlendFactor::OneMinusSourceAlpha);
            device
                .newRenderPipelineStateWithDescriptor_error(&desc)
                .expect(fragment)
        };
        let buffer = |len: usize| {
            device
                .newBufferWithLength_options(len, MTLResourceOptions::StorageModePrivate)
                .expect("buffer")
        };
        let scene = Self {
            update: compute("update"),
            relax: compute("relax"),
            accumulation: render("snow_vs", "snow_fs"),
            flakes: render("flake_vs", "flake_fs"),
            particles: buffer(MAX_PARTICLES * PARTICLE_BYTES),
            heights: [buffer(HEIGHT_BYTES), buffer(HEIGHT_BYTES)],
            last: RefCell::default(),
            gpu_ms: RefCell::default(),
        };
        let commands = queue.commandBuffer().expect("command buffer");
        let enc = commands.computeCommandEncoder().expect("compute encoder");
        scene.bind_compute(&enc, params, 0);
        dispatch(&enc, &compute("init"), MAX_PARTICLES.max(SLOTS * COLS));
        enc.endEncoding();
        commands.commit();
        commands.waitUntilCompleted();
        scene
    }

    pub fn render(
        &self,
        queue: &ProtocolObject<dyn MTLCommandQueue>,
        target: &Texture,
        params: &Params,
        current: usize,
    ) -> f64 {
        if let Some(last) = self.last.borrow_mut().take() {
            let ms = (last.GPUEndTime() - last.GPUStartTime()) * 1e3;
            if ms > 0.0 {
                self.gpu_ms.borrow_mut().push(ms);
            }
        }
        let commands = queue.commandBuffer().expect("command buffer");
        let enc = commands.computeCommandEncoder().expect("compute encoder");
        self.bind_compute(&enc, params, current);
        dispatch(&enc, &self.update, params.count as usize);
        dispatch(&enc, &self.relax, SLOTS * COLS);
        enc.endEncoding();

        let pass = MTLRenderPassDescriptor::renderPassDescriptor();
        let color = unsafe { pass.colorAttachments().objectAtIndexedSubscript(0) };
        color.setTexture(Some(target));
        color.setLoadAction(MTLLoadAction::Clear);
        color.setStoreAction(MTLStoreAction::Store);
        color.setClearColor(MTLClearColor {
            red: 0.0,
            green: 0.0,
            blue: 0.0,
            alpha: 0.0,
        });
        let enc = commands
            .renderCommandEncoderWithDescriptor(&pass)
            .expect("render encoder");
        let bytes = NonNull::from(params).cast::<c_void>();
        unsafe {
            enc.setVertexBytes_length_atIndex(bytes, size_of::<Params>(), 0);
            enc.setFragmentBytes_length_atIndex(bytes, size_of::<Params>(), 0);
            enc.setVertexBuffer_offset_atIndex(Some(&self.particles), 0, 4);
            enc.setFragmentBuffer_offset_atIndex(Some(&self.heights[1 - current]), 0, 5);
        }
        enc.setRenderPipelineState(&self.accumulation);
        unsafe {
            enc.drawPrimitives_vertexStart_vertexCount_instanceCount(
                MTLPrimitiveType::TriangleStrip,
                0,
                4,
                SLOTS,
            )
        };
        enc.setRenderPipelineState(&self.flakes);
        unsafe {
            enc.drawPrimitives_vertexStart_vertexCount_instanceCount(
                MTLPrimitiveType::TriangleStrip,
                0,
                4,
                params.count as usize,
            )
        };
        enc.endEncoding();
        commands.commit();
        // The compositor must not read the surface before its GPU work is queued.
        let waited = Instant::now();
        commands.waitUntilScheduled();
        *self.last.borrow_mut() = Some(commands);
        waited.elapsed().as_secs_f64() * 1e3
    }

    fn bind_compute(
        &self,
        enc: &ProtocolObject<dyn MTLComputeCommandEncoder>,
        params: &Params,
        current: usize,
    ) {
        unsafe {
            enc.setBytes_length_atIndex(
                NonNull::from(params).cast::<c_void>(),
                size_of::<Params>(),
                0,
            );
            enc.setBuffer_offset_atIndex(Some(&self.particles), 0, 1);
            enc.setBuffer_offset_atIndex(Some(&self.heights[current]), 0, 2);
            enc.setBuffer_offset_atIndex(Some(&self.heights[1 - current]), 0, 3);
        }
    }
}

fn dispatch(
    enc: &ProtocolObject<dyn MTLComputeCommandEncoder>,
    pipeline: &ProtocolObject<dyn MTLComputePipelineState>,
    threads: usize,
) {
    enc.setComputePipelineState(pipeline);
    let size = |width| MTLSize {
        width,
        height: 1,
        depth: 1,
    };
    enc.dispatchThreadgroups_threadsPerThreadgroup(
        size(threads.div_ceil(WORKGROUP)),
        size(WORKGROUP),
    );
}

/// WGSL to MSL. Every binding `n` of group 0 becomes buffer slot `n` in each stage. Returns the MSL
/// source and (WGSL name, MSL name) per entry point.
fn translate() -> (String, Vec<(String, String)>) {
    let module = naga::front::wgsl::parse_str(SOURCE).expect("WGSL");
    let info = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    )
    .validate(&module)
    .expect("valid WGSL");
    let resources: msl::BindingMap = (0..6)
        .map(|binding| {
            let target = msl::BindTarget {
                buffer: Some(binding as u8),
                mutable: true,
                ..Default::default()
            };
            (naga::ResourceBinding { group: 0, binding }, target)
        })
        .collect();
    let options = msl::Options {
        lang_version: (2, 4),
        per_entry_point_map: module
            .entry_points
            .iter()
            .map(|e| {
                let map = msl::EntryPointResources {
                    resources: resources.clone(),
                    ..Default::default()
                };
                (e.name.clone(), map)
            })
            .collect(),
        fake_missing_bindings: false,
        ..Default::default()
    };
    let (source, translated) =
        msl::write_string(&module, &info, &options, &msl::PipelineOptions::default()).expect("MSL");
    let names = module
        .entry_points
        .iter()
        .zip(translated.entry_point_names)
        .map(|(e, name)| (e.name.clone(), name.expect("entry point")))
        .collect();
    (source, names)
}
