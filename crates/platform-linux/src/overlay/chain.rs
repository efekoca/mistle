//! Pictures that go to the screen without leaving the GPU, through the driver's own way to a
//! Wayland surface. The driver attaches and commits them; when to draw is still up to `overlay`.

use std::rc::Rc;

use ash::vk;
use wayland_client::Proxy;
use wayland_client::protocol::wl_surface::WlSurface;

use crate::scene::{FORMAT, Painter, Target};
use crate::vulkan::{Gpu, Presenter, Result, check, extent, failed};

/// How long to wait for a page, in nanoseconds. One is free once the compositor has asked for the
/// next picture, so this only keeps a stuck driver from holding up everything else.
const PATIENCE: u64 = 50_000_000;
/// How many pictures in a row may fail to get to the screen. A resized or waking screen loses a few;
/// a driver that loses more would leave a still picture over the desktop.
const MISSES: u32 = 60;

pub struct Chain {
    gpu: Rc<Gpu>,
    pass: vk::RenderPass,
    surface: vk::SurfaceKHR,
    chain: vk::SwapchainKHR,
    size: [u32; 2],
    pages: Vec<Page>,
    /// Signalled once the page taken last may be drawn on.
    free: vk::Semaphore,
    taken: Option<u32>,
    /// The compositor or the driver wants other images.
    stale: bool,
    /// Pictures lost since the last one that was shown.
    missed: u32,
    /// The driver says nothing about the colours, so that we can.
    silent: bool,
}

struct Page {
    view: vk::ImageView,
    framebuffer: vk::Framebuffer,
    /// Signalled once it is drawn.
    drawn: vk::Semaphore,
}

fn presenter(gpu: &Gpu) -> Result<&Presenter> {
    gpu.presenter
        .as_ref()
        .ok_or_else(|| "this GPU doesn't show pictures on Wayland".into())
}

impl Chain {
    /// `surface` has to outlive this and may show nothing else meanwhile. With `silent`, the
    /// driver is asked to leave its colours to us.
    pub fn new(
        painter: &Painter,
        surface: &WlSurface,
        size: [u32; 2],
        silent: bool,
    ) -> Result<Self> {
        let gpu = &painter.gpu;
        let vulkan = presenter(gpu)?;
        let info = vk::WaylandSurfaceCreateInfoKHR::default()
            .display(vulkan.display())
            .surface(surface.id().as_ptr().cast());
        // SAFETY: both pointers are live objects of the system's Wayland library; the presenter
        // keeps the connection, and the caller the surface.
        let made = check("make a Wayland surface", unsafe {
            vulkan.wayland.create_wayland_surface(&info, None)
        })?;
        let semaphore = vk::SemaphoreCreateInfo::default();
        // SAFETY: the create info outlives the call.
        let free = check("make a semaphore", unsafe {
            gpu.device.create_semaphore(&semaphore, None)
        });
        // From here on `drop` cleans up.
        let mut chain = Self {
            gpu: gpu.clone(),
            pass: painter.screen_pass,
            surface: made,
            chain: vk::SwapchainKHR::null(),
            size,
            pages: Vec::new(),
            free: vk::Semaphore::null(),
            taken: None,
            stale: false,
            missed: 0,
            silent,
        };
        chain.free = free?;
        chain.build(size)?;
        Ok(chain)
    }

    /// Whether the surface's colours are ours to tell.
    pub fn leaves_colours(&self) -> bool {
        self.silent
    }

