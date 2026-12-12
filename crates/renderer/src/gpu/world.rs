use super::{COLOR, DEPTH};
use crate::{
    Scene,
    daylight::{FOG_END_BLOCKS, OverworldLight},
    world::{WorldChunk, WorldMesh, WorldQuad},
};
use anyhow::{Result, ensure};
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3, Vec4};
use std::sync::{Arc, Weak};
use wgpu::{util::DeviceExt, *};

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

// All chunks share the same six planes for a given camera.
struct Frustum([Vec4; 6]);

impl Frustum {
    fn new(clip_from_world: Mat4) -> Self {
        let [x, y, z, w] = clip_from_world
            .transpose()
            .to_cols_array_2d()
            .map(Vec4::from_array);
        Self([w + x, w - x, w + y, w - y, z, w - z])
    }

    fn contains(&self, chunk: &WorldChunk) -> bool {
        self.0.iter().all(|plane| {
            let p = Vec3::select(plane.truncate().cmpge(Vec3::ZERO), chunk.max, chunk.min);
            plane.truncate().dot(p) + plane.w >= 0.
        })
    }
}

fn face_buffer(device: &Device, faces: usize) -> Result<Buffer> {
    let size = (faces * size_of::<FaceInstance>()) as u64;
    ensure!(
        size <= device.limits().max_buffer_size,
        "Scene mesh exceeds the GPU buffer limit"
    );
    Ok(device.create_buffer(&BufferDescriptor {
        label: Some("Scene block faces"),
        size,
        usage: BufferUsages::VERTEX | BufferUsages::COPY_DST,
        mapped_at_creation: false,
    }))
}

struct GpuChunk {
    index: usize,
    opaque: Option<Buffer>,
    translucent_indices: Vec<u32>,
}

impl GpuChunk {
    fn upload(
        device: &Device,
        queue: &Queue,
        index: usize,
        chunk: &WorldChunk,
        staging: &mut Vec<FaceInstance>,
    ) -> Result<Self> {
        staging.clear();
        let mut translucent_indices = Vec::new();
        for (i, quad) in chunk.quads.iter().enumerate() {
            if quad.translucent {
                translucent_indices.push(i as u32);
            } else {
                staging.push(FaceInstance::from(quad));
            }
        }
        let opaque = if staging.is_empty() {
            None
        } else {
            let buffer = face_buffer(device, staging.len())?;
            queue.write_buffer(&buffer, 0, bytemuck::cast_slice(staging));
            Some(buffer)
        };
        Ok(Self {
            index,
            opaque,
            translucent_indices,
        })
    }
}

struct UploadedWorld {
    source: Weak<WorldMesh>,
    chunks: Vec<GpuChunk>,
    translucent: Vec<(Buffer, u32)>,
}

impl UploadedWorld {
    fn update_visibility(
        &mut self,
        device: &Device,
        queue: &Queue,
        source: &WorldMesh,
        projection: Mat4,
        eye: Vec3,
        show_mobs: bool,
    ) -> Result<()> {
        let frustum = Frustum::new(projection);
        // Both lists follow mesh order. Reuse intersecting chunks as the camera
        // moves, and release those that left the view instead of accumulating a
        // GPU copy of the whole schematic during a walk.
        let mut previous = std::mem::take(&mut self.chunks).into_iter().peekable();
        self.chunks.reserve(previous.len());
        let mut staging = Vec::new();
        let mut translucent = Vec::new();
        for (index, chunk) in source.chunks.iter().enumerate() {
            if (!show_mobs && chunk.is_mob()) || !frustum.contains(chunk) {
                continue;
            }
            while previous.peek().is_some_and(|c| c.index < index) {
                previous.next();
            }
            let gpu = match previous.next_if(|c| c.index == index) {
                Some(gpu) => gpu,
                None => GpuChunk::upload(device, queue, index, chunk, &mut staging)?,
            };
            for &i in &gpu.translucent_indices {
                let quad = &chunk.quads[i as usize];
                let center = 0.5 * (quad.p[0] + quad.p[2]);
                translucent.push((center.distance_squared(eye), quad));
            }
            self.chunks.push(gpu);
        }

        // Panes must be ordered globally, including faces in the same chunk.
        // Stream the sorted faces in batches without a second full CPU copy.
        translucent.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
        // Retain full batches as the camera moves. Only the last buffer
        // needs room to grow, and no adapter must fit the whole world.
        const BATCH: usize = 32_768;
        self.translucent.truncate(translucent.len().div_ceil(BATCH));
        for (i, batch) in translucent.chunks(BATCH).enumerate() {
            staging.clear();
            staging.extend(batch.iter().map(|&(_, q)| FaceInstance::from(q)));
            let data = bytemuck::cast_slice(&staging);
            if self.translucent.get(i).is_none_or(|(b, _)| {
                b.size() < data.len() as u64 || b.size() > 4 * data.len() as u64
            }) {
                self.translucent.truncate(i);
                self.translucent
                    .push((face_buffer(device, batch.len().next_power_of_two())?, 0));
            }
            let (buffer, count) = &mut self.translucent[i];
            *count = batch.len() as u32;
            queue.write_buffer(buffer, 0, data);
        }
        Ok(())
    }
}

