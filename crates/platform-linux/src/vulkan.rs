//! Vulkan through `ash`: one device and queue, buffers and images, pipelines built from the
//! SPIR-V table, and work submitted and waited on.

use std::ffi::{CStr, CString};
use std::ops::Range;

use ash::{ext, khr, vk};
use wayland_client::Connection;

use crate::shaders::{self, Binding, Kind, Stage};

pub type Result<T> = std::result::Result<T, String>;

/// How the error starts that says the GPU has stopped working on what it was given. Nothing it was
/// given may be let go of then, as that waits for it too.
pub const STUCK: &str = "the GPU doesn't finish";
/// What it gets for one picture. A driver that resets it has done so by then. A software one gets
/// all the time it takes: it builds a shader when it first draws with it.
const LIMIT: u64 = 30_000_000_000;

/// How the error starts that says there was no memory, which another program may give back.
pub const SHORT: &str = "there is no memory left";

pub fn check<T>(what: &str, result: std::result::Result<T, vk::Result>) -> Result<T> {
    result.map_err(|e| failed(what, e))
}

pub fn failed(what: &str, e: vk::Result) -> String {
    match e {
        vk::Result::ERROR_OUT_OF_HOST_MEMORY | vk::Result::ERROR_OUT_OF_DEVICE_MEMORY => {
            format!("{SHORT}: {what}")
        }
        e => format!("{what}: {e}"),
    }
}

pub struct Gpu {
    // Kept so the loader stays mapped while `instance` uses it.
    _entry: ash::Entry,
    instance: ash::Instance,
    physical: vk::PhysicalDevice,
    anisotropy: bool,
    /// Whether the CPU draws, for want of a graphics card.
    pub software: bool,
    /// How long one picture may take, in nanoseconds.
    limit: u64,
    memory: vk::PhysicalDeviceMemoryProperties,
    pub name: String,
    pub device: ash::Device,
    pub queue: vk::Queue,
    /// When it can show pictures itself; without, they are read back and copied.
    pub presenter: Option<Presenter>,
    commands: vk::CommandPool,
}

pub struct Buffer {
    pub buffer: vk::Buffer,
    memory: vk::DeviceMemory,
    /// Null for a buffer only the GPU sees.
    mapped: *mut u8,
    pub size: usize,
}

pub struct Image {
    pub image: vk::Image,
    memory: vk::DeviceMemory,
    pub view: vk::ImageView,
}

pub struct Pipeline {
    pub pipeline: vk::Pipeline,
    pub layout: vk::PipelineLayout,
    pub bind_point: vk::PipelineBindPoint,
    sets: Vec<vk::DescriptorSetLayout>,
    /// Each binding by its group, with the stages that use it.
    bindings: Vec<(Binding, vk::ShaderStageFlags)>,
}

pub struct Graphics<'a> {
    pub vs: &'a str,
    pub fs: Option<&'a str>,
    pub topology: vk::PrimitiveTopology,
    pub samples: vk::SampleCountFlags,
    pub cull: vk::CullModeFlags,
    pub nearer: bool,
    /// None for a pass without depth, otherwise whether the test also writes it.
    pub depth: Option<bool>,
    pub colour: vk::ColorComponentFlags,
    pub blend: bool,
    pub source: vk::BlendFactor,
}

/// What a binding is bound to.
#[derive(Clone, Copy)]
pub enum Resource {
    Buffer(vk::Buffer),
    Image(vk::ImageView),
    Sampler(vk::Sampler),
}

/// Shows pictures on the compositor's surfaces.
pub struct Presenter {
    /// Drivers use it for as long as the instance lives.
    connection: Connection,
    pub wayland: khr::wayland_surface::Instance,
    pub surfaces: khr::surface::Instance,
    pub chains: khr::swapchain::Device,
    pub physical: vk::PhysicalDevice,
    pub family: u32,
}

impl Presenter {
    pub fn display(&self) -> *mut vk::wl_display {
        self.connection.backend().display_ptr().cast()
    }
}

/// The first queue family of `physical` that draws and computes.
fn family(instance: &ash::Instance, physical: vk::PhysicalDevice) -> Option<u32> {
    // SAFETY: `physical` came from this instance.
    let families = unsafe { instance.get_physical_device_queue_family_properties(physical) };
    let wanted = vk::QueueFlags::GRAPHICS | vk::QueueFlags::COMPUTE;
    let found = families
        .iter()
        .position(|f| f.queue_flags.contains(wanted))?;
    Some(found as u32)
}

/// Whether `physical` is the card with the device number `card`, or draws for it.
fn is_card(instance: &ash::Instance, physical: vk::PhysicalDevice, card: u64) -> bool {
    // SAFETY: `physical` came from this instance, and what it is asked for outlives the calls.
    unsafe {
        let offered = instance.enumerate_device_extension_properties(physical);
        if !offered.is_ok_and(|o| offers(&o, &[ext::physical_device_drm::NAME])) {
            return false;
        }
        let mut drm = vk::PhysicalDeviceDrmPropertiesEXT::default();
        let mut properties = vk::PhysicalDeviceProperties2::default().push_next(&mut drm);
        instance.get_physical_device_properties2(physical, &mut properties);
        let is = |has, major: i64, minor: i64| {
            has == vk::TRUE && libc::makedev(major as u32, minor as u32) == card
        };
        is(drm.has_primary, drm.primary_major, drm.primary_minor)
            || is(drm.has_render, drm.render_major, drm.render_minor)
    }
}