    /// Makes the images, in place of older ones if there are any.
    fn build(&mut self, size: [u32; 2]) -> Result<()> {
        let gpu = self.gpu.clone();
        let vulkan = presenter(&gpu)?;
        let (physical, surface) = (vulkan.physical, self.surface);
        // SAFETY: the surface belongs to the instance that `physical` came from.
        let (shows, can, formats, modes) = unsafe {
            (
                vulkan.surfaces.get_physical_device_surface_support(
                    physical,
                    vulkan.family,
                    surface,
                ),
                vulkan
                    .surfaces
                    .get_physical_device_surface_capabilities(physical, surface),
                vulkan
                    .surfaces
                    .get_physical_device_surface_formats(physical, surface),
                vulkan
                    .surfaces
                    .get_physical_device_surface_present_modes(physical, surface),
            )
        };
        if !check("ask about the screen", shows)? {
            return Err("this GPU can't show pictures on this screen".into());
        }
        let can = check("ask about the surface", can)?;
        let formats = check("ask for its formats", formats)?;
        let modes = check("ask how it presents", modes)?;
        // Without this the empty sky would be black instead of clear.
        let alpha = vk::CompositeAlphaFlagsKHR::PRE_MULTIPLIED;
        if !can.supported_composite_alpha.contains(alpha) {
            return Err("this GPU shows no transparency on Wayland".into());
        }
        let shown = |color_space| {
            formats.contains(&vk::SurfaceFormatKHR {
                format: FORMAT,
                color_space,
            })
        };
        self.silent &= shown(vk::ColorSpaceKHR::PASS_THROUGH_EXT);
        let colours = if self.silent {
            vk::ColorSpaceKHR::PASS_THROUGH_EXT
        } else {
            vk::ColorSpaceKHR::SRGB_NONLINEAR
        };
        if !shown(colours) {
            return Err("this GPU doesn't show our colours on Wayland".into());
        }
        // The other mode may wait inside the driver for a screen that is off.
        let mode = if modes.contains(&vk::PresentModeKHR::MAILBOX) {
            vk::PresentModeKHR::MAILBOX
        } else {
            vk::PresentModeKHR::FIFO
        };
        let most = match can.max_image_count {
            0 => u32::MAX,
            n => n,
        };
        self.retire();
        let old = self.chain;
        let info = vk::SwapchainCreateInfoKHR::default()
            .surface(surface)
            .min_image_count(can.min_image_count.max(3).min(most))
            .image_format(FORMAT)
            .image_color_space(colours)
            .image_extent(extent(size))
            .image_array_layers(1)
            .image_usage(vk::ImageUsageFlags::COLOR_ATTACHMENT)
            .image_sharing_mode(vk::SharingMode::EXCLUSIVE)
            .pre_transform(can.current_transform)
            .composite_alpha(alpha)
            .present_mode(mode)
            .clipped(true)
            .old_swapchain(old);
        // SAFETY: the create info outlives the call; the old chain is retired by it and then
        // destroyed, with nothing left that uses it.
        let new = unsafe {
            let new = vulkan.chains.create_swapchain(&info, None);
            vulkan.chains.destroy_swapchain(old, None);
            new
        };
        self.chain = vk::SwapchainKHR::null();
        self.chain = check("make the screen's images", new)?;
        self.size = size;
        self.stale = false;
        // SAFETY: the chain was just made.
        let images = check("list the screen's images", unsafe {
            vulkan.chains.get_swapchain_images(self.chain)
        })?;
        for image in images {
            let view = gpu.view(image, FORMAT, 1, 1)?;
            self.pages.push(Page {
                view,
                framebuffer: vk::Framebuffer::null(),
                drawn: vk::Semaphore::null(),
            });
            let page = self.pages.last_mut().expect("just pushed");
            page.framebuffer = gpu.framebuffer(self.pass, view, size)?;
            // SAFETY: the create info outlives the call.
            page.drawn = check("make a semaphore", unsafe {
                gpu.device
                    .create_semaphore(&vk::SemaphoreCreateInfo::default(), None)
            })?;
        }
        Ok(())
    }

    /// Waits until nothing is drawn or shown from the pages, and lets go of them.
    fn retire(&mut self) {
        self.taken = None;
        let device = &self.gpu.device;
        // SAFETY: once the device is idle nothing uses the pages; null handles are ignored.
        unsafe {
            let _ = device.device_wait_idle();
            for page in self.pages.drain(..) {
                device.destroy_framebuffer(page.framebuffer, None);
                device.destroy_image_view(page.view, None);
                device.destroy_semaphore(page.drawn, None);
            }
        }
    }

    /// The next page to draw on, or `None` when there is none for now.
    pub fn take(&mut self, size: [u32; 2]) -> Result<Option<Target>> {
        if self.stale || self.size != size {
            self.build(size)?;
        }
        let gpu = self.gpu.clone();
        let chains = &presenter(&gpu)?.chains;
        // SAFETY: the last picture is drawn, so nothing waits for `free` any more.
        let next = unsafe {
            chains.acquire_next_image(self.chain, PATIENCE, self.free, vk::Fence::null())
        };
        let index = match next {
            // A chain that is only less than ideal still shows its pictures right.
            Ok((index, _)) => index,
            Err(vk::Result::TIMEOUT | vk::Result::NOT_READY) => {
                return self.miss().map(|()| None);
            }
            Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => {
                self.stale = true;
                return self.miss().map(|()| None);
            }
            Err(e) => return Err(failed("take the screen's next image", e)),
        };
        self.taken = Some(index);
        let page = &self.pages[index as usize];
        Ok(Some(Target {
            pass: self.pass,
            framebuffer: page.framebuffer,
            size,
            between: Some([self.free, page.drawn]),
        }))
    }

    /// Shows the page taken last. It has to be drawn by now: with one that isn't, NVIDIA's driver
    /// may show an older picture for a moment. False when it didn't get to the screen.
    pub fn show(&mut self) -> Result<bool> {
        let Some(index) = self.taken.take() else {
            return Ok(false);
        };
        let gpu = self.gpu.clone();
        let (chains, indices) = ([self.chain], [index]);
        let drawn = [self.pages[index as usize].drawn];
        let info = vk::PresentInfoKHR::default()
            .wait_semaphores(&drawn)
            .swapchains(&chains)
            .image_indices(&indices);
        // SAFETY: the arrays outlive the call, and drawing the page signals `drawn`.
        match unsafe { presenter(&gpu)?.chains.queue_present(gpu.queue, &info) } {
            Ok(_) => {
                self.missed = 0;
                Ok(true)
            }
            Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => {
                self.stale = true;
                self.miss().map(|()| false)
            }
            Err(e) => Err(failed("show a picture", e)),
        }
    }

    /// Counts a picture that didn't get to the screen; an error once there are too many.
    fn miss(&mut self) -> Result<()> {
        self.missed += 1;
        if self.missed < MISSES {
            return Ok(());
        }
        Err("the driver doesn't take our pictures any more".into())
    }
}

impl Drop for Chain {
    fn drop(&mut self) {
        self.retire();
        let Some(vulkan) = &self.gpu.presenter else {
            return;
        };
        // SAFETY: the device is idle, and null handles are ignored.
        unsafe {
            vulkan.chains.destroy_swapchain(self.chain, None);
            self.gpu.device.destroy_semaphore(self.free, None);
            vulkan.surfaces.destroy_surface(self.surface, None);
        }
    }
}