pub(super) struct WorldRenderer {
    uniform: Buffer,
    indices: Buffer,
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
            // Share the two triangles so each face transforms only four corners.
            indices: device.create_buffer_init(&util::BufferInitDescriptor {
                label: Some("Block quad indices"),
                contents: bytemuck::cast_slice(&[0u16, 1, 2, 2, 3, 0]),
                usage: BufferUsages::INDEX,
            }),
            bind,
            sky: pipeline(true, false),
            blocks: pipeline(false, false),
            translucent: pipeline(false, true),
            uploaded: None,
            clip_from_world: Mat4::IDENTITY,
            show_mobs: true,
        }
    }

    pub fn clear(&mut self) {
        self.uploaded = None;
    }

    pub fn prepare(
        &mut self,
        device: &Device,
        queue: &Queue,
        scene: &Scene<'_>,
        light: &OverworldLight,
        size: [u32; 2],
        bgra: bool,
    ) -> Result<()> {
        let source = scene.world.as_ref().unwrap().mesh;
        let view = scene.view() * scene.model_from_world();
        let projection = scene.world_projection(size) * view;
        let inverse_view = view.inverse();
        let eye = inverse_view.transform_point3(Vec3::ZERO);
        let same_mesh = self
            .uploaded
            .as_ref()
            .is_some_and(|w| w.source.as_ptr() == Arc::as_ptr(source));
        if !same_mesh {
            self.clear();
        }
        if !same_mesh
            || self.clip_from_world != projection
            || self.show_mobs != scene.options.show_mobs
        {
            let mut uploaded = self.uploaded.take().unwrap_or_else(|| UploadedWorld {
                source: Arc::downgrade(source),
                chunks: Vec::new(),
                translucent: Vec::new(),
            });
            uploaded.update_visibility(
                device,
                queue,
                source,
                projection,
                eye,
                scene.options.show_mobs,
            )?;
            self.uploaded = Some(uploaded);
            self.clip_from_world = projection;
            self.show_mobs = scene.options.show_mobs;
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
        Ok(())
    }

    pub fn draw(&self, pass: &mut RenderPass<'_>, atlas: &BindGroup, sky_atlas: &BindGroup) {
        let world = self.uploaded.as_ref().unwrap();
        pass.set_bind_group(0, &self.bind, &[]);
        pass.set_bind_group(1, sky_atlas, &[]);
        pass.set_pipeline(&self.sky);
        pass.draw(0..3, 0..1);
        pass.set_bind_group(1, atlas, &[]);
        pass.set_pipeline(&self.blocks);
        pass.set_index_buffer(self.indices.slice(..), IndexFormat::Uint16);
        for chunk in &world.chunks {
            if let Some(buffer) = &chunk.opaque {
                pass.set_vertex_buffer(0, buffer.slice(..));
                pass.draw_indexed(
                    0..6,
                    0,
                    0..(buffer.size() / size_of::<FaceInstance>() as u64) as u32,
                );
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
        pass.set_index_buffer(self.indices.slice(..), IndexFormat::Uint16);
        for (buffer, count) in &world.translucent {
            pass.set_vertex_buffer(0, buffer.slice(..));
            pass.draw_indexed(0..6, 0, 0..*count);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Camera, Model, Options, Renderer};

    #[test]
    #[ignore = "requires a graphics adapter"]
    fn moving_and_switching_scenes_releases_obsolete_buffers() {
        let mut renderer = pollster::block_on(Renderer::new()).unwrap();
        let model = Model::builtin("Players/Steve").unwrap();
        let image = model.default_texture().unwrap();
        let camera = Camera::default();
        let options = Options::default();
        let mut world = WorldMesh::superflat();
        let mut distant = WorldMesh::superflat().chunks.pop().unwrap();
        let offset = Vec3::X * 10_000.;
        distant.min += offset;
        distant.max += offset;
        for quad in &mut distant.quads {
            quad.p = quad.p.map(|p| p + offset);
            quad.translucent = true;
        }
        world.chunks.push(distant);
        let world = Arc::new(world);
        let weak = Arc::downgrade(&world);
        let scene = || Scene::new(&model, &image, &camera, &options);
        for index in [0, 1, 0] {
            let feet = (Vec3::from_array(world.spawn()) + offset * index as f32).to_array();
            let view = scene().with_world(&world, feet, 6000, true);
            renderer.render(&view, [128, 128]).unwrap();
            let uploaded = renderer.world.uploaded.as_ref().unwrap();
            assert_eq!(uploaded.chunks.len(), 1);
            assert_eq!(uploaded.chunks[0].index, index);
            assert_eq!(uploaded.chunks[0].opaque.is_some(), index == 0);
            assert_eq!(uploaded.translucent.is_empty(), index == 0);
        }
        // A gallery/studio frame must clear the GPU cache even if another
        // window still has the original mesh. The cache never pins the CPU mesh.
        renderer.render(&scene(), [128, 128]).unwrap();
        assert!(renderer.world.uploaded.is_none());
        renderer
            .render(
                &scene().with_world(&world, world.spawn(), 6000, true),
                [128, 128],
            )
            .unwrap();
        drop(world);
        assert!(weak.upgrade().is_none());
        renderer.release_viewport();
        assert!(renderer.world.uploaded.is_none());
        assert!(renderer.targets.is_none());
        assert!(renderer.vertices.is_none());
        renderer.render(&scene(), [128, 128]).unwrap();
    }
}