/// Whether the shaders run on a device like this. Vulkan promises less than some of them need.
fn suffices(properties: &vk::PhysicalDeviceProperties) -> bool {
    let limits = &properties.limits;
    properties.api_version >= vk::API_VERSION_1_1
        && limits.max_per_stage_descriptor_storage_buffers >= shaders::STORAGE_BUFFERS
        && limits.max_compute_work_group_size[0] >= shaders::WORKGROUP
        && limits.max_compute_work_group_invocations >= shaders::WORKGROUP
}

/// The better a device, the lower. A software one comes last, and one that can't show its pictures
/// itself before it. The compositor's own card is awake anyway and surely takes its own pictures,
/// which another one's may not be; else the one that needs the least power is best.
fn rank(kind: vk::PhysicalDeviceType, presents: bool, home: bool) -> impl Ord {
    let software = kind == vk::PhysicalDeviceType::CPU;
    let power = match kind {
        vk::PhysicalDeviceType::INTEGRATED_GPU => 0,
        vk::PhysicalDeviceType::DISCRETE_GPU => 1,
        _ => 2,
    };
    (software, !presents, !home, power)
}

/// Whether `named` are all among what is `offered`.
fn offers(offered: &[vk::ExtensionProperties], named: &[&CStr]) -> bool {
    named.iter().all(|name| {
        offered
            .iter()
            .any(|e| e.extension_name_as_c_str() == Ok(name))
    })
}

impl Gpu {
    /// The best device that opens. With a `connection`, it gets a `presenter` if it can show its
    /// pictures there itself. `card` is the device number of the one the compositor draws with.
    pub fn new(connection: Option<&Connection>, card: Option<u64>) -> Result<Self> {
        // SAFETY: the system's Vulkan loader is sound to load, and `Gpu` keeps it loaded. Doing it
        // at run time gives a machine without one an error instead of a program that won't start.
        let entry = unsafe { ash::Entry::load() }.map_err(|e| format!("Vulkan: {e}"))?;
        let app = vk::ApplicationInfo::default()
            .application_name(c"Mistle")
            .api_version(vk::API_VERSION_1_1);
        let windows = [khr::surface::NAME, khr::wayland_surface::NAME];
        // SAFETY: `entry` is loaded.
        let offered = unsafe { entry.enumerate_instance_extension_properties(None) };
        let offered = offered.unwrap_or_default();
        let connection = connection.filter(|_| offers(&offered, &windows));
        let wide = offers(&offered, &[ext::swapchain_colorspace::NAME]);
        let mut names = Vec::new();
        if connection.is_some() {
            names.extend(windows);
            // Lets us say ourselves what colours a surface has.
            names.extend(wide.then_some(ext::swapchain_colorspace::NAME));
        }
        let names: Vec<_> = names.into_iter().map(CStr::as_ptr).collect();
        // SAFETY: the create info and all it points to outlive the call.
        let instance = check("create a Vulkan instance", unsafe {
            entry.create_instance(
                &vk::InstanceCreateInfo::default()
                    .application_info(&app)
                    .enabled_extension_names(&names),
                None,
            )
        })?;
        let wayland = khr::wayland_surface::Instance::new(&entry, &instance);
        let presents = |physical, family| {
            connection.is_some_and(|c| {
                let display = c.backend().display_ptr().cast();
                // SAFETY: `physical` came from this instance, which has the extension, and the
                // display is live.
                unsafe {
                    instance
                        .enumerate_device_extension_properties(physical)
                        .is_ok_and(|o| offers(&o, &[khr::swapchain::NAME]))
                        && wayland.get_physical_device_wayland_presentation_support(
                            physical,
                            family,
                            &mut *display,
                        )
                }
            })
        };
        // SAFETY: `instance` is valid.
        let devices = check("list GPUs", unsafe {
            instance.enumerate_physical_devices()
        })?;
        let mut candidates: Vec<_> = devices
            .iter()
            .filter_map(|&physical| {
                let family = family(&instance, physical)?;
                // SAFETY: `physical` came from this instance.
                let properties = unsafe { instance.get_physical_device_properties(physical) };
                suffices(&properties).then(|| {
                    let presents = presents(physical, family);
                    let home = card.is_some_and(|card| is_card(&instance, physical, card));
                    (physical, family, properties, presents, home)
                })
            })
            .collect();
        candidates.sort_by_key(|&(_, _, p, presents, home)| rank(p.device_type, presents, home));
        let mut why = "no GPU that draws and computes".to_owned();
        let opened = candidates
            .into_iter()
            .find_map(|(physical, family, p, presents, _)| {
                let queues = [vk::DeviceQueueCreateInfo::default()
                    .queue_family_index(family)
                    .queue_priorities(&[1.0])];
                let names = [khr::swapchain::NAME.as_ptr()];
                let names = if presents { &names[..] } else { &[] };
                // SAFETY: `physical` came from this instance.
                let available = unsafe { instance.get_physical_device_features(physical) };
                let anisotropy = available.sampler_anisotropy == vk::TRUE;
                let features = vk::PhysicalDeviceFeatures::default().sampler_anisotropy(anisotropy);
                // SAFETY: the create info outlives the call; `physical` belongs to `instance`.
                let device = check("open the GPU", unsafe {
                    instance.create_device(
                        physical,
                        &vk::DeviceCreateInfo::default()
                            .enabled_features(&features)
                            .queue_create_infos(&queues)
                            .enabled_extension_names(names),
                        None,
                    )
                });
                let device = device.map_err(|e| why = e).ok()?;
                Some((physical, family, p, presents, device, anisotropy))
            });
        let Some((physical, family, properties, presents, device, anisotropy)) = opened else {
            // SAFETY: nothing made from `instance` is left.
            unsafe { instance.destroy_instance(None) };
            return Err(why);
        };
        let name = properties.device_name_as_c_str().map_or_else(
            |_| "unnamed GPU".into(),
            |n| n.to_string_lossy().into_owned(),
        );
        // SAFETY: the device was made with one queue in `family`.
        let queue = unsafe { device.get_device_queue(family, 0) };
        // SAFETY: as above.
        let memory = unsafe { instance.get_physical_device_memory_properties(physical) };
        let commands = check("make a command pool", unsafe {
            device.create_command_pool(
                &vk::CommandPoolCreateInfo::default()
                    .queue_family_index(family)
                    .flags(vk::CommandPoolCreateFlags::TRANSIENT),
                None,
            )
        })?;
        let presenter = connection.filter(|_| presents).map(|connection| Presenter {
            connection: connection.clone(),
            surfaces: khr::surface::Instance::new(&entry, &instance),
            chains: khr::swapchain::Device::new(&instance, &device),
            wayland,
            physical,
            family,
        });
        let software = properties.device_type == vk::PhysicalDeviceType::CPU;
        Ok(Self {
            _entry: entry,
            instance,
            physical,
            anisotropy,
            software,
            limit: if software { u64::MAX } else { LIMIT },
            memory,
            name,
            device,
            queue,
            presenter,
            commands,
        })
    }

