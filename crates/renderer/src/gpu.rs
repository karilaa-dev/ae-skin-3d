use crate::{Scene, scene::daylight};
use anyhow::{Context, Result, ensure};
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};
use image::RgbaImage;
use std::{collections::HashMap, ops::Range};
use wgpu::*;

const COLOR: TextureFormat = TextureFormat::Rgba8Unorm;
const DEPTH: TextureFormat = TextureFormat::Depth32Float;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Vertex {
    position: [f32; 3],
    uv: [f32; 2],
    normal: [f32; 3],
    material: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Uniforms {
    vp: [[f32; 4]; 4],
    lights: [[f32; 4]; 2],
    environment: [f32; 4],
}

fn extent([width, height]: [u32; 2]) -> Extent3d {
    Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    }
}

struct BlitTarget {
    output: Texture,
    view: TextureView,
    source: BindGroup,
}

struct Targets {
    viewport: [u32; 2],
    blit: Option<BlitTarget>,
    size: [u32; 2],
    samples: u32,
    color: Texture,
    color_view: TextureView,
    depth: TextureView,
    multisampled: Option<TextureView>,
    staging: Buffer,
    stride: u32,
}

impl Targets {
    fn new(renderer: &Renderer, size: [u32; 2], viewport: [u32; 2], samples: u32) -> Self {
        let device = &renderer.device;
        let target = |label, format, sample_count, usage| {
            device.create_texture(&TextureDescriptor {
                label: Some(label),
                size: extent(size),
                dimension: TextureDimension::D2,
                format,
                sample_count,
                mip_level_count: 1,
                usage,
                view_formats: &[],
            })
        };
        let color = target(
            "Viewport RGBA",
            COLOR,
            1,
            TextureUsages::RENDER_ATTACHMENT
                | TextureUsages::TEXTURE_BINDING
                | TextureUsages::COPY_SRC,
        );
        let color_view = color.create_view(&Default::default());
        let depth = target(
            "Viewport depth",
            DEPTH,
            samples,
            TextureUsages::RENDER_ATTACHMENT,
        )
        .create_view(&Default::default());
        let multisampled = (samples > 1).then(|| {
            target(
                "Viewport MSAA",
                COLOR,
                samples,
                TextureUsages::RENDER_ATTACHMENT,
            )
            .create_view(&Default::default())
        });
        let blit = (size != viewport).then(|| {
            let output = device.create_texture(&TextureDescriptor {
                label: Some("Display-resolution viewport"),
                size: extent(viewport),
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: COLOR,
                usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let view = output.create_view(&Default::default());
            let source = device.create_bind_group(&BindGroupDescriptor {
                label: Some("Resolved viewport"),
                layout: &renderer.texture_layout,
                entries: &[
                    BindGroupEntry {
                        binding: 0,
                        resource: BindingResource::TextureView(&color_view),
                    },
                    BindGroupEntry {
                        binding: 1,
                        resource: BindingResource::Sampler(&renderer.linear),
                    },
                ],
            });
            BlitTarget {
                output,
                view,
                source,
            }
        });
        let stride = (viewport[0] * 4).next_multiple_of(COPY_BYTES_PER_ROW_ALIGNMENT);
        let staging = device.create_buffer(&BufferDescriptor {
            label: Some("Viewport readback"),
            size: stride as u64 * viewport[1] as u64,
            usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        Self {
            viewport,
            blit,
            size,
            samples,
            color,
            color_view,
            depth,
            multisampled,
            staging,
            stride,
        }
    }
}

struct Atlas {
    pixels: Vec<u8>,
    size: [u32; 2],
    texture: Texture,
    bind: BindGroup,
}

pub struct Renderer {
    device: Device,
    queue: Queue,
    texture_layout: BindGroupLayout,
    layout: PipelineLayout,
    shader: ShaderModule,
    sampler: Sampler,
    grass_sampler: Sampler,
    linear: Sampler,
    blit_pipeline: RenderPipeline,
    uniform: Buffer,
    uniform_bind: BindGroup,
    pipelines: HashMap<(u32, bool), RenderPipeline>,
    supported: Vec<u32>,
    targets: Option<Targets>,
    textures: [Option<Atlas>; 3],
    vertices: Option<Buffer>,
}

async fn viewport_device() -> Result<(Adapter, Device, Queue)> {
    let descriptor = InstanceDescriptor::new_without_display_handle_from_env();
    let backends = descriptor.backends;
    let instance = Instance::new(descriptor);
    let mut adapters = instance.enumerate_adapters(backends).await;
    // Prefer the integrated GPU on laptops. Some hybrid drivers enumerate a
    // device that cannot be opened, so keep the other adapters as fallbacks.
    adapters.sort_by_key(|adapter| match adapter.get_info().device_type {
        DeviceType::IntegratedGpu => 0,
        DeviceType::DiscreteGpu => 1,
        DeviceType::VirtualGpu => 2,
        DeviceType::Other => 3,
        DeviceType::Cpu => 4,
    });
    let mut errors = Vec::new();
    for adapter in adapters {
        let supported = adapter.features() & Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES;
        let result = adapter
            .request_device(&DeviceDescriptor {
                label: Some("AE Skin 3D viewport"),
                required_features: supported,
                required_limits: Limits::downlevel_defaults().using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await;
        match result {
            Ok((device, queue)) => return Ok((adapter, device, queue)),
            Err(error) => {
                let info = adapter.get_info();
                errors.push(format!("{} ({:?}): {error}", info.name, info.backend));
            }
        }
    }
    ensure!(!errors.is_empty(), "No graphics adapter available");
    anyhow::bail!(
        "Could not initialize viewport device: {}",
        errors.join(", ")
    )
}

impl Renderer {
    pub async fn new() -> Result<Self> {
        let (adapter, device, queue) = viewport_device().await?;
        let supported = [1, 2, 4, 8]
            .into_iter()
            .filter(|&s| {
                [COLOR, DEPTH].iter().all(|&f| {
                    adapter
                        .get_texture_format_features(f)
                        .flags
                        .sample_count_supported(s)
                })
            })
            .collect();
        let uniform_layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("Viewport uniforms"),
            entries: &[BindGroupLayoutEntry {
                binding: 0,
                visibility: ShaderStages::VERTEX,
                ty: BindingType::Buffer {
                    ty: BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let texture_layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("Skin atlas"),
            entries: &[
                BindGroupLayoutEntry {
                    binding: 0,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Texture {
                        sample_type: TextureSampleType::Float { filterable: true },
                        view_dimension: TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                BindGroupLayoutEntry {
                    binding: 1,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Sampler(SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: Some("Viewport pipeline"),
            bind_group_layouts: &[Some(&uniform_layout), Some(&texture_layout)],
            immediate_size: 0,
        });
        let shader = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("Minecraft skin shader"),
            source: ShaderSource::Wgsl(include_str!("skin.wgsl").into()),
        });
        let uniform = device.create_buffer(&BufferDescriptor {
            label: Some("Camera and lighting"),
            size: std::mem::size_of::<Uniforms>() as u64,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let uniform_bind = device.create_bind_group(&BindGroupDescriptor {
            label: None,
            layout: &uniform_layout,
            entries: &[BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
        let sampler = device.create_sampler(&SamplerDescriptor::default());
        let grass_sampler = device.create_sampler(&SamplerDescriptor {
            address_mode_u: AddressMode::Repeat,
            address_mode_v: AddressMode::Repeat,
            ..Default::default()
        });
        let linear = device.create_sampler(&SamplerDescriptor {
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            ..Default::default()
        });
        let blit_pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("Linear viewport blit"),
            layout: Some(&layout),
            vertex: VertexState {
                module: &shader,
                entry_point: Some("blit_vs"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(FragmentState {
                module: &shader,
                entry_point: Some("blit_fs"),
                compilation_options: Default::default(),
                targets: &[Some(ColorTargetState {
                    format: COLOR,
                    blend: None,
                    write_mask: ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let mut renderer = Self {
            device,
            queue,
            texture_layout,
            layout,
            shader,
            sampler,
            grass_sampler,
            linear,
            blit_pipeline,
            uniform,
            uniform_bind,
            pipelines: HashMap::new(),
            supported,
            targets: None,
            textures: [None, None, None],
            vertices: None,
        };
        let grass = image::load_from_memory_with_format(
            include_bytes!("../assets/grass.png"),
            image::ImageFormat::Png,
        )?
        .into_rgba8();
        renderer.upload(2, &grass)?;
        Ok(renderer)
    }

    fn upload(&mut self, slot: usize, pixels: &RgbaImage) -> Result<()> {
        let size = [pixels.width(), pixels.height()];
        let limit = self.device.limits().max_texture_dimension_2d;
        ensure!(
            size.iter().all(|&d| d > 0 && d <= limit),
            "Texture dimensions exceed adapter limits"
        );
        if self.textures[slot].as_ref().is_none_or(|a| a.size != size) {
            let texture = self.device.create_texture(&TextureDescriptor {
                label: Some("Pixel atlas"),
                size: extent(size),
                dimension: TextureDimension::D2,
                mip_level_count: 1,
                sample_count: 1,
                format: COLOR,
                usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let view = texture.create_view(&Default::default());
            let sampler = if slot == 2 {
                &self.grass_sampler
            } else {
                &self.sampler
            };
            let bind = self.device.create_bind_group(&BindGroupDescriptor {
                label: Some("Pixel atlas"),
                layout: &self.texture_layout,
                entries: &[
                    BindGroupEntry {
                        binding: 0,
                        resource: BindingResource::TextureView(&view),
                    },
                    BindGroupEntry {
                        binding: 1,
                        resource: BindingResource::Sampler(sampler),
                    },
                ],
            });
            self.textures[slot] = Some(Atlas {
                pixels: Vec::new(),
                size,
                texture,
                bind,
            });
        }
        let atlas = self.textures[slot].as_mut().unwrap();
        if atlas.pixels == *pixels.as_raw() {
            return Ok(());
        }
        atlas.pixels.clone_from(pixels.as_raw());
        self.queue.write_texture(
            atlas.texture.as_image_copy(),
            pixels,
            TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(size[0] * 4),
                rows_per_image: None,
            },
            extent(size),
        );
        Ok(())
    }

    fn pipeline(&self, samples: u32, back_faces: bool) -> RenderPipeline {
        const ATTRIBUTES: [VertexAttribute; 4] =
            vertex_attr_array![0=>Float32x3,1=>Float32x2,2=>Float32x3,3=>Float32x4];
        self.device
            .create_render_pipeline(&RenderPipelineDescriptor {
                label: Some("Skin editor"),
                layout: Some(&self.layout),
                vertex: VertexState {
                    module: &self.shader,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[Some(VertexBufferLayout {
                        array_stride: std::mem::size_of::<Vertex>() as u64,
                        step_mode: VertexStepMode::Vertex,
                        attributes: &ATTRIBUTES,
                    })],
                },
                primitive: PrimitiveState {
                    cull_mode: Some(if back_faces {
                        wgpu::Face::Front
                    } else {
                        wgpu::Face::Back
                    }),
                    ..Default::default()
                },
                depth_stencil: Some(DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: MultisampleState {
                    count: samples,
                    ..Default::default()
                },
                fragment: Some(FragmentState {
                    module: &self.shader,
                    entry_point: Some("fs"),
                    compilation_options: Default::default(),
                    targets: &[Some(ColorTargetState {
                        format: COLOR,
                        blend: Some(BlendState::ALPHA_BLENDING),
                        write_mask: ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
    }

    pub fn render(&mut self, scene: &Scene<'_>, size: [u32; 2]) -> Result<RgbaImage> {
        let limit = self.device.limits().max_texture_dimension_2d;
        ensure!(
            size.iter().all(|&d| d > 0 && d <= limit),
            "Unsupported viewport size"
        );
        let opts = scene.options;
        let percent = opts.resolution_percent.clamp(50, 200);
        let scale =
            (f64::from(percent) / 100.).min(f64::from(limit) / f64::from(size[0].max(size[1])));
        let gpu_size = size.map(|d| (f64::from(d) * scale).round_ties_even().max(1.) as u32);
        let stride = (size[0] * 4).next_multiple_of(COPY_BYTES_PER_ROW_ALIGNMENT);
        ensure!(
            stride as u64 * size[1] as u64 <= self.device.limits().max_buffer_size,
            "Viewport readback exceeds adapter limits"
        );
        self.upload(0, scene.image)?;
        if let Some((_, image, _)) = scene.accessory {
            self.upload(1, image)?;
        }
        let samples = self
            .supported
            .iter()
            .copied()
            .filter(|&s| s <= opts.samples)
            .max()
            .unwrap_or(1);
        for back_faces in [false, true] {
            if !self.pipelines.contains_key(&(samples, back_faces)) {
                let pipeline = self.pipeline(samples, back_faces);
                self.pipelines.insert((samples, back_faces), pipeline);
            }
        }
        if self
            .targets
            .as_ref()
            .is_none_or(|t| t.size != gpu_size || t.viewport != size || t.samples != samples)
        {
            self.targets = Some(Targets::new(self, gpu_size, size, samples));
        }

        let ambient = daylight(opts.level);
        let background_light = if opts.lighting && opts.surroundings {
            ambient
        } else {
            1.
        };
        let angle = if scene.hand().is_some() {
            Mat4::from_rotation_y(opts.angle.to_radians())
        } else {
            Mat4::IDENTITY
        };
        let lights = [Vec3::new(0.2, 1., -0.7), Vec3::new(-0.2, 1., 0.7)]
            .map(|v| angle.transform_vector3(v.normalize()).extend(0.).to_array());
        let uniforms = Uniforms {
            vp: scene.vp(size).to_cols_array_2d(),
            lights,
            environment: [
                ambient,
                if scene.hand().is_some() { 1. } else { -1. },
                background_light,
                0.,
            ],
        };
        self.queue
            .write_buffer(&self.uniform, 0, bytemuck::bytes_of(&uniforms));

        let mut faces = scene.faces();
        faces.retain(|f| !f.pick_only);
        let eye = scene.view().inverse().transform_point3(Vec3::ZERO);
        let mut meshes: Vec<_> = faces
            .chunk_by(|a, b| a.texture == b.texture && a.part == b.part)
            .map(|mesh| {
                let transparent = scene.transparent_mesh(&mesh[0]);
                let distance = if transparent {
                    let center =
                        mesh.iter().flat_map(|f| f.quad.p).sum::<Vec3>() / (4 * mesh.len()) as f32;
                    eye.distance_squared(center)
                } else {
                    0.
                };
                (mesh, transparent, distance)
            })
            .collect();
        // Preserve the part's original submission order, including trimmed voxel
        // walls. Transparent meshes render back faces and then front faces.
        meshes.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| b.2.total_cmp(&a.2)));
        let mut data = Vec::with_capacity(faces.len() * 6);
        let mut batches: Vec<(usize, Range<u32>, bool)> = Vec::new();
        for (mesh, transparent, _) in meshes {
            let start = data.len() as u32;
            for face in mesh {
                let normal = face.quad.normal().to_array();
                let surface = if face.texture == 2 {
                    1.
                } else if face.masked {
                    -1.
                } else {
                    0.
                };
                let material = [
                    u8::from(face.shaded) as f32,
                    u8::from(face.solid) as f32,
                    if face.ghost { 0.25 } else { 1. },
                    surface,
                ];
                for i in [0, 1, 2, 2, 3, 0] {
                    data.push(Vertex {
                        position: face.quad.p[i].to_array(),
                        uv: face.quad.uv[i].to_array(),
                        normal,
                        material,
                    });
                }
            }
            let range = start..data.len() as u32;
            if transparent {
                batches.push((mesh[0].texture, range.clone(), true));
            }
            batches.push((mesh[0].texture, range, false));
        }
        let bytes = bytemuck::cast_slice(&data);
        ensure!(
            bytes.len() as u64 <= self.device.limits().max_buffer_size,
            "Model geometry exceeds adapter limits"
        );
        if self
            .vertices
            .as_ref()
            .is_none_or(|b| b.size() < bytes.len() as u64)
        {
            self.vertices = Some(self.device.create_buffer(&BufferDescriptor {
                label: Some("Skin meshes"),
                size: (bytes.len() as u64).max(4),
                usage: BufferUsages::VERTEX | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }
        let vertices = self.vertices.as_ref().unwrap();
        if !bytes.is_empty() {
            self.queue.write_buffer(vertices, 0, bytes);
        }
        let targets = self.targets.as_ref().unwrap();
        let mut encoder = self
            .device
            .create_command_encoder(&CommandEncoderDescriptor {
                label: Some("Viewport"),
            });
        let [r, g, b, a] = opts.background;
        let clear = Color {
            r: (r * background_light) as f64,
            g: (g * background_light) as f64,
            b: (b * background_light) as f64,
            a: a as f64,
        };
        {
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some("Draw character"),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: targets.multisampled.as_ref().unwrap_or(&targets.color_view),
                    depth_slice: None,
                    resolve_target: targets.multisampled.as_ref().map(|_| &targets.color_view),
                    ops: Operations {
                        load: LoadOp::Clear(clear),
                        store: StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
                    view: &targets.depth,
                    depth_ops: Some(Operations {
                        load: LoadOp::Clear(1.),
                        store: StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });

            pass.set_bind_group(0, &self.uniform_bind, &[]);
            pass.set_vertex_buffer(0, vertices.slice(..));
            for (slot, range, back_faces) in batches {
                pass.set_pipeline(&self.pipelines[&(samples, back_faces)]);
                pass.set_bind_group(1, &self.textures[slot].as_ref().unwrap().bind, &[]);
                pass.draw(range, 0..1);
            }
        }
        let output = if let Some(blit) = &targets.blit {
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some("Scale resolved viewport"),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: &blit.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: Operations {
                        load: LoadOp::Clear(Color::TRANSPARENT),
                        store: StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.blit_pipeline);
            pass.set_bind_group(0, &self.uniform_bind, &[]);
            pass.set_bind_group(1, &blit.source, &[]);
            pass.draw(0..3, 0..1);
            &blit.output
        } else {
            &targets.color
        };
        encoder.copy_texture_to_buffer(
            output.as_image_copy(),
            TexelCopyBufferInfo {
                buffer: &targets.staging,
                layout: TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(targets.stride),
                    rows_per_image: None,
                },
            },
            extent(size),
        );
        self.queue.submit([encoder.finish()]);
        let slice = targets.staging.slice(..);
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        slice.map_async(MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
        self.device.poll(PollType::wait_indefinitely())?;
        rx.recv()??;
        let mut pixels = Vec::with_capacity((size[0] * size[1] * 4) as usize);
        for row in slice
            .get_mapped_range()?
            .chunks_exact(targets.stride as usize)
        {
            pixels.extend_from_slice(&row[..(size[0] * 4) as usize]);
        }
        targets.staging.unmap();
        RgbaImage::from_raw(size[0], size[1], pixels).context("Invalid GPU readback length")
    }
}
