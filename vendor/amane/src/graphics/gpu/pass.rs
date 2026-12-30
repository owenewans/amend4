use vello::wgpu::util::{BufferInitDescriptor, DeviceExt};
use vello::wgpu::{
    BindGroupDescriptor, BindGroupEntry, BindGroupLayout, BindGroupLayoutDescriptor,
    BindGroupLayoutEntry, BindingResource, BindingType, BlendState, BufferBindingType,
    BufferUsages, ColorTargetState, ColorWrites, CommandEncoder, Device, FragmentState,
    PipelineLayoutDescriptor, RenderPipeline, RenderPipelineDescriptor, ShaderModuleDescriptor,
    ShaderSource, ShaderStages, TextureFormat, TextureSampleType, TextureView,
    TextureViewDimension, VertexState,
};

use super::bounds::Region;
use super::canvas::Canvas;
use super::quads::{Clip, NO_CLIP};

/*
 * a fragment shader from passes.wgsl run once for every pixel of the target,
 * reading one source texture and its settings
 */
pub struct Pass {
    pipeline: RenderPipeline,
    inputs: BindGroupLayout,
}

pub struct Settings {
    // what they mean is up to the shader, see passes.wgsl
    pub numbers: [f32; 4],

    // only composite reads it, in the target's pixels
    pub clip: Option<Clip>,

    // the part of the target that is drawn, none for all of it
    pub part: Option<Region>,
}

impl Pass {
    pub fn new(
        device: &Device,
        fragment: &str,
        format: TextureFormat,
        blend: Option<BlendState>,
    ) -> Self {
        let inputs = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: None,
            entries: &[source_entry(), settings_entry()],
        });

        let layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&inputs)],
            immediate_size: 0,
        });

        let source = concat!(include_str!("rounded.wgsl"), include_str!("passes.wgsl"));

        let module = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("passes"),
            source: ShaderSource::Wgsl(source.into()),
        });

        let target = ColorTargetState {
            format,
            blend,
            write_mask: ColorWrites::ALL,
        };

        let pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: None,
            layout: Some(&layout),
            vertex: VertexState {
                module: &module,
                entry_point: Some("vertex"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(FragmentState {
                module: &module,
                entry_point: Some(fragment),
                compilation_options: Default::default(),
                targets: &[Some(target)],
            }),
            multiview_mask: None,
            cache: None,
        });

        Self { pipeline, inputs }
    }

    // the blend state decides how the new pixels land on what the target holds
    pub fn run(
        &self,
        device: &Device,
        encoder: &mut CommandEncoder,
        source: &TextureView,
        target: &Canvas,
        settings: Settings,
    ) {
        let clip = settings.clip.unwrap_or(NO_CLIP);

        let area = [clip.area.x, clip.area.y, clip.area.width, clip.area.height];

        // the fields of Settings in passes.wgsl, in the same order
        let rows = [settings.numbers, area, clip.radius.to_array()];

        let numbers = device.create_buffer_init(&BufferInitDescriptor {
            label: None,
            contents: bytemuck::cast_slice(&rows),
            usage: BufferUsages::UNIFORM,
        });

        let inputs = device.create_bind_group(&BindGroupDescriptor {
            label: None,
            layout: &self.inputs,
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: BindingResource::TextureView(source),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: numbers.as_entire_binding(),
                },
            ],
        });

        let mut pass = target.begin(encoder);

        pass.set_pipeline(&self.pipeline);

        pass.set_bind_group(0, &inputs, &[]);

        if let Some(part) = settings.part {
            pass.set_scissor_rect(part.x, part.y, part.width, part.height);
        }

        // three corners make one triangle that covers the whole target
        pass.draw(0..3, 0..1);
    }
}

fn source_entry() -> BindGroupLayoutEntry {
    BindGroupLayoutEntry {
        binding: 0,
        visibility: ShaderStages::FRAGMENT,
        ty: BindingType::Texture {
            sample_type: TextureSampleType::Float { filterable: false },
            view_dimension: TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

fn settings_entry() -> BindGroupLayoutEntry {
    BindGroupLayoutEntry {
        binding: 1,
        visibility: ShaderStages::FRAGMENT,
        ty: BindingType::Buffer {
            ty: BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}