    /// Room for the descriptor sets of `users` pipelines' worth of bindings.
    pub fn descriptor_pool(&self, users: u32) -> Result<vk::DescriptorPool> {
        let sizes = [
            vk::DescriptorType::UNIFORM_BUFFER,
            vk::DescriptorType::STORAGE_BUFFER,
            vk::DescriptorType::SAMPLED_IMAGE,
            vk::DescriptorType::STORAGE_IMAGE,
            vk::DescriptorType::SAMPLER,
        ]
        .map(|ty| {
            vk::DescriptorPoolSize::default()
                .ty(ty)
                .descriptor_count(8 * users)
        });
        // SAFETY: the create info outlives the call.
        check("make a descriptor pool", unsafe {
            self.device.create_descriptor_pool(
                &vk::DescriptorPoolCreateInfo::default()
                    .max_sets(2 * users)
                    .pool_sizes(&sizes),
                None,
            )
        })
    }

    fn memory_type(&self, bits: u32, wanted: vk::MemoryPropertyFlags) -> Result<u32> {
        (0..self.memory.memory_type_count)
            .find(|&i| {
                bits & (1 << i) != 0
                    && self.memory.memory_types[i as usize]
                        .property_flags
                        .contains(wanted)
            })
            .ok_or_else(|| format!("no GPU memory that is {wanted:?}"))
    }

    fn allocate(
        &self,
        needs: vk::MemoryRequirements,
        wanted: vk::MemoryPropertyFlags,
    ) -> Result<vk::DeviceMemory> {
        let info = vk::MemoryAllocateInfo::default()
            .allocation_size(needs.size)
            .memory_type_index(self.memory_type(needs.memory_type_bits, wanted)?);
        // SAFETY: the allocate info outlives the call.
        check("allocate GPU memory", unsafe {
            self.device.allocate_memory(&info, None)
        })
    }

    fn unmapped(
        &self,
        size: usize,
        usage: vk::BufferUsageFlags,
        wanted: vk::MemoryPropertyFlags,
    ) -> Result<Buffer> {
        let info = vk::BufferCreateInfo::default()
            .size(size as u64)
            .usage(usage)
            .sharing_mode(vk::SharingMode::EXCLUSIVE);
        // SAFETY: the create info outlives the call.
        let buffer = check("make a buffer", unsafe {
            self.device.create_buffer(&info, None)
        })?;
        // SAFETY: `buffer` was made by this device.
        let needs = unsafe { self.device.get_buffer_memory_requirements(buffer) };
        let memory = self.allocate(needs, wanted).inspect_err(|_| {
            // SAFETY: nothing uses `buffer` yet. The caller may ask again for other memory.
            unsafe { self.device.destroy_buffer(buffer, None) };
        })?;
        // SAFETY: `memory` is fresh and fits what `buffer` needs.
        check("bind a buffer", unsafe {
            self.device.bind_buffer_memory(buffer, memory, 0)
        })?;
        Ok(Buffer {
            buffer,
            memory,
            mapped: std::ptr::null_mut(),
            size,
        })
    }

    /// A buffer only the GPU sees, with nothing in it yet.
    pub fn private_buffer(&self, size: usize, usage: vk::BufferUsageFlags) -> Result<Buffer> {
        self.unmapped(size, usage, vk::MemoryPropertyFlags::DEVICE_LOCAL)
    }

    /// A buffer in memory both sides see, mapped for its whole life and zeroed.
    pub fn buffer(&self, size: usize, usage: vk::BufferUsageFlags) -> Result<Buffer> {
        self.mapped(size, usage, vk::MemoryPropertyFlags::empty())
    }

    /// Like `buffer`, in memory the CPU reads quickly if there is any.
    pub fn readback_buffer(&self, size: usize) -> Result<Buffer> {
        let usage = vk::BufferUsageFlags::TRANSFER_DST;
        self.mapped(size, usage, vk::MemoryPropertyFlags::HOST_CACHED)
            .or_else(|_| self.buffer(size, usage))
    }

