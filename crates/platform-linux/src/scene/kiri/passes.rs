//! The light's depth map, then four samples of colour and depth resolved into one picture. Without a graphics card
//! each sample costs as much as a pixel, and a picture has four pixels for each one of the screen already.
use super::*;
use crate::vulkan::{Graphics, check};
use effects_render::cat::model::Cull;
use vk::{AccessFlags as Access, ImageLayout as Layout, PipelineStageFlags as Stage};

pub(in crate::scene) struct Pens {
    pub(super) gpu: Rc<Gpu>,
    pub(super) samples: vk::SampleCountFlags,
    pub(super) shadow: vk::RenderPass,
    pub(super) picture: vk::RenderPass,
    pub(super) sampler: vk::Sampler,
    pub(super) pipelines: Vec<Pipeline>,
}

impl Pens {
    pub(in crate::scene) fn new(gpu: &Rc<Gpu>, software: bool) -> Result<Self> {
        let samples = if software { ONE } else { FOUR };
        let depth = Usage::DEPTH_STENCIL_ATTACHMENT;
        gpu.require_image(DEPTH, depth | Usage::SAMPLED, ONE)?;
        gpu.require_image(DEPTH, depth, samples)?;
        gpu.require_image(FORMAT, Usage::COLOR_ATTACHMENT, samples)?;
        gpu.require_image(FORMAT, RESOLVED, ONE)?;
        let mut pens = Self {
            gpu: gpu.clone(),
            samples,
            shadow: pass(gpu, None)?,
            picture: vk::RenderPass::null(),
            sampler: vk::Sampler::null(),
            pipelines: Vec::new(),
        };
        pens.picture = pass(gpu, Some(samples))?;
        pens.sampler = gpu.sampler(!software)?;
        for pen in Pen::ALL {
            let nib = pen.nib();
            let shadow = nib.fragment.is_none();
            let state = Graphics {
                vs: nib.vertex,
                fs: nib.fragment,
                topology: match pen {
                    Pen::Pad | Pen::Bloom => vk::PrimitiveTopology::TRIANGLE_STRIP,
                    _ => vk::PrimitiveTopology::TRIANGLE_LIST,
                },
                samples: if shadow { ONE } else { samples },
                depth: Some(nib.solid),
                nearer: nib.nearer,
                cull: match nib.cull {
                    Cull::Front => vk::CullModeFlags::FRONT,
                    Cull::Back => vk::CullModeFlags::BACK,
                    Cull::Neither => vk::CullModeFlags::NONE,
                },
                colour: if nib.seen {
                    vk::ColorComponentFlags::RGBA
                } else {
                    vk::ColorComponentFlags::empty()
                },
                blend: nib.blended,
                source: vk::BlendFactor::ONE,
            };
            let pass = if shadow { pens.shadow } else { pens.picture };
            pens.pipelines.push(gpu.render_pipeline(pass, &state)?);
        }
        Ok(pens)
    }
}

impl Drop for Pens {
    fn drop(&mut self) {
        for pipeline in &self.pipelines {
            self.gpu.destroy_pipeline(pipeline);
        }
        // SAFETY: all submissions have finished before the painter goes away.
        unsafe {
            let d = &self.gpu.device;
            d.destroy_sampler(self.sampler, None);
            d.destroy_render_pass(self.picture, None);
            d.destroy_render_pass(self.shadow, None);
        }
    }
}

/// The shadow's without `samples`.
fn pass(gpu: &Gpu, samples: Option<vk::SampleCountFlags>) -> Result<vk::RenderPass> {
    let attachment = |format, samples, layout| {
        vk::AttachmentDescription::default()
            .format(format)
            .samples(samples)
            .load_op(vk::AttachmentLoadOp::CLEAR)
            .store_op(vk::AttachmentStoreOp::DONT_CARE)
            .final_layout(layout)
    };
    let read = Layout::SHADER_READ_ONLY_OPTIMAL;
    let depth = Layout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL;
    let colour = Layout::COLOR_ATTACHMENT_OPTIMAL;
    let kept = |format| attachment(format, ONE, read).store_op(vk::AttachmentStoreOp::STORE);
    let attachments = match samples {
        None => vec![kept(DEPTH)],
        Some(ONE) => vec![kept(FORMAT), attachment(DEPTH, ONE, depth)],
        Some(samples) => vec![
            attachment(FORMAT, samples, colour),
            attachment(DEPTH, samples, depth),
            kept(FORMAT).load_op(vk::AttachmentLoadOp::DONT_CARE),
        ],
    };
    let at = |index, layout| {
        vk::AttachmentReference::default()
            .attachment(index)
            .layout(layout)
    };
    let depth = at(u32::from(samples.is_some()), depth);
    let (colour, resolve) = ([at(0, colour)], [at(2, colour)]);
    let mut draw = vk::SubpassDescription::default()
        .pipeline_bind_point(vk::PipelineBindPoint::GRAPHICS)
        .depth_stencil_attachment(&depth);
    if samples.is_some() {
        draw = draw.color_attachments(&colour);
    }
    if attachments.len() == 3 {
        draw = draw.resolve_attachments(&resolve);
    }

    // The two pictures share the multisample attachments. Finish the first resolve before
    // clearing them again, and make each stored image visible to the next fragment shader.
    let stages =
        Stage::EARLY_FRAGMENT_TESTS | Stage::LATE_FRAGMENT_TESTS | Stage::COLOR_ATTACHMENT_OUTPUT;
    let writes = Access::DEPTH_STENCIL_ATTACHMENT_WRITE | Access::COLOR_ATTACHMENT_WRITE;
    let reads = Access::DEPTH_STENCIL_ATTACHMENT_READ | Access::COLOR_ATTACHMENT_READ;
    let dependencies = [
        vk::SubpassDependency::default()
            .src_subpass(vk::SUBPASS_EXTERNAL)
            .src_stage_mask(stages | Stage::FRAGMENT_SHADER)
            .src_access_mask(writes | Access::SHADER_READ)
            .dst_subpass(0)
            .dst_stage_mask(stages)
            .dst_access_mask(writes | reads),
        vk::SubpassDependency::default()
            .src_subpass(0)
            .src_stage_mask(stages)
            .src_access_mask(writes)
            .dst_subpass(vk::SUBPASS_EXTERNAL)
            .dst_stage_mask(Stage::FRAGMENT_SHADER | Stage::TRANSFER)
            .dst_access_mask(Access::SHADER_READ | Access::TRANSFER_READ),
    ];
    let subpasses = [draw];
    let info = vk::RenderPassCreateInfo::default()
        .attachments(&attachments)
        .subpasses(&subpasses)
        .dependencies(&dependencies);
    // SAFETY: all the descriptions outlive the call.
    check("make a pass for Kiri", unsafe {
        gpu.device.create_render_pass(&info, None)
    })
}
