mod world;

use crate::{Scene, daylight::OverworldLight, scene::daylight, world::world_atlas};
use anyhow::{Context, Result, ensure};
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};
use image::RgbaImage;
use std::ops::Range;
use wgpu::*;
use world::WorldRenderer;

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
    floor_vp: [[f32; 4]; 4],
    normal_to_world: [[f32; 4]; 4],
    environment: [f32; 4],
    skin_light: [f32; 4],
}

fn extent([width, height]: [u32; 2]) -> Extent3d {
    Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    }
}

fn color_attachment(view: &TextureView, clear: Color) -> RenderPassColorAttachment<'_> {
    RenderPassColorAttachment {
        view,
        depth_slice: None,
        resolve_target: None,
        ops: Operations {
            load: LoadOp::Clear(clear),
            store: StoreOp::Store,
        },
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
    color: Texture,
    color_view: TextureView,
    depth: TextureView,
    staging: Buffer,
    stride: u32,
}

impl Targets {
    fn new(renderer: &Renderer, size: [u32; 2], viewport: [u32; 2]) -> Self {
        let color = renderer.texture(
            "Viewport RGBA",
            size,
            COLOR,
            TextureUsages::RENDER_ATTACHMENT
                | TextureUsages::TEXTURE_BINDING
                | TextureUsages::COPY_SRC,
        );
        let color_view = color.create_view(&Default::default());
        let depth = renderer
            .texture(
                "Viewport depth",
                size,
                DEPTH,
                TextureUsages::RENDER_ATTACHMENT,
            )
            .create_view(&Default::default());
        let blit = (size != viewport).then(|| {
            let output = renderer.texture(
                "Display-resolution viewport",
                viewport,
                COLOR,
                TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
            );
            BlitTarget {
                view: output.create_view(&Default::default()),
                output,
                source: renderer.texture_bind("Resolved viewport", &color_view, &renderer.linear),
            }
        });
        let stride = (viewport[0] * 4).next_multiple_of(COPY_BYTES_PER_ROW_ALIGNMENT);
        let staging = renderer.device.create_buffer(&BufferDescriptor {
            label: Some("Viewport readback"),
            size: stride as u64 * viewport[1] as u64,
            usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        Self {
            viewport,
            blit,
            size,
            color,
            color_view,
            depth,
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
    sampler: Sampler,
    grass_sampler: Sampler,
    linear: Sampler,
    blit_pipeline: RenderPipeline,
    uniform: Buffer,
    uniform_bind: BindGroup,
    pipelines: [RenderPipeline; 2],
    targets: Option<Targets>,
    textures: [Option<Atlas>; 5],
    world: WorldRenderer,
    vertices: Option<Buffer>,
}

async fn viewport_device() -> Result<(Device, Queue)> {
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
        let adapter_limits = adapter.limits();
        let mut required_limits =
            Limits::downlevel_defaults().using_resolution(adapter_limits.clone());
        required_limits.max_buffer_size = adapter_limits.max_buffer_size;
        let result = adapter
            .request_device(&DeviceDescriptor {
                label: Some("AE Skin 3D viewport"),
                required_limits,
                // Scene buffers can be much larger than a normal editor frame.
                // Favor smaller allocator pools when returning to a small scene.
                memory_hints: MemoryHints::MemoryUsage,
                ..Default::default()
            })
            .await;
        match result {
            Ok(pair) => return Ok(pair),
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
        let (device, queue) = viewport_device().await?;
        let uniform_layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("Viewport uniforms"),
            entries: &[BindGroupLayoutEntry {
                binding: 0,
                visibility: ShaderStages::VERTEX_FRAGMENT,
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
        let pipelines =
            [false, true].map(|back_faces| Self::pipeline(&device, &layout, &shader, back_faces));
        let world = WorldRenderer::new(&device, &layout, &uniform_layout);
        let mut renderer = Self {
            device,
            queue,
            texture_layout,
            sampler,
            grass_sampler,
            linear,
            blit_pipeline,
            uniform,
            uniform_bind,
            pipelines,
            targets: None,
            textures: [None, None, None, None, None],
            world,
            vertices: None,
        };
        let grass = image::DynamicImage::from_decoder(image::codecs::png::PngDecoder::new(
            std::io::Cursor::new(include_bytes!("../assets/grass.png")),
        )?)?
        .into_rgba8();
        renderer.upload(2, &grass)?;
        Ok(renderer)
    }

    fn texture(
        &self,
        label: &str,
        size: [u32; 2],
        format: TextureFormat,
        usage: TextureUsages,
    ) -> Texture {
        self.device.create_texture(&TextureDescriptor {
            label: Some(label),
            size: extent(size),
            dimension: TextureDimension::D2,
            format,
            sample_count: 1,
            mip_level_count: 1,
            usage,
            view_formats: &[],
        })
    }

    fn texture_bind(&self, label: &str, view: &TextureView, sampler: &Sampler) -> BindGroup {
        self.device.create_bind_group(&BindGroupDescriptor {
            label: Some(label),
            layout: &self.texture_layout,
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: BindingResource::TextureView(view),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: BindingResource::Sampler(sampler),
                },
            ],
        })
    }

    fn upload(&mut self, slot: usize, pixels: &RgbaImage) -> Result<()> {
        let size = [pixels.width(), pixels.height()];
        let limit = self.device.limits().max_texture_dimension_2d;
        ensure!(
            size.iter().all(|&d| d > 0 && d <= limit),
            "Texture dimensions exceed adapter limits"
        );
        if self.textures[slot].as_ref().is_none_or(|a| a.size != size) {
            let texture = self.texture(
                "Pixel atlas",
                size,
                COLOR,
                TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            );
            let view = texture.create_view(&Default::default());
            let sampler = if slot == 2 {
                &self.grass_sampler
            } else {
                &self.sampler
            };
            let bind = self.texture_bind("Pixel atlas", &view, sampler);
            self.textures[slot] = Some(Atlas {
                pixels: Vec::new(),
                size,
                texture,
                bind,
            });
        }
        let atlas = self.textures[slot].as_mut().unwrap();
        // Only the editable skin and cape need a previous frame for comparison.
        // The static world sheets are already stored in the shared atlas.
        if slot < 2 {
            if atlas.pixels == *pixels.as_raw() {
                return Ok(());
            }
            atlas.pixels.clone_from(pixels.as_raw());
        }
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

    fn pipeline(
        device: &Device,
        layout: &PipelineLayout,
        shader: &ShaderModule,
        back_faces: bool,
    ) -> RenderPipeline {
        const ATTRIBUTES: [VertexAttribute; 4] =
            vertex_attr_array![0=>Float32x3,1=>Float32x2,2=>Float32x3,3=>Float32x4];
        device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("Skin editor"),
            layout: Some(layout),
            vertex: VertexState {
                module: shader,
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
            multisample: Default::default(),
            fragment: Some(FragmentState {
                module: shader,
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
        self.render_with_format(scene, size, false)
    }

    pub fn render_bgra(&mut self, scene: &Scene<'_>, size: [u32; 2]) -> Result<RgbaImage> {
        self.render_with_format(scene, size, true)
    }

    /// Release scene geometry even when the viewport is hidden and no further
    /// render is scheduled.
    pub fn clear_world(&mut self) {
        self.world.clear();
    }

    /// Keep the device and pipelines ready, but give back the large buffers
    /// when switching to the texture sheet or detaching the 3D preview.
    pub fn release_viewport(&mut self) {
        self.clear_world();
        self.targets = None;
        self.vertices = None;
        self.textures[0] = None;
        self.textures[1] = None;
        self.textures[3] = None;
        self.textures[4] = None;
    }

    fn render_with_format(
        &mut self,
        scene: &Scene<'_>,
        size: [u32; 2],
        bgra: bool,
    ) -> Result<RgbaImage> {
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
        } else {
            self.textures[1] = None;
        }
        if self
            .targets
            .as_ref()
            .is_none_or(|t| t.size != gpu_size || t.viewport != size)
        {
            self.targets = Some(Targets::new(self, gpu_size, size));
        }

        let mut ambient = daylight(opts.level);
        let mut skin_light = [1.; 4];
        if let Some(world) = &scene.world {
            if self.textures[3].is_none() {
                let sky = image::load_from_memory_with_format(
                    include_bytes!("../assets/world-sky.png"),
                    image::ImageFormat::Png,
                )?
                .into_rgba8();
                self.upload(4, &sky)?;
                self.upload(3, world_atlas())?;
            }
            let light = OverworldLight::at(world.ticks);
            self.world
                .prepare(&self.device, &self.queue, scene, &light, size, bgra)?;
            if world.locked {
                let (sky, block) = world.mesh.light_at(scene.player_eye().to_array());
                skin_light = Vec3::from_array(light.lightmap(sky, block))
                    .extend(1.)
                    .to_array();
                ambient = 1.;
            }
        } else {
            self.clear_world();
        }
        let background_light = if opts.lighting && opts.surroundings {
            ambient
        } else {
            1.
        };
        let first_person_floor = scene.hand().is_some() && scene.world.is_none() && opts.grass;
        let uniforms = Uniforms {
            vp: scene.vp(size).to_cols_array_2d(),
            floor_vp: if first_person_floor {
                scene.world_to_clip(size)
            } else {
                Mat4::IDENTITY
            }
            .to_cols_array_2d(),
            normal_to_world: Mat4::from_mat3(scene.normal_to_world()).to_cols_array_2d(),
            skin_light,
            environment: [
                ambient,
                background_light,
                if bgra { 1. } else { 0. },
                if first_person_floor { 1. } else { 0. },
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
                let normal = face.normal.to_array();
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
        let required = (bytes.len() as u64).max(4);
        ensure!(
            required <= self.device.limits().max_buffer_size,
            "Model geometry exceeds adapter limits"
        );
        // An HD skin with extruded layers can need much more space than
        // subsequent models. Allow ordinary editing to reuse the buffer.
        if self
            .vertices
            .as_ref()
            .is_none_or(|b| b.size() < required || b.size() > (4 * required).max(1024 * 1024))
        {
            self.vertices = Some(self.device.create_buffer(&BufferDescriptor {
                label: Some("Skin meshes"),
                size: required,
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
            r: ((if bgra { b } else { r }) * background_light) as f64,
            g: (g * background_light) as f64,
            b: ((if bgra { r } else { b }) * background_light) as f64,
            a: a as f64,
        };
        if scene.world.is_some() {
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some("Draw Overworld"),
                color_attachments: &[Some(color_attachment(&targets.color_view, clear))],
                depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
                    view: &targets.depth,
                    depth_ops: Some(Operations {
                        load: LoadOp::Clear(1.),
                        store: StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            self.world.draw(
                &mut pass,
                &self.textures[3].as_ref().unwrap().bind,
                &self.textures[4].as_ref().unwrap().bind,
            );
            if scene.hand().is_some() {
                self.world
                    .draw_translucent(&mut pass, &self.textures[3].as_ref().unwrap().bind);
            }
        }
        {
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some("Draw character"),
                color_attachments: &[Some(RenderPassColorAttachment {
                    ops: Operations {
                        load: if scene.world.is_some() {
                            LoadOp::Load
                        } else {
                            LoadOp::Clear(clear)
                        },
                        store: StoreOp::Store,
                    },
                    ..color_attachment(&targets.color_view, clear)
                })],
                depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
                    view: &targets.depth,
                    depth_ops: Some(Operations {
                        load: if scene.world.is_some() && scene.hand().is_none() {
                            LoadOp::Load
                        } else {
                            LoadOp::Clear(1.)
                        },
                        store: StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });

            pass.set_bind_group(0, &self.uniform_bind, &[]);
            pass.set_vertex_buffer(0, vertices.slice(..));
            for (slot, range, back_faces) in batches {
                pass.set_pipeline(&self.pipelines[usize::from(back_faces)]);
                pass.set_bind_group(1, &self.textures[slot].as_ref().unwrap().bind, &[]);
                pass.draw(range, 0..1);
            }
            if scene.world.is_some() && scene.hand().is_none() {
                self.world
                    .draw_translucent(&mut pass, &self.textures[3].as_ref().unwrap().bind);
            }
        }
        let output = if let Some(blit) = &targets.blit {
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some("Scale resolved viewport"),
                color_attachments: &[Some(color_attachment(&blit.view, Color::TRANSPARENT))],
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
        let row_bytes = (size[0] * 4) as usize;
        let total = row_bytes * size[1] as usize;
        let mapped = slice.get_mapped_range()?;
        let pixels = if targets.stride as usize == row_bytes {
            mapped[..total].to_vec()
        } else {
            let mut pixels = Vec::with_capacity(total);
            for row in mapped.chunks_exact(targets.stride as usize) {
                pixels.extend_from_slice(&row[..row_bytes]);
            }
            pixels
        };
        drop(mapped);
        targets.staging.unmap();
        let mut image =
            RgbaImage::from_raw(size[0], size[1], pixels).context("Invalid GPU readback length")?;
        if scene.hand().is_some() {
            crosshair(&mut image);
        }
        Ok(image)
    }
}

/// The 26.3 HUD sprite has a nine-texel cross centered in a 15×15 cell.
/// Compose at native GUI resolution after supersampling and invert the visible
/// background channels, as RenderPipelines.CROSSHAIR does for its white texels.
fn crosshair(image: &mut RgbaImage) {
    let (width, height) = image.dimensions();
    let scale = (width / 320).min(height / 240).max(1) as i32;
    let [cx, cy] = [width, height].map(|size| {
        let gui = size.div_ceil(scale as u32) as i32;
        ((gui - 15) / 2 + 7) * scale
    });
    let mut invert = |left: i32, top: i32, w: i32, h: i32| {
        for y in top.max(0)..(top + h).min(height as i32) {
            for x in left.max(0)..(left + w).min(width as i32) {
                let pixel = image.get_pixel_mut(x as u32, y as u32);
                for c in &mut pixel.0[..3] {
                    *c = 255 - *c;
                }
                pixel.0[3] = 255;
            }
        }
    };
    invert(cx - 4 * scale, cy, 9 * scale, scale);
    invert(cx, cy - 4 * scale, scale, 4 * scale);
    invert(cx, cy + scale, scale, 4 * scale);
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn crosshair_inverts_its_exact_native_hud_pixels_at_each_gui_scale() {
        for (w, h, scale, cx, cy) in [(129, 129, 1, 64, 64), (640, 480, 2, 318, 238)] {
            let base = RgbaImage::from_fn(w, h, |x, y| Rgba([x as u8, y as u8, 127, 73]));
            let mut hud = base.clone();
            crosshair(&mut hud);
            for (x, y, pixel) in hud.enumerate_pixels() {
                let dx = (x as i32 - cx).div_euclid(scale);
                let dy = (y as i32 - cy).div_euclid(scale);
                let [r, g, b, a] = base[(x, y)].0;
                let expected = if (dx == 0 && dy.abs() <= 4) || (dy == 0 && dx.abs() <= 4) {
                    [255 - r, 255 - g, 255 - b, 255]
                } else {
                    [r, g, b, a]
                };
                assert_eq!(pixel.0, expected, "({x}, {y})");
            }
        }
        let mut tiny = RgbaImage::new(1, 1);
        crosshair(&mut tiny);
        assert_eq!(tiny[(0, 0)].0, [255; 4]);
    }
}