    fn mapped(
        &self,
        size: usize,
        usage: vk::BufferUsageFlags,
        also: vk::MemoryPropertyFlags,
    ) -> Result<Buffer> {
        let shared = vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT;
        let mut buffer = self.unmapped(size, usage, shared | also)?;
        // SAFETY: the memory is host visible, unmapped and at least `size` long; nothing else
        // uses it yet.
        unsafe {
            buffer.mapped = check(
                "map a buffer",
                self.device.map_memory(
                    buffer.memory,
                    0,
                    vk::WHOLE_SIZE,
                    vk::MemoryMapFlags::empty(),
                ),
            )?
            .cast::<u8>();
            std::ptr::write_bytes(buffer.mapped, 0, size);
        }
        Ok(buffer)
    }

    pub fn write(&self, buffer: &Buffer, offset: usize, bytes: &[u8]) {
        assert!(
            !buffer.mapped.is_null() && offset + bytes.len() <= buffer.size,
            "write past a buffer's end"
        );
        // SAFETY: the range is inside the mapping, which is coherent; the GPU is idle on it while
        // the caller waits for submissions to finish.
        unsafe {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), buffer.mapped.add(offset), bytes.len());
        }
    }

    /// What the GPU last wrote there.
    pub fn read<'a>(&self, buffer: &'a Buffer) -> &'a [u8] {
        assert!(!buffer.mapped.is_null(), "read a buffer only the GPU sees");
        // SAFETY: the mapping covers `size` bytes; `run` waited for the GPU, and nothing submits
        // more work for a buffer while it is borrowed.
        unsafe { std::slice::from_raw_parts(buffer.mapped, buffer.size) }
    }

    /// A device-local 2D image, an array when `layers` is above one.
    pub fn image(
        &self,
        size: [u32; 2],
        layers: u32,
        levels: u32,
        format: vk::Format,
        usage: vk::ImageUsageFlags,
    ) -> Result<Image> {
        self.image_with_samples(
            size,
            layers,
            levels,
            format,
            usage,
            vk::SampleCountFlags::TYPE_1,
        )
    }

    pub fn require_image(
        &self,
        format: vk::Format,
        usage: vk::ImageUsageFlags,
        samples: vk::SampleCountFlags,
    ) -> Result<()> {
        // SAFETY: the physical device belongs to this instance.
        let properties = unsafe {
            self.instance.get_physical_device_image_format_properties(
                self.physical,
                format,
                vk::ImageType::TYPE_2D,
                vk::ImageTiling::OPTIMAL,
                usage,
                vk::ImageCreateFlags::empty(),
            )
        };
        if properties.is_ok_and(|p| p.sample_counts.contains(samples)) {
            Ok(())
        } else {
            Err(format!(
                "{} cannot draw Kiri with {format:?}, {usage:?}, {samples:?} samples",
                self.name
            ))
        }
    }

    pub fn image_with_samples(
        &self,
        [width, height]: [u32; 2],
        layers: u32,
        levels: u32,
        format: vk::Format,
        usage: vk::ImageUsageFlags,
        samples: vk::SampleCountFlags,
    ) -> Result<Image> {
        let info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(format)
            .extent(vk::Extent3D {
                width,
                height,
                depth: 1,
            })
            .mip_levels(levels)
            .array_layers(layers)
            .samples(samples)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(usage)
            .initial_layout(vk::ImageLayout::UNDEFINED);
        // SAFETY: the create infos outlive their calls and every handle comes from this device.
        unsafe {
            let image = check("make an image", self.device.create_image(&info, None))?;
            let needs = self.device.get_image_memory_requirements(image);
            let memory = self.allocate(needs, vk::MemoryPropertyFlags::DEVICE_LOCAL)?;
            check(
                "bind an image",
                self.device.bind_image_memory(image, memory, 0),
            )?;
            Ok(Image {
                image,
                memory,
                view: self.view(image, format, layers, levels)?,
            })
        }
    }

    /// All of an image, which is seen as an array when `layers` is above one.
    pub fn view(
        &self,
        image: vk::Image,
        format: vk::Format,
        layers: u32,
        levels: u32,
    ) -> Result<vk::ImageView> {
        let view_type = if layers > 1 {
            vk::ImageViewType::TYPE_2D_ARRAY
        } else {
            vk::ImageViewType::TYPE_2D
        };
        let mut range = colour_range(layers, 0..levels);
        if format == vk::Format::D32_SFLOAT {
            range.aspect_mask = vk::ImageAspectFlags::DEPTH;
        }
        let info = vk::ImageViewCreateInfo::default()
            .image(image)
            .view_type(view_type)
            .format(format)
            .subresource_range(range);
        // SAFETY: the create info outlives the call, and `image` belongs to this device.
        check("make an image view", unsafe {
            self.device.create_image_view(&info, None)
        })
    }

    pub fn linear_sampler(&self) -> Result<vk::Sampler> {
        self.sampler(false)
    }

    pub fn sampler(&self, anisotropic: bool) -> Result<vk::Sampler> {
        let info = vk::SamplerCreateInfo::default()
            .anisotropy_enable(anisotropic && self.anisotropy)
            .max_anisotropy(4.0)
            .mag_filter(vk::Filter::LINEAR)
            .min_filter(vk::Filter::LINEAR)
            .mipmap_mode(vk::SamplerMipmapMode::LINEAR)
            .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .max_lod(vk::LOD_CLAMP_NONE);
        // SAFETY: the create info outlives the call.
        check("make a sampler", unsafe {
            self.device.create_sampler(&info, None)
        })
    }

    fn module(&self, entry: &shaders::Entry) -> Result<vk::ShaderModule> {
        let words: Vec<u32> = entry
            .spirv
            .chunks_exact(4)
            .map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]]))
            .collect();
        // SAFETY: `words` is a SPIR-V module from the build script and outlives the call.
        check(entry.name, unsafe {
            self.device
                .create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&words), None)
        })
    }

    /// A pipeline without its pipeline yet: bindings for what `entries` use, and set layouts for
    /// their groups, numbered as in WGSL with empty sets for gaps.
    fn layout(
        &self,
        entries: &[&shaders::Entry],
        bind_point: vk::PipelineBindPoint,
    ) -> Result<Pipeline> {
        let mut bindings: Vec<(Binding, vk::ShaderStageFlags)> = Vec::new();
        for entry in entries {
            for &b in entry.bindings {
                match bindings
                    .iter_mut()
                    .find(|(o, _)| (o.group, o.binding) == (b.group, b.binding))
                {
                    Some((_, stages)) => *stages |= stage_flags(entry.stage),
                    None => bindings.push((b, stage_flags(entry.stage))),
                }
            }
        }
        let groups = bindings.iter().map(|(b, _)| b.group + 1).max().unwrap_or(0);
        let mut sets = Vec::new();
        for group in 0..groups {
            let listed: Vec<_> = bindings
                .iter()
                .filter(|(b, _)| b.group == group)
                .map(|&(b, stages)| {
                    vk::DescriptorSetLayoutBinding::default()
                        .binding(b.binding)
                        .descriptor_type(descriptor_type(b.kind))
                        .descriptor_count(1)
                        .stage_flags(stages)
                })
                .collect();
            // SAFETY: the create info outlives the call.
            sets.push(check("make a descriptor set layout", unsafe {
                self.device.create_descriptor_set_layout(
                    &vk::DescriptorSetLayoutCreateInfo::default().bindings(&listed),
                    None,
                )
            })?);
        }
        // SAFETY: as above.
        let layout = check("make a pipeline layout", unsafe {
            self.device.create_pipeline_layout(
                &vk::PipelineLayoutCreateInfo::default().set_layouts(&sets),
                None,
            )
        })?;
        Ok(Pipeline {
            pipeline: vk::Pipeline::null(),
            layout,
            bind_point,
            sets,
            bindings,
        })
    }

    pub fn compute(&self, name: &str) -> Result<Pipeline> {
        let entry = shaders::entry(name).ok_or_else(|| format!("no entry point {name}"))?;
        assert_eq!(entry.stage, Stage::Compute, "{name}");
        let mut made = self.layout(&[entry], vk::PipelineBindPoint::COMPUTE)?;
        let module = self.module(entry)?;
        let main = CString::new(name).expect("an entry point name");
        let info = vk::ComputePipelineCreateInfo::default()
            .stage(
                vk::PipelineShaderStageCreateInfo::default()
                    .stage(vk::ShaderStageFlags::COMPUTE)
                    .module(module)
                    .name(&main),
            )
            .layout(made.layout);
        // SAFETY: the create info, the module and the layout are valid for the call.
        let pipelines = unsafe {
            self.device
                .create_compute_pipelines(vk::PipelineCache::null(), &[info], None)
        };
        // SAFETY: the pipeline no longer needs the module once made.
        unsafe { self.device.destroy_shader_module(module, None) };
        made.pipeline = pipelines.map_err(|(_, e)| failed(name, e))?[0];
        Ok(made)
    }

    /// Triangle strips blended as premultiplied colour, into `pass`. `source` is how much of the
    /// colour is taken; all of it still covers what is behind.
    pub fn graphics(
        &self,
        vs: &str,
        fs: &str,
        pass: vk::RenderPass,
        source: vk::BlendFactor,
    ) -> Result<Pipeline> {
        self.render_pipeline(
            pass,
            &Graphics {
                vs,
                fs: Some(fs),
                topology: vk::PrimitiveTopology::TRIANGLE_STRIP,
                samples: vk::SampleCountFlags::TYPE_1,
                cull: vk::CullModeFlags::NONE,
                nearer: false,
                depth: None,
                colour: vk::ColorComponentFlags::RGBA,
                blend: true,
                source,
            },
        )
    }

    pub fn render_pipeline(&self, pass: vk::RenderPass, state: &Graphics<'_>) -> Result<Pipeline> {
        let names = std::iter::once(state.vs).chain(state.fs);
        let entries = names
            .map(|n| shaders::entry(n).ok_or_else(|| format!("no entry point {n}")))
            .collect::<Result<Vec<_>>>()?;
        let mut made = self.layout(&entries, vk::PipelineBindPoint::GRAPHICS)?;
        let modules = entries
            .iter()
            .map(|entry| self.module(entry))
            .collect::<Result<Vec<_>>>()?;
        let names: Vec<_> = entries
            .iter()
            .map(|e| CString::new(e.name).expect("an entry point name"))
            .collect();
        let stage_infos: Vec<_> = entries
            .iter()
            .enumerate()
            .map(|(i, entry)| {
                vk::PipelineShaderStageCreateInfo::default()
                    .stage(stage_flags(entry.stage))
                    .module(modules[i])
                    .name(&names[i])
            })
            .collect();
        let vertex_input = vk::PipelineVertexInputStateCreateInfo::default();
        let assembly = vk::PipelineInputAssemblyStateCreateInfo::default().topology(state.topology);
        let viewport = vk::PipelineViewportStateCreateInfo::default()
            .viewport_count(1)
            .scissor_count(1);
        let raster = vk::PipelineRasterizationStateCreateInfo::default()
            .polygon_mode(vk::PolygonMode::FILL)
            .front_face(vk::FrontFace::COUNTER_CLOCKWISE)
            .cull_mode(state.cull)
            .depth_bias_enable(state.nearer)
            .depth_bias_constant_factor(-1.0)
            .depth_bias_slope_factor(-1.0)
            .line_width(1.0);
        let multisample =
            vk::PipelineMultisampleStateCreateInfo::default().rasterization_samples(state.samples);
        let depth = vk::PipelineDepthStencilStateCreateInfo::default()
            .depth_test_enable(state.depth.is_some())
            .depth_write_enable(state.depth == Some(true))
            .depth_compare_op(vk::CompareOp::LESS_OR_EQUAL);
        let blend = [vk::PipelineColorBlendAttachmentState::default()
            .blend_enable(state.blend)
            .src_color_blend_factor(state.source)
            .dst_color_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
            .color_blend_op(vk::BlendOp::ADD)
            .src_alpha_blend_factor(state.source)
            .dst_alpha_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
            .alpha_blend_op(vk::BlendOp::ADD)
            .color_write_mask(state.colour)];
        let blend = if state.fs.is_some() { &blend[..] } else { &[] };
        let blending = vk::PipelineColorBlendStateCreateInfo::default().attachments(blend);
        let dynamic = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&[
            vk::DynamicState::VIEWPORT,
            vk::DynamicState::SCISSOR,
            vk::DynamicState::BLEND_CONSTANTS,
        ]);
        let info = vk::GraphicsPipelineCreateInfo::default()
            .stages(&stage_infos)
            .vertex_input_state(&vertex_input)
            .input_assembly_state(&assembly)
            .viewport_state(&viewport)
            .rasterization_state(&raster)
            .multisample_state(&multisample)
            .depth_stencil_state(&depth)
            .color_blend_state(&blending)
            .dynamic_state(&dynamic)
            .layout(made.layout)
            .render_pass(pass)
            .subpass(0);
        // SAFETY: every state the create info points to lives until the call returns.
        let pipelines = unsafe {
            self.device
                .create_graphics_pipelines(vk::PipelineCache::null(), &[info], None)
        };
        for module in modules {
            // SAFETY: the pipeline no longer needs its modules once made.
            unsafe { self.device.destroy_shader_module(module, None) };
        }
        made.pipeline = pipelines.map_err(|(_, e)| failed(state.vs, e))?[0];
        Ok(made)
    }

    /// One colour attachment of `format`, cleared to transparent and left in `layout`. It waits for
    /// compute that ran before it. A pipeline made for one of these fits all of the same format.
    pub fn render_pass(
        &self,
        format: vk::Format,
        layout: vk::ImageLayout,
    ) -> Result<vk::RenderPass> {
        let attachments = [vk::AttachmentDescription::default()
            .format(format)
            .samples(vk::SampleCountFlags::TYPE_1)
            .load_op(vk::AttachmentLoadOp::CLEAR)
            .store_op(vk::AttachmentStoreOp::STORE)
            .initial_layout(vk::ImageLayout::UNDEFINED)
            .final_layout(layout)];
        let colour = [vk::AttachmentReference::default()
            .attachment(0)
            .layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)];
        let subpasses = [vk::SubpassDescription::default()
            .pipeline_bind_point(vk::PipelineBindPoint::GRAPHICS)
            .color_attachments(&colour)];
        let shaders =
            vk::PipelineStageFlags::VERTEX_SHADER | vk::PipelineStageFlags::FRAGMENT_SHADER;
        let dependencies = [
            vk::SubpassDependency::default()
                .src_subpass(vk::SUBPASS_EXTERNAL)
                // A screen's image is free from this stage on.
                .src_stage_mask(vk::PipelineStageFlags::COMPUTE_SHADER | DRAWN_ON)
                .src_access_mask(vk::AccessFlags::SHADER_WRITE)
                .dst_subpass(0)
                .dst_stage_mask(shaders | DRAWN_ON)
                .dst_access_mask(
                    vk::AccessFlags::SHADER_READ
                        | vk::AccessFlags::COLOR_ATTACHMENT_READ
                        | vk::AccessFlags::COLOR_ATTACHMENT_WRITE,
                ),
            vk::SubpassDependency::default()
                .src_subpass(0)
                .src_stage_mask(DRAWN_ON)
                .src_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE)
                .dst_subpass(vk::SUBPASS_EXTERNAL)
                .dst_stage_mask(
                    vk::PipelineStageFlags::TRANSFER | vk::PipelineStageFlags::FRAGMENT_SHADER,
                )
                .dst_access_mask(vk::AccessFlags::TRANSFER_READ | vk::AccessFlags::SHADER_READ),
        ];
        let info = vk::RenderPassCreateInfo::default()
            .attachments(&attachments)
            .subpasses(&subpasses)
            .dependencies(&dependencies);
        // SAFETY: the create info outlives the call.
        check("make a render pass", unsafe {
            self.device.create_render_pass(&info, None)
        })
    }

    pub fn framebuffer(
        &self,
        pass: vk::RenderPass,
        view: vk::ImageView,
        size: [u32; 2],
    ) -> Result<vk::Framebuffer> {
        self.framebuffer_with(pass, &[view], size)
    }

    pub fn framebuffer_with(
        &self,
        pass: vk::RenderPass,
        views: &[vk::ImageView],
        [width, height]: [u32; 2],
    ) -> Result<vk::Framebuffer> {
        let info = vk::FramebufferCreateInfo::default()
            .render_pass(pass)
            .attachments(views)
            .width(width)
            .height(height)
            .layers(1);
        // SAFETY: the create info outlives the call.
        check("make a framebuffer", unsafe {
            self.device.create_framebuffer(&info, None)
        })
    }

    /// Descriptor sets for `pipeline` from `pool`, each binding taken from `resources` by group
    /// and binding.
    pub fn bind(
        &self,
        pool: vk::DescriptorPool,
        pipeline: &Pipeline,
        resources: &dyn Fn(Binding) -> Resource,
    ) -> Result<Vec<vk::DescriptorSet>> {
        let info = vk::DescriptorSetAllocateInfo::default()
            .descriptor_pool(pool)
            .set_layouts(&pipeline.sets);
        // SAFETY: the allocate info outlives the call.
        let sets = check("allocate descriptor sets", unsafe {
            self.device.allocate_descriptor_sets(&info)
        })?;
        let resolved: Vec<(Binding, Resource)> = pipeline
            .bindings
            .iter()
            .map(|&(b, _)| (b, resources(b)))
            .collect();
        let buffers: Vec<[vk::DescriptorBufferInfo; 1]> = resolved
            .iter()
            .map(|(_, r)| match *r {
                Resource::Buffer(buffer) => [vk::DescriptorBufferInfo::default()
                    .buffer(buffer)
                    .range(vk::WHOLE_SIZE)],
                _ => [vk::DescriptorBufferInfo::default()],
            })
            .collect();
        let images: Vec<[vk::DescriptorImageInfo; 1]> = resolved
            .iter()
            .map(|(b, r)| match *r {
                Resource::Image(view) => {
                    let layout = if b.kind == Kind::StorageImage {
                        vk::ImageLayout::GENERAL
                    } else {
                        vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL
                    };
                    [vk::DescriptorImageInfo::default()
                        .image_view(view)
                        .image_layout(layout)]
                }
                Resource::Sampler(sampler) => [vk::DescriptorImageInfo::default().sampler(sampler)],
                Resource::Buffer(_) => [vk::DescriptorImageInfo::default()],
            })
            .collect();
        let writes: Vec<_> = resolved
            .iter()
            .enumerate()
            .map(|(i, (b, r))| {
                let write = vk::WriteDescriptorSet::default()
                    .dst_set(sets[b.group as usize])
                    .dst_binding(b.binding)
                    .descriptor_type(descriptor_type(b.kind));
                match r {
                    Resource::Buffer(_) => write.buffer_info(&buffers[i]),
                    _ => write.image_info(&images[i]),
                }
            })
            .collect();
        // SAFETY: every write points into `buffers` or `images`, alive for the call.
        unsafe { self.device.update_descriptor_sets(&writes, &[]) };
        Ok(sets)
    }

    /// Records commands, submits them and waits until the GPU is done.
    pub fn run(&self, record: impl FnOnce(&ash::Device, vk::CommandBuffer)) -> Result<()> {
        self.run_between(None, record)
    }

    /// Like `run`; draws only after the first semaphore and signals the second one.
    pub fn run_between(
        &self,
        semaphores: Option<[vk::Semaphore; 2]>,
        record: impl FnOnce(&ash::Device, vk::CommandBuffer),
    ) -> Result<()> {
        let info = vk::CommandBufferAllocateInfo::default()
            .command_pool(self.commands)
            .level(vk::CommandBufferLevel::PRIMARY)
            .command_buffer_count(1);
        // SAFETY: the pool belongs to this device, which is only used from this thread here.
        unsafe {
            let buffer = check(
                "allocate commands",
                self.device.allocate_command_buffers(&info),
            )?[0];
            check(
                "begin commands",
                self.device.begin_command_buffer(
                    buffer,
                    &vk::CommandBufferBeginInfo::default()
                        .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
                ),
            )?;
            record(&self.device, buffer);
            check("end commands", self.device.end_command_buffer(buffer))?;
            let fence = check(
                "make a fence",
                self.device
                    .create_fence(&vk::FenceCreateInfo::default(), None),
            )?;
            let buffers = [buffer];
            let [free, drawn] = semaphores.unwrap_or_default().map(|s| [s]);
            let mut submit = [vk::SubmitInfo::default().command_buffers(&buffers)];
            if semaphores.is_some() {
                submit[0] = submit[0]
                    .wait_semaphores(&free)
                    .wait_dst_stage_mask(&[DRAWN_ON])
                    .signal_semaphores(&drawn);
            }
            let done = check(
                "submit",
                self.device.queue_submit(self.queue, &submit, fence),
            )
            .and_then(|()| {
                match self.device.wait_for_fences(&[fence], true, self.limit) {
                    Err(vk::Result::TIMEOUT) => Err(STUCK.to_owned()),
                    waited => check("wait for the GPU", waited),
                }
            });
            if done.as_ref().is_err_and(|e| e == STUCK) {
                return done;
            }
            self.device.destroy_fence(fence, None);
            self.device.free_command_buffers(self.commands, &buffers);
            done
        }
    }
}

