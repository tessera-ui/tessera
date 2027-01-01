use std::ops::Range;

use encase::{ShaderSize, StorageBuffer, internal::WriteInto};
use glam::Vec4;
use tessera_ui::{PxSize, wgpu};

use super::{
    super::command::{ShapeCommand, rect_to_uniforms},
    ShapePipeline,
};

const INSTANCES_PER_BUFFER: usize = 256;

#[derive(Default)]
pub(super) struct BatchResources {
    buffers: Vec<BatchBuffer>,
    current: usize,
}

struct BatchBuffer {
    buffer: tessera_ui::render::TrackedBuffer,
    bind_group: wgpu::BindGroup,
    capacity: usize,
    bytes: Vec<u8>,
}

impl BatchResources {
    pub(super) fn begin_frame(&mut self) {
        self.current = 0;
        for buffer in &mut self.buffers {
            buffer.bytes.clear();
        }
    }

    fn append_instances<T: ShaderSize + WriteInto>(
        &mut self,
        device: &tessera_ui::render::GraphicsDevice,
        layout: &wgpu::BindGroupLayout,
        instances: impl ExactSizeIterator<Item = T>,
    ) -> (&wgpu::BindGroup, Range<u32>) {
        let instance_count = instances.len();
        let stride = T::SHADER_SIZE.get() as usize;
        let byte_len = instance_count * stride;
        if self.buffers.get(self.current).is_some_and(|buffer| {
            !buffer.bytes.is_empty()
                && buffer.bytes.len().saturating_add(byte_len) > buffer.capacity
        }) {
            self.current += 1;
        }
        let index = self.current;
        if self
            .buffers
            .get(index)
            .is_none_or(|buffer| buffer.capacity < byte_len)
        {
            let maximum_instances =
                device.limits().max_storage_buffer_binding_size as usize / stride;
            let capacity_instances = instance_count
                .max(INSTANCES_PER_BUFFER)
                .checked_next_power_of_two()
                .unwrap_or(maximum_instances)
                .min(maximum_instances);
            assert!(
                capacity_instances >= instance_count,
                "Shape instance batch exceeds the storage binding limit"
            );
            let capacity = capacity_instances * stride;
            let buffer = device.create_buffer(
                "shape_batches",
                &wgpu::BufferDescriptor {
                    label: Some("Shape Batch Storage"),
                    size: capacity as u64,
                    usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                },
            );
            let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: buffer.as_entire_binding(),
                }],
                label: Some("Shape Batch Bind Group"),
            });
            let buffer = BatchBuffer {
                buffer,
                bind_group,
                capacity,
                bytes: Vec::with_capacity(capacity),
            };
            if index == self.buffers.len() {
                self.buffers.push(buffer);
            } else {
                self.buffers[index] = buffer;
            }
        }
        let buffer = &mut self.buffers[index];
        debug_assert!(buffer.bytes.len().is_multiple_of(stride));
        let start_byte = buffer.bytes.len();
        let start = u32::try_from(start_byte / stride).expect("Shape instance offset overflow");
        let end = start + u32::try_from(instance_count).expect("Shape instance count overflow");
        buffer.bytes.resize(start_byte + byte_len, 0);
        for (i, instance) in instances.enumerate() {
            let offset = start_byte + i * stride;
            StorageBuffer::new(&mut buffer.bytes[offset..offset + stride])
                .write(&instance)
                .expect("buffer write failed");
        }
        (&buffer.bind_group, start..end)
    }

    pub(super) fn finish_frame(&self, queue: &tessera_ui::render::GraphicsDevice) {
        // Uploads must precede submission while retaining each recorded draw's
        // range.
        for buffer in self
            .buffers
            .iter()
            .take(self.current + 1)
            .filter(|buffer| !buffer.bytes.is_empty())
        {
            queue.write_buffer(&buffer.buffer, 0, &buffer.bytes);
        }
    }
}

impl ShapePipeline {
    pub(super) fn draw_batch(
        &mut self,
        gpu: &tessera_ui::render::GraphicsDevice,
        target_size: PxSize,
        render_pass: &mut wgpu::RenderPass<'_>,
        commands: &[(&ShapeCommand, tessera_ui::render::DrawGeometry)],
        blend_space: tessera_ui::render::DrawBlendSpace,
    ) {
        let (bind_group, instances) = self.batches.append_instances(
            gpu,
            &self.bind_group_layout,
            commands.iter().map(|(command, geometry)| {
                let mut uniforms =
                    rect_to_uniforms(command, geometry.local_size, geometry.window_origin());
                let [width, height] = geometry.window_size();
                let origin = geometry.window_origin();
                let scale = geometry.local_to_window.scale();
                uniforms.position = Vec4::new(origin.x, origin.y, width, height);
                uniforms.corner_radii *= scale;
                uniforms.border_width *= scale;
                uniforms.screen_size =
                    [target_size.width.to_f32(), target_size.height.to_f32()].into();
                uniforms
            }),
        );

        let pipeline = if blend_space == tessera_ui::render::DrawBlendSpace::Srgb {
            self.srgb_pipeline.as_ref().unwrap_or(&self.pipeline)
        } else {
            &self.pipeline
        };
        render_pass.set_pipeline(pipeline);
        render_pass.set_bind_group(0, bind_group, &[]);
        render_pass.set_vertex_buffer(0, self.quad_vertex_buffer.slice(..));
        render_pass.set_index_buffer(self.quad_index_buffer.slice(..), wgpu::IndexFormat::Uint16);
        render_pass.draw_indexed(0..6, 0, instances);
    }
}
