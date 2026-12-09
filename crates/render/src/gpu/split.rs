//! Opaque chunk draws spread over several devices of a software adapter.
//!
//! Lavapipe shades vertices and sets up triangles for a whole device on one queue thread, so at
//! large view distances the opaque world pass waits on one core (issue #1136). Each worker device
//! owns a share of the chunk meshes and draws them on its own queue thread into its own color and
//! depth target. The main device then copies the targets back and keeps the nearest fragment of
//! each pixel, with its depth, where the opaque chunks would have drawn.

use super::{
    bind_group, create_atlas_texture, draw_sections, world_layout, OpaqueDraw, DEPTH, WORLD_ATTRS,
};
use crate::assets::Atlas;
use crate::mesh::Vertex;

/// A device that draws a share of the opaque chunks.
struct Worker {
    device: wgpu::Device,
    queue: wgpu::Queue,
    layout: wgpu::BindGroupLayout,
    globals: wgpu::Buffer,
    sampler: wgpu::Sampler,
    atlas: wgpu::Texture,
    group: wgpu::BindGroup,
    pipe: wgpu::RenderPipeline,
    color: wgpu::Texture,
    depth: wgpu::Texture,
    /// Color rows, then depth rows, `row` bytes each.
    readback: wgpu::Buffer,
}

pub(super) struct Split {
    workers: Vec<Worker>,
    format: wgpu::TextureFormat,
    size: (u32, u32),
    /// Bytes per readback row: a pixel is 4 bytes in both targets, padded for buffer copies.
    row: u32,
    composite_layout: wgpu::BindGroupLayout,
    composite_pipe: wgpu::RenderPipeline,
    /// Worker `i`'s color and depth targets in layer `i`, on the main device.
    color: wgpu::Texture,
    depth: wgpu::Texture,
    composite_group: wgpu::BindGroup,
}