impl Drop for Gpu {
    fn drop(&mut self) {
        // SAFETY: the device is idle once `device_wait_idle` returns; objects made from it are
        // the caller's to destroy first.
        unsafe {
            let _ = self.device.device_wait_idle();
            self.device.destroy_command_pool(self.commands, None);
            self.device.destroy_device(None);
            self.instance.destroy_instance(None);
        }
    }
}

impl Gpu {
    pub fn destroy_buffer(&self, buffer: &Buffer) {
        // SAFETY: the caller waited for the GPU to finish with `buffer`.
        unsafe {
            self.device.destroy_buffer(buffer.buffer, None);
            self.device.free_memory(buffer.memory, None);
        }
    }

    pub fn destroy_image(&self, image: &Image) {
        // SAFETY: as above.
        unsafe {
            self.device.destroy_image_view(image.view, None);
            self.device.destroy_image(image.image, None);
            self.device.free_memory(image.memory, None);
        }
    }

    pub fn destroy_pipeline(&self, pipeline: &Pipeline) {
        // SAFETY: as above.
        unsafe {
            self.device.destroy_pipeline(pipeline.pipeline, None);
            self.device.destroy_pipeline_layout(pipeline.layout, None);
            for &set in &pipeline.sets {
                self.device.destroy_descriptor_set_layout(set, None);
            }
        }
    }
}

