use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::Instant;

use vello::wgpu::util::{BufferInitDescriptor, DeviceExt};
use vello::wgpu::{BindGroupDescriptor, BindGroupEntry, Buffer, BufferUsages, Device};

use crate::graphics::renderer::Command;
use crate::graphics::{Area, Corners, Transform, VALUE_ROWS, reads_time};

use super::Painter;
use super::bounds::Bounds;
use super::canvas::Canvas;
use super::flush::Look;
use super::paint::device_mask;
use super::shader::Shader;

// every shader's time counts from when the first one was drawn
static START: LazyLock<Instant> = LazyLock::new(Instant::now);

// a shader that reads the time looks different in every frame, whatever its values are
pub(super) fn read_time(commands: &[Command]) -> bool {
    commands.iter().any(|command| match command {
        Command::Shader { shader, .. } => reads_time(shader),

        Command::Group { commands, .. } | Command::Clip { commands, .. } => read_time(commands),

        _ => false,
    })
}

// a shader with what it is given
#[derive(Clone, Copy)]
pub(super) struct Program<'a> {
    pub shader: &'a Path,
    pub values: &'a [[f32; 4]],

    // its alpha is taken away from the canvas
    pub erases: bool,
}

impl Painter {
    /*
     * with rounded corners the shader draws on a canvas of its own, which is
     * laid over what the commands before it drew, trimmed to the corners;
     * with square ones it blends straight onto the canvas
     */
    pub(super) fn shade(
        &mut self,
        canvas: &Canvas,
        program: Program,
        area: Area,
        radius: Corners,
        transform: Transform,
    ) {
        if radius.largest() <= 0.0 {
            self.draw_shader(canvas, program, area, transform);

            return;
        }

        let Some(region) = Bounds::mapped(area, transform).region(canvas.region) else {
            return;
        };

        let layer = self.take_canvas(region);

        self.draw_shader(&layer, program, area, transform);

        let clip = device_mask(area, radius, transform);

        // a turned rectangle is cut out by vello
        if clip.is_none()
            && let Some(outline) = area.trace(radius)
        {
            self.trim(&layer, &outline, transform);
        }

        let look = Look {
            clip,
            ..Look::default()
        };

        self.lay_canvas(layer, canvas, look);
    }

    fn draw_shader(
        &mut self,
        layer: &Canvas,
        program: Program,
        area: Area,
        transform: Transform,
    ) {
        let mut encoder = self.take_encoder();

        let key = (PathBuf::from(program.shader), layer.format(), program.erases);

        // compiled the first time a path is drawn, then kept
        let shader = self
            .shaders
            .entry(key)
            .or_insert_with_key(|(path, format, erases)| {
                Shader::load(&self.device, path, *format, *erases)
            });

        let time = START.elapsed().as_secs_f32();

        let size = uniform(&self.device, &[[area.width, area.height, 0.0, 0.0]]);
        let time = uniform(&self.device, &[[time, 0.0, 0.0, 0.0]]);

        let region = layer.region;

        let rows = [
            [area.x, area.y, area.width, area.height],
            [transform.sx, transform.kx, transform.tx, 0.0],
            [transform.ky, transform.sy, transform.ty, 0.0],
            [region.width, region.height, region.x, region.y].map(|side| side as f32),
        ];

        let placement = uniform(&self.device, &rows);

        // the shader always reads every row, so the ones left out are 0
        let mut rows = [[0.0; 4]; VALUE_ROWS];

        for (row, value) in rows.iter_mut().zip(program.values) {
            *row = *value;
        }

        let values = uniform(&self.device, &rows);

        let inputs = self.device.create_bind_group(&BindGroupDescriptor {
            label: None,
            layout: &shader.inputs,
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: size.as_entire_binding(),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: time.as_entire_binding(),
                },
                BindGroupEntry {
                    binding: 2,
                    resource: placement.as_entire_binding(),
                },
                BindGroupEntry {
                    binding: 3,
                    resource: values.as_entire_binding(),
                },
            ],
        });

        {
            let mut pass = layer.begin(&mut encoder);

            pass.set_pipeline(&shader.pipeline);

            pass.set_bind_group(0, &inputs, &[]);

            // the six corners of the rectangle's two triangles
            pass.draw(0..6, 0..1);
        }

        self.keep_encoder(encoder);
    }
}

fn uniform(device: &Device, rows: &[[f32; 4]]) -> Buffer {
    device.create_buffer_init(&BufferInitDescriptor {
        label: None,
        contents: bytemuck::cast_slice(rows),
        usage: BufferUsages::UNIFORM,
    })
}
