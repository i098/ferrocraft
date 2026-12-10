//! Opaque chunk draws spread over several devices of a software adapter.
//!
//! Lavapipe shades vertices and sets up triangles for a whole device on one queue thread, so at
//! large view distances the opaque world pass waits on one core (issue #1136). Each worker device
//! owns a share of the chunk meshes and draws them on its own queue thread into its own color and
//! depth target. The main thread then reads the targets back, keeps the nearest fragment of each
//! pixel, and the main device draws that color, with its depth, where the opaque chunks would have
//! drawn.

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
    /// Depth 1.0 everywhere, copied over `depth` before each frame: on lavapipe a copy costs less
    /// than a depth clear in the pass, which the rasterizer threads do tile by tile.
    far: wgpu::Texture,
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
    /// The nearest worker fragment of each pixel, on the main device.
    color: wgpu::Texture,
    depth: wgpu::Texture,
    /// Upload rows of `color`, then of `depth`, as `Worker::readback`.
    merged: wgpu::Buffer,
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
        let count = worker_count();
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
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }),
        });
        let composite_pipe = composite_pipeline(main, &composite_layout, format);
        let (color, depth, merged, composite_group) =
            composite_targets(main, &composite_layout, format, size);
        Some(Split {
            workers,
            format,
            size,
            row: row_bytes(size.0),
            composite_layout,
            composite_pipe,
            color,
            depth,
            merged,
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
            (w.color, w.depth, w.far, w.readback) =
                worker_targets(&w.device, &w.queue, self.format, size);
        }
        (self.color, self.depth, self.merged, self.composite_group) =
            composite_targets(main, &self.composite_layout, self.format, size);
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
            .map(|w| {
                let mut enc = w.device.create_command_encoder(&Default::default());
                enc.copy_texture_to_texture(
                    w.far.as_image_copy(),
                    w.depth.as_image_copy(),
                    extent(self.size.0, self.size.1),
                );
                enc
            })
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
                    extent(width, height),
                );
            }
            w.queue.submit([enc.finish()]);
            w.readback.slice(..).map_async(wgpu::MapMode::Read, |_| ());
        }
    }

    /// Waits for the workers, keeps the nearest of their fragments for each pixel, and uploads
    /// that color and depth to the main device.
    pub(super) fn collect(&self, main: &wgpu::Device, queue: &wgpu::Queue) {
        for w in &self.workers {
            w.device.poll(wgpu::Maintain::Wait);
        }
        let half = u64::from(self.row * self.size.1);
        {
            let views: Vec<_> = self
                .workers
                .iter()
                .map(|w| w.readback.slice(..).get_mapped_range())
                .collect();
            let parts: Vec<&[u8]> = views.iter().map(|v| &v[..]).collect();
            let out = wgpu::BufferSize::new(2 * half)
                .and_then(|size| queue.write_buffer_with(&self.merged, 0, size));
            if let Some(mut out) = out {
                let (color, depth) = out.split_at_mut(half as usize);
                // One thread per band of rows: one thread alone takes several ms for a frame.
                let band = (self.row * self.size.1.div_ceil(BANDS)) as usize;
                std::thread::scope(|s| {
                    for (b, (c, d)) in color
                        .chunks_mut(band)
                        .zip(depth.chunks_mut(band))
                        .enumerate()
                    {
                        let parts = &parts;
                        s.spawn(move || merge(b * band, half as usize, parts, c, d));
                    }
                });
            }
        }
        for w in &self.workers {
            w.readback.unmap();
        }
        let mut enc = main.create_command_encoder(&Default::default());
        for (part, texture) in [&self.color, &self.depth].into_iter().enumerate() {
            enc.copy_buffer_to_texture(
                wgpu::TexelCopyBufferInfo {
                    buffer: &self.merged,
                    layout: self.layout(part as u64 * half),
                },
                wgpu::TexelCopyTextureInfo {
                    texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                extent(self.size.0, self.size.1),
            );
        }
        queue.submit([enc.finish()]);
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
        // Lavapipe has one rasterizer per instance, shared by its devices: a worker on the
        // caller's instance waits for the scenes of the other workers (issue #1143).
        let info = adapter.get_info();
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: info.backend.into(),
            ..Default::default()
        });
        let adapter = instance
            .enumerate_adapters(info.backend.into())
            .into_iter()
            .find(|a| a.get_info() == info)?;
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
        let (color, depth, far, readback) = worker_targets(&device, &queue, format, size);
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
            far,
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
                        // `merge` takes a color only where the depth is below 1.0, so stale colors
                        // need no clear; on lavapipe a clear costs a pass over every tile.
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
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

fn extent(width: u32, height: u32) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    }
}

/// Bands of rows that `Split::collect` merges in parallel.
const BANDS: u32 = 8;