pub fn extent([width, height]: [u32; 2]) -> vk::Extent2D {
    vk::Extent2D { width, height }
}

pub fn colour_range(layers: u32, levels: Range<u32>) -> vk::ImageSubresourceRange {
    vk::ImageSubresourceRange::default()
        .aspect_mask(vk::ImageAspectFlags::COLOR)
        .base_mip_level(levels.start)
        .level_count(levels.end - levels.start)
        .layer_count(layers)
}

fn stage_flags(stage: Stage) -> vk::ShaderStageFlags {
    match stage {
        Stage::Vertex => vk::ShaderStageFlags::VERTEX,
        Stage::Fragment => vk::ShaderStageFlags::FRAGMENT,
        Stage::Compute => vk::ShaderStageFlags::COMPUTE,
    }
}

fn descriptor_type(kind: Kind) -> vk::DescriptorType {
    match kind {
        Kind::Uniform => vk::DescriptorType::UNIFORM_BUFFER,
        Kind::Storage | Kind::ReadOnlyStorage => vk::DescriptorType::STORAGE_BUFFER,
        Kind::SampledImage => vk::DescriptorType::SAMPLED_IMAGE,
        Kind::StorageImage => vk::DescriptorType::STORAGE_IMAGE,
        Kind::Sampler => vk::DescriptorType::SAMPLER,
    }
}

