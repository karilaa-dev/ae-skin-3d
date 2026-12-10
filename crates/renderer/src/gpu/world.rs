use super::{COLOR, DEPTH};
use crate::{
    Scene,
    daylight::{FOG_END_BLOCKS, OverworldLight},
    world::{WorldMesh, WorldQuad},
};
use anyhow::{Result, ensure};
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};
use std::{
    ops::Range,
    sync::{Arc, Weak},
};
use wgpu::*;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct WorldUniforms {
    clip_from_world: [[f32; 4]; 4],
    ray_from_clip: [[f32; 4]; 4],
    eye: [f32; 4],
    sun: [f32; 4],
    sky: [f32; 4],
    horizon: [f32; 4],
    sunset: [f32; 4],
    lightmap: [[f32; 4]; 256],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct FaceInstance {
    position: [[f32; 3]; 4],
    uv: [[f32; 2]; 4],
    tint_shade: u32,
    light: u32,
    corners: [u32; 4],
}

fn pack_unorm4([r, g, b, a]: [f32; 4]) -> u32 {
    let byte = |v: f32| (v.clamp(0., 1.) * 255.).round() as u32;
    byte(r) | (byte(g) << 8) | (byte(b) << 16) | (byte(a) << 24)
}

impl From<&WorldQuad> for FaceInstance {
    fn from(q: &WorldQuad) -> Self {
        let [r, g, b] = q.tint;
        Self {
            position: q.p.map(|v| v.to_array()),
            uv: q.uv.map(|v| v.to_array()),
            tint_shade: pack_unorm4([r, g, b, q.shade]),
            corners: q.smooth.map(|c| c.packed()),
            light: (u32::from(q.tiled) << 8)
                | (u32::from(q.sky_light.min(15)) * 16 + u32::from(q.block_light.min(15))),
        }
    }
}

struct GpuChunk {
    min: Vec3,
    max: Vec3,
    is_mob: bool,
    opaque: Range<u32>,
    translucent_indices: Vec<usize>,
}

impl GpuChunk {
    fn visible(&self, clip_from_world: Mat4) -> bool {
        // The positive support point of the box must be inside every plane.
        let [x, y, z, w] = clip_from_world
            .transpose()
            .to_cols_array_2d()
            .map(glam::Vec4::from_array);
        [w + x, w - x, w + y, w - y, z, w - z].iter().all(|plane| {
            let p = Vec3::select(plane.truncate().cmpge(Vec3::ZERO), self.max, self.min);
            plane.truncate().dot(p) + plane.w >= 0.
        })
    }
}

struct UploadedWorld {
    source: Weak<WorldMesh>,
    vertices: Buffer,
    chunks: Vec<GpuChunk>,
    translucent: Range<u32>,
}

pub(super) struct WorldRenderer {
    uniform: Buffer,
    bind: BindGroup,
    sky: RenderPipeline,
    blocks: RenderPipeline,
    translucent: RenderPipeline,
    uploaded: Option<UploadedWorld>,
    clip_from_world: Mat4,
    show_mobs: bool,
}

impl WorldRenderer {
    pub fn new(device: &Device, layout: &PipelineLayout, uniform_layout: &BindGroupLayout) -> Self {
        let uniform = device.create_buffer(&BufferDescriptor {
            label: Some("World camera and lightmap"),
            size: size_of::<WorldUniforms>() as u64,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind = device.create_bind_group(&BindGroupDescriptor {
            label: Some("World lighting"),
            layout: uniform_layout,
            entries: &[BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
        let shader = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("Overworld sky and blocks"),
            source: ShaderSource::Wgsl(include_str!("world.wgsl").into()),
        });
        let attributes = vertex_attr_array![0=>Float32x3,1=>Float32x3,2=>Float32x3,3=>Float32x3,
            4=>Float32x4,5=>Float32x4,6=>Uint32,7=>Uint32,8=>Uint32x4];
        let face_layout = [Some(VertexBufferLayout {
            array_stride: size_of::<FaceInstance>() as u64,
            step_mode: VertexStepMode::Instance,
            attributes: &attributes,
        })];
        let pipeline = |is_sky: bool, blend: bool| {
            device.create_render_pipeline(&RenderPipelineDescriptor {
                label: Some(if is_sky {
                    "Overworld sky"
                } else {
                    "Block faces"
                }),
                layout: Some(layout),
                vertex: VertexState {
                    module: &shader,
                    entry_point: Some(if is_sky { "sky_vs" } else { "block_vs" }),
                    buffers: if is_sky { &[] } else { &face_layout },
                    compilation_options: Default::default(),
                },
                primitive: PrimitiveState {
                    cull_mode: if is_sky { None } else { Some(Face::Back) },
                    ..Default::default()
                },
                depth_stencil: Some(DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(!is_sky && !blend),
                    depth_compare: Some(if is_sky {
                        CompareFunction::Always
                    } else {
                        CompareFunction::LessEqual
                    }),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                fragment: Some(FragmentState {
                    module: &shader,
                    entry_point: Some(if is_sky { "sky_fs" } else { "block_fs" }),
                    compilation_options: Default::default(),
                    targets: &[Some(ColorTargetState {
                        format: COLOR,
                        blend: blend.then_some(BlendState::ALPHA_BLENDING),
                        write_mask: ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        Self {
            uniform,
            bind,
            sky: pipeline(true, false),
            blocks: pipeline(false, false),
            translucent: pipeline(false, true),
            uploaded: None,
            clip_from_world: Mat4::IDENTITY,
            show_mobs: true,
        }
    }

    pub fn prune_dropped(&mut self) {
        if self
            .uploaded
            .as_ref()
            .is_some_and(|w| w.source.strong_count() == 0)
        {
            self.uploaded = None;
            self.clip_from_world = Mat4::IDENTITY;
            self.show_mobs = true;
        }
    }

    pub fn upload(
        &mut self,
        device: &Device,
        queue: &Queue,
        source: &Arc<WorldMesh>,
    ) -> Result<()> {
        if self
            .uploaded
            .as_ref()
            .is_some_and(|w| w.source.as_ptr() == Arc::as_ptr(source) && w.source.strong_count() > 0)
        {
            return Ok(());
        }
        let bytes = source
            .chunks
            .iter()
            .map(|chunk| chunk.quads.len() as u64)
            .sum::<u64>()
            * size_of::<FaceInstance>() as u64;
        ensure!(
            bytes <= device.limits().max_buffer_size,
            "Scene mesh exceeds the GPU buffer limit"
        );
        let vertices = device.create_buffer(&BufferDescriptor {
            label: Some("Scene block faces"),
            size: bytes.max(4),
            usage: BufferUsages::VERTEX | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut start = 0;
        let mut chunks = Vec::with_capacity(source.chunks.len());
        let mut staging = Vec::new();
        for chunk in &source.chunks {
            staging.clear();
            staging.extend(
                chunk
                    .quads
                    .iter()
                    .filter(|q| !q.translucent)
                    .map(FaceInstance::from),
            );
            if !staging.is_empty() {
                queue.write_buffer(
                    &vertices,
                    u64::from(start) * size_of::<FaceInstance>() as u64,
                    bytemuck::cast_slice(&staging),
                );
            }
            let end = start + staging.len() as u32;
            chunks.push(GpuChunk {
                min: chunk.min,
                max: chunk.max,
                is_mob: chunk.is_mob(),
                opaque: start..end,
                translucent_indices: (0..chunk.quads.len())
                    .filter(|&i| chunk.quads[i].translucent)
                    .collect(),
            });
            start = end;
        }
        self.uploaded = Some(UploadedWorld {
            source: Arc::downgrade(source),
            vertices,
            chunks,
            translucent: start..start,
        });
        self.clip_from_world = Mat4::ZERO;
        Ok(())
    }

    pub fn prepare(
        &mut self,
        queue: &Queue,
        scene: &Scene<'_>,
        light: &OverworldLight,
        size: [u32; 2],
        bgra: bool,
    ) {
        let view = scene.view() * scene.model_from_world();
        let proj = scene.world_projection(size);
        let projection = proj * view;
        let inverse_view = view.inverse();
        let eye = inverse_view.transform_point3(Vec3::ZERO);
        if self.clip_from_world != projection || self.show_mobs != scene.options.show_mobs {
            self.clip_from_world = projection;
            self.show_mobs = scene.options.show_mobs;
            let uploaded = self.uploaded.as_mut().unwrap();
            let source_mesh = uploaded
                .source
                .upgrade()
                .expect("active scene holds WorldMesh");
            // The back-to-front order also matters within a chunk, e.g. when
            // looking through differently colored panes. Reuse it while painting.
            let mut visible = Vec::new();
            for (chunk, source) in uploaded.chunks.iter().zip(&source_mesh.chunks) {
                if (!chunk.is_mob || self.show_mobs)
                    && !chunk.translucent_indices.is_empty()
                    && chunk.visible(projection)
                {
                    for &idx in &chunk.translucent_indices {
                        let quad = &source.quads[idx];
                        let center = 0.5 * (quad.p[0] + quad.p[2]);
                        visible.push((center.distance_squared(eye), quad));
                    }
                }
            }
            visible.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
            let data: Vec<_> = visible
                .into_iter()
                .map(|(_, q)| FaceInstance::from(q))
                .collect();
            let start = uploaded.translucent.start;
            uploaded.translucent.end = start + data.len() as u32;
            if !data.is_empty() {
                queue.write_buffer(
                    &uploaded.vertices,
                    u64::from(start) * size_of::<FaceInstance>() as u64,
                    bytemuck::cast_slice(&data),
                );
            }
        }
        let mut rotation = inverse_view;
        rotation.w_axis = glam::Vec4::W;
        let forward = rotation.transform_vector3(Vec3::NEG_Z).normalize();
        let uniforms = WorldUniforms {
            clip_from_world: self.clip_from_world.to_cols_array_2d(),
            // Sky directions follow the camera's look and FOV, independent of footstep bob.
            ray_from_clip: (rotation * scene.sky_projection(size).inverse()).to_cols_array_2d(),
            eye: eye.extend(if bgra { 1. } else { 0. }).to_array(),
            sun: Vec3::from_array(light.sun_direction)
                .extend(light.stars)
                .to_array(),
            sky: Vec3::from_array(light.sky)
                .extend(f32::from(scene.options.smooth_lighting))
                .to_array(),
            horizon: Vec3::from_array(light.fog_color(forward.x))
                .extend(FOG_END_BLOCKS)
                .to_array(),
            sunset: light.sunset,
            lightmap: std::array::from_fn(|index| {
                Vec3::from_array(light.lightmap((index / 16) as u8, (index % 16) as u8))
                    .extend(1.)
                    .to_array()
            }),
        };
        queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&uniforms));
    }

    pub fn draw(&self, pass: &mut RenderPass<'_>, atlas: &BindGroup, sky_atlas: &BindGroup) {
        let world = self.uploaded.as_ref().unwrap();
        pass.set_bind_group(0, &self.bind, &[]);
        pass.set_bind_group(1, sky_atlas, &[]);
        pass.set_pipeline(&self.sky);
        pass.draw(0..3, 0..1);
        pass.set_bind_group(1, atlas, &[]);
        pass.set_pipeline(&self.blocks);
        pass.set_vertex_buffer(0, world.vertices.slice(..));
        for chunk in &world.chunks {
            if (!chunk.is_mob || self.show_mobs)
                && !chunk.opaque.is_empty()
                && chunk.visible(self.clip_from_world)
            {
                pass.draw(0..6, chunk.opaque.clone());
            }
        }
    }
    pub fn draw_translucent(&self, pass: &mut RenderPass<'_>, atlas: &BindGroup) {
        let world = self.uploaded.as_ref().unwrap();
        if world.translucent.is_empty() {
            return;
        }
        pass.set_pipeline(&self.translucent);
        pass.set_bind_group(0, &self.bind, &[]);
        pass.set_bind_group(1, atlas, &[]);
        pass.set_vertex_buffer(0, world.vertices.slice(..));
        pass.draw(0..6, world.translucent.clone());
    }
}