/// Keeps the nearest fragment of each pixel of one band over the worker readbacks `parts`, the
/// earlier worker on a tie. `start` is the band's byte offset in the color rows, `half` the
/// offset of the depth rows; a pixel no worker drew keeps depth 1.
fn merge(start: usize, half: usize, parts: &[&[u8]], color: &mut [u8], depth: &mut [u8]) {
    let color: &mut [u32] = bytemuck::cast_slice_mut(color);
    let depth: &mut [f32] = bytemuck::cast_slice_mut(depth);
    color.fill(0);
    depth.fill(1.0);
    let len = 4 * color.len();
    for part in parts {
        let c: &[u32] = bytemuck::cast_slice(&part[start..start + len]);
        let d: &[f32] = bytemuck::cast_slice(&part[half + start..half + start + len]);
        for (((out_c, out_d), &c), &d) in color.iter_mut().zip(depth.iter_mut()).zip(c).zip(d) {
            if d < *out_d {
                *out_d = d;
                *out_c = c;
            }
        }
    }
}

fn texture(
    device: &wgpu::Device,
    size: (u32, u32),
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: extent(size.0, size.1),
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
    queue: &wgpu::Queue,
    format: wgpu::TextureFormat,
    size: (u32, u32),
) -> (wgpu::Texture, wgpu::Texture, wgpu::Texture, wgpu::Buffer) {
    let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC;
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("worker readback"),
        size: 2 * u64::from(row_bytes(size.0) * size.1),
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let far = texture(device, size, DEPTH, usage);
    let mut enc = device.create_command_encoder(&Default::default());
    enc.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: None,
        color_attachments: &[],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: &far.create_view(&Default::default()),
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Clear(1.0),
                store: wgpu::StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        timestamp_writes: None,
        occlusion_query_set: None,
    });
    queue.submit([enc.finish()]);
    (
        texture(device, size, format, usage),
        texture(device, size, DEPTH, usage | wgpu::TextureUsages::COPY_DST),
        far,
        readback,
    )
}

fn composite_targets(
    main: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    format: wgpu::TextureFormat,
    size: (u32, u32),
) -> (wgpu::Texture, wgpu::Texture, wgpu::Buffer, wgpu::BindGroup) {
    let usage = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST;
    let color = texture(main, size, format, usage);
    // Depth32Float bytes, read as plain floats: a buffer cannot be copied into a depth texture.
    let depth = texture(main, size, wgpu::TextureFormat::R32Float, usage);
    let merged = main.create_buffer(&wgpu::BufferDescriptor {
        label: Some("merged worker targets"),
        size: 2 * u64::from(row_bytes(size.0) * size.1),
        usage: wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let color_view = color.create_view(&Default::default());
    let depth_view = depth.create_view(&Default::default());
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
    (color, depth, merged, group)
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
@group(0) @binding(0) var color: texture_2d<f32>;
@group(0) @binding(1) var depth: texture_2d<f32>;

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
    let d = textureLoad(depth, xy, 0).r;
    if (d >= 1.0) {
        discard;
    }
    return Out(textureLoad(color, xy, 0), d);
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

/// Worker devices for this host: one per 12 cores, at most 8, or `FERROCRAFT_WORLD_DEVICES`.
fn worker_count() -> usize {
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    std::env::var("FERROCRAFT_WORLD_DEVICES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(cores / 12)
        .min(8)
}

/// Limits the llvmpipe rasterizer threads of each device when the world pass splits. Each worker
/// has its own rasterizer, and 8 rasterizers of the default 32 threads take more CPU per frame
/// for less fps (issue #1143). A value already set wins. Call before other threads start: it sets
/// a process environment variable.
pub fn limit_raster_threads() {
    if worker_count() >= 2 && std::env::var_os("LP_NUM_THREADS").is_none() {
        // shortcut: 8 measured best (vs 4, 12, 32) on a 96-thread host; measure again on other hosts.
        std::env::set_var("LP_NUM_THREADS", "8");
    }
}

#[cfg(test)]
mod tests {
    /// One worker readback of `pixels`, as words: color rows, then depth rows.
    fn part(pixels: &[(u32, f32)]) -> Vec<u32> {
        let color = pixels.iter().map(|p| p.0);
        color.chain(pixels.iter().map(|p| p.1.to_bits())).collect()
    }

    /// Merges the band of two pixels at byte offset `start` of `parts`.
    fn merge(start: usize, parts: &[Vec<u32>]) -> ([u32; 2], [f32; 2]) {
        let parts: Vec<&[u8]> = parts.iter().map(|p| bytemuck::cast_slice(p)).collect();
        let (mut color, mut depth) = ([0u32; 2], [0f32; 2]);
        super::merge(
            start,
            16,
            &parts,
            bytemuck::cast_slice_mut(&mut color),
            bytemuck::cast_slice_mut(&mut depth),
        );
        (color, depth)
    }

    #[test]
    fn merge_keeps_the_nearest_fragment_and_the_first_worker_on_a_tie() {
        let a = part(&[(1, 0.5), (1, 1.0), (1, 0.3), (1, 0.7)]);
        let b = part(&[(2, 0.4), (2, 1.0), (2, 0.3), (2, 0.2)]);
        let parts = [a, b];
        assert_eq!(merge(0, &parts), ([2, 0], [0.4, 1.0]));
        assert_eq!(merge(8, &parts), ([1, 2], [0.3, 0.2]));
    }
}