/// Where a pass touches its attachment, from clearing it on.
const DRAWN_ON: vk::PipelineStageFlags = vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT;

const COMPUTE: (vk::PipelineStageFlags, vk::AccessFlags) = (
    vk::PipelineStageFlags::COMPUTE_SHADER,
    vk::AccessFlags::from_raw(
        vk::AccessFlags::SHADER_READ.as_raw() | vk::AccessFlags::SHADER_WRITE.as_raw(),
    ),
);
const COPY: (vk::PipelineStageFlags, vk::AccessFlags) = (
    vk::PipelineStageFlags::TRANSFER,
    vk::AccessFlags::from_raw(
        vk::AccessFlags::TRANSFER_READ.as_raw() | vk::AccessFlags::TRANSFER_WRITE.as_raw(),
    ),
);

const HOST: (vk::PipelineStageFlags, vk::AccessFlags) =
    (vk::PipelineStageFlags::HOST, vk::AccessFlags::HOST_READ);

/// What touches memory before or after a barrier.
#[derive(Clone, Copy)]
pub enum Work {
    Compute,
    Copy,
    /// Both, as at the start of a frame that follows another.
    ComputeOrCopy,
    /// The CPU, once it has waited.
    Host,
    CopyOrHost,
}

impl Work {
    fn masks(self) -> (vk::PipelineStageFlags, vk::AccessFlags) {
        match self {
            Self::Compute => COMPUTE,
            Self::Copy => COPY,
            Self::ComputeOrCopy => (COMPUTE.0 | COPY.0, COMPUTE.1 | COPY.1),
            Self::Host => HOST,
            Self::CopyOrHost => (COPY.0 | HOST.0, COPY.1 | HOST.1),
        }
    }
}