impl Split {
    /// Worker devices for a CPU adapter with enough cores; `None` keeps every draw on `main`.
    pub(super) fn new(
        adapter: &wgpu::Adapter,
        main: &wgpu::Device,
        format: wgpu::TextureFormat,
        atlas: &Atlas,
        levels: u32,
        size: (u32, u32),
    ) -> Option<Split> {
        if adapter.get_info().device_type != wgpu::DeviceType::Cpu {
            return None;
        }
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        let count = std::env::var("FERROCRAFT_WORLD_DEVICES")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(cores / 12)
            .min(8);
        if count < 2 {
            return None;
        }
        keep_freed_memory();
        let workers = (0..count)
            .map(|_| Worker::new(adapter, format, atlas, levels, size))
            .collect::<Option<Vec<_>>>()?;
        let composite_layout = main.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[0, 1].map(|binding| wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2Array,
                    multisampled: false,
                },
                count: None,
            }),
        });
        let composite_pipe = composite_pipeline(main, &composite_layout, format);
        let (color, depth, composite_group) =
            composite_targets(main, &composite_layout, format, size, count as u32);
        Some(Split {
            workers,
            format,
            size,
            row: row_bytes(size.0),
            composite_layout,
            composite_pipe,
            color,
            depth,
            composite_group,
        })
    }

    /// The device that owns the opaque mesh of chunk `key`.
    pub(super) fn device(&self, key: (i32, i32)) -> &wgpu::Device {
        &self.workers[self.worker_of(key)].device
    }

    fn worker_of(&self, (cx, cz): (i32, i32)) -> usize {
        // Neighbouring chunks go to different workers, so each gets a share of any view.
        (cx + 3 * cz).rem_euclid(self.workers.len() as i32) as usize
    }

    /// Follows a new target size.
    pub(super) fn resize(&mut self, main: &wgpu::Device, size: (u32, u32)) {
        if size == self.size {
            return;
        }
        self.size = size;
        self.row = row_bytes(size.0);
        for w in &mut self.workers {
            (w.color, w.depth, w.readback) = worker_targets(&w.device, self.format, size);
        }
        (self.color, self.depth, self.composite_group) = composite_targets(
            main,
            &self.composite_layout,
            self.format,
            size,
            self.workers.len() as u32,
        );
    }

    /// Rebuilds each worker's atlas, as `Renderer::set_mipmap_levels` does on the main device.
    pub(super) fn set_atlas(&mut self, atlas: &Atlas, levels: u32) {
        for w in &mut self.workers {
            w.atlas = create_atlas_texture(&w.device, &w.queue, atlas, levels);
            let view = w.atlas.create_view(&Default::default());
            w.group = bind_group(&w.device, &w.layout, &w.globals, &w.sampler, &view);
        }
    }

    /// The atlas textures and queues of the workers, for animated cells.
    pub(super) fn atlases(&self) -> impl Iterator<Item = (&wgpu::Queue, &wgpu::Texture)> {
        self.workers.iter().map(|w| (&w.queue, &w.atlas))
    }

    /// Starts the draws of `chunks` (near to far) on the workers; each worker keeps that order.
    pub(super) fn submit<'a>(
        &self,
        globals: &[u8],
        chunks: impl Iterator<Item = OpaqueDraw<'a>>,
        shown: impl Fn((i32, i32), usize) -> bool,
    ) {
        let mut encoders: Vec<_> = self
            .workers
            .iter()
            .map(|w| w.device.create_command_encoder(&Default::default()))
            .collect();
        {
            let mut passes: Vec<_> = self
                .workers
                .iter()
                .zip(&mut encoders)
                .map(|(w, enc)| w.begin(enc))
                .collect();
            for (key, mesh, sections) in chunks {
                draw_sections(&mut passes[self.worker_of(key)], mesh, sections, |sy| {
                    shown(key, sy)
                });
            }
        }
        let (width, height) = self.size;
        for (w, mut enc) in self.workers.iter().zip(encoders) {
            w.queue.write_buffer(&w.globals, 0, globals);
            for (i, (texture, aspect)) in [
                (&w.color, wgpu::TextureAspect::All),
                (&w.depth, wgpu::TextureAspect::DepthOnly),
            ]
            .into_iter()
            .enumerate()
            {
                enc.copy_texture_to_buffer(
                    wgpu::TexelCopyTextureInfo {
                        texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect,
                    },
                    wgpu::TexelCopyBufferInfo {
                        buffer: &w.readback,
                        layout: self.layout(i as u64 * u64::from(self.row * height)),
                    },
                    extent(width, height, 1),
                );
            }
            w.queue.submit([enc.finish()]);
            w.readback.slice(..).map_async(wgpu::MapMode::Read, |_| ());
        }
    }

    /// Waits for the workers and uploads their targets to the main device.
    pub(super) fn collect(&self, main: &wgpu::Queue) {
        let height = self.size.1;
        for (i, w) in self.workers.iter().enumerate() {
            w.device.poll(wgpu::Maintain::Wait);
            {
                let bytes = w.readback.slice(..).get_mapped_range();
                for (part, texture) in [&self.color, &self.depth].into_iter().enumerate() {
                    main.write_texture(
                        wgpu::TexelCopyTextureInfo {
                            texture,
                            mip_level: 0,
                            origin: wgpu::Origin3d {
                                x: 0,
                                y: 0,
                                z: i as u32,
                            },
                            aspect: wgpu::TextureAspect::All,
                        },
                        &bytes,
                        self.layout(part as u64 * u64::from(self.row * height)),
                        extent(self.size.0, height, 1),
                    );
                }
            }
            w.readback.unmap();
        }
    }

    fn layout(&self, offset: u64) -> wgpu::TexelCopyBufferLayout {
        wgpu::TexelCopyBufferLayout {
            offset,
            bytes_per_row: Some(self.row),
            rows_per_image: Some(self.size.1),
        }
    }

    /// Writes the nearest worker fragment of each pixel, color and depth, into `pass`.
    pub(super) fn draw<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) {
        pass.set_pipeline(&self.composite_pipe);
        pass.set_bind_group(0, &self.composite_group, &[]);
        pass.draw(0..3, 0..1);
    }
}

impl Worker {
    fn new(
        adapter: &wgpu::Adapter,
        format: wgpu::TextureFormat,
        atlas: &Atlas,
        levels: u32,
        size: (u32, u32),
    ) -> Option<Worker> {
        let (device, queue) =
            pollster::block_on(adapter.request_device(&Default::default(), None)).ok()?;
        let layout = world_layout(&device);
        let globals = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("worker globals"),
            size: std::mem::size_of::<super::Globals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sampler = device.create_sampler(&super::atlas_sampler());
        let atlas = create_atlas_texture(&device, &queue, atlas, levels);
        let view = atlas.create_view(&Default::default());
        let group = bind_group(&device, &layout, &globals, &sampler, &view);
        let pipe = opaque_pipeline(&device, &layout, format);
        let (color, depth, readback) = worker_targets(&device, format, size);
        Some(Worker {
            device,
            queue,
            layout,
            globals,
            sampler,
            atlas,
            group,
            pipe,
            color,
            depth,
            readback,
        })
    }

    fn begin(&self, enc: &mut wgpu::CommandEncoder) -> wgpu::RenderPass<'static> {
        let color = self.color.create_view(&Default::default());
        let depth = self.depth.create_view(&Default::default());
        let mut pass = enc
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &color,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            })
            .forget_lifetime();
        pass.set_pipeline(&self.pipe);
        pass.set_bind_group(0, &self.group, &[]);
        pass
    }
}

fn row_bytes(width: u32) -> u32 {
    (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
}

fn extent(width: u32, height: u32, layers: u32) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: layers,
    }
}

fn texture(
    device: &wgpu::Device,
    size: (u32, u32),
    layers: u32,
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: extent(size.0, size.1, layers),
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    })
}

fn worker_targets(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
    size: (u32, u32),
) -> (wgpu::Texture, wgpu::Texture, wgpu::Buffer) {
    let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC;
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("worker readback"),
        size: 2 * u64::from(row_bytes(size.0) * size.1),
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    (
        texture(device, size, 1, format, usage),
        texture(device, size, 1, DEPTH, usage),
        readback,
    )
}

fn composite_targets(
    main: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    format: wgpu::TextureFormat,
    size: (u32, u32),
    layers: u32,
) -> (wgpu::Texture, wgpu::Texture, wgpu::BindGroup) {
    let usage = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST;
    let color = texture(main, size, layers, format, usage);
    // Depth32Float bytes, read as plain floats: a buffer cannot be copied into a depth texture.
    let depth = texture(main, size, layers, wgpu::TextureFormat::R32Float, usage);
    let view = |t: &wgpu::Texture| {
        t.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        })
    };
    let (color_view, depth_view) = (view(&color), view(&depth));
    let group = main.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&color_view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&depth_view),
            },
        ],
    });
    (color, depth, group)
}

/// `Renderer`'s `opaque_pipe` on a worker device: the same shader, vertex layout and state.
fn opaque_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    format: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(include_str!("../shader.wgsl").into()),
    });
    let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: None,
        bind_group_layouts: &[layout],
        push_constant_ranges: &[],
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: Some(&pl),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_world"),
            compilation_options: Default::default(),
            buffers: &[wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<Vertex>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &WORLD_ATTRS,
            }],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_world"),
            compilation_options: Default::default(),
            targets: &[Some(format.into())],
        }),
        primitive: wgpu::PrimitiveState {
            cull_mode: Some(wgpu::Face::Back),
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH,
            depth_write_enabled: true,
            depth_compare: wgpu::CompareFunction::LessEqual,
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        multiview: None,
        cache: None,
    })
}

const COMPOSITE: &str = "
@group(0) @binding(0) var color: texture_2d_array<f32>;
@group(0) @binding(1) var depth: texture_2d_array<f32>;

struct Out {
    @location(0) color: vec4<f32>,
    @builtin(frag_depth) depth: f32,
};

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs(@builtin(position) pos: vec4<f32>) -> Out {
    let xy = vec2<i32>(pos.xy);
    var o = Out(vec4<f32>(0.0), 1.0);
    for (var l = 0; l < i32(textureNumLayers(depth)); l++) {
        let d = textureLoad(depth, xy, l, 0).r;
        if (d < o.depth) {
            o = Out(textureLoad(color, xy, l, 0), d);
        }
    }
    if (o.depth >= 1.0) {
        discard;
    }
    return o;
}
";

/// Draws the worker targets: depth tested like the chunks they hold, with no culling or blending.
fn composite_pipeline(
    main: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    format: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    let shader = main.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(COMPOSITE.into()),
    });
    let pl = main.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: None,
        bind_group_layouts: &[layout],
        push_constant_ranges: &[],
    });
    main.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: Some(&pl),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs"),
            compilation_options: Default::default(),
            targets: &[Some(format.into())],
        }),
        primitive: Default::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH,
            depth_write_enabled: true,
            depth_compare: wgpu::CompareFunction::LessEqual,
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        multiview: None,
        cache: None,
    })
}

/// Llvmpipe frees and reallocates its binned scenes every frame. With glibc's default trim, each
/// worker returns that memory to the kernel and faults it back in, and the page faults of all
/// workers wait on one process-wide lock: a worker then spends 40% of its time in the kernel.
fn keep_freed_memory() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: `mallopt` only sets allocator tunables; the values are valid for both parameters.
    unsafe {
        libc::mallopt(libc::M_TRIM_THRESHOLD, i32::MAX);
        libc::mallopt(libc::M_TOP_PAD, 256 << 20);
    }
}