/// Lets `after` see what `before` wrote.
pub fn barrier(device: &ash::Device, commands: vk::CommandBuffer, before: Work, after: Work) {
    let (from, to) = (before.masks(), after.masks());
    let memory = [vk::MemoryBarrier::default()
        .src_access_mask(from.1)
        .dst_access_mask(to.1)];
    // SAFETY: `commands` is recording.
    unsafe {
        device.cmd_pipeline_barrier(
            commands,
            from.0,
            to.0,
            vk::DependencyFlags::empty(),
            &memory,
            &[],
            &[],
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_compositors_card_comes_before_the_one_that_needs_least_power() {
        use vk::PhysicalDeviceType as Kind;
        let best = |mut cards: Vec<(Kind, bool, bool)>| {
            cards.sort_by_key(|&(kind, presents, home)| rank(kind, presents, home));
            cards[0]
        };
        let (saving, fast) = (Kind::INTEGRATED_GPU, Kind::DISCRETE_GPU);
        let home = (fast, true, true);
        assert_eq!(best(vec![(saving, true, false), home]), home);
        let unknown = (saving, true, false);
        assert_eq!(best(vec![(fast, true, false), unknown]), unknown);
        let shows = (fast, true, false);
        assert_eq!(best(vec![(saving, false, true), shows]), shows);
        let real = (saving, false, false);
        assert_eq!(best(vec![(Kind::CPU, true, true), real]), real);
    }
}
