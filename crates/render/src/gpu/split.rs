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
use std::cell::Cell;

use crate::assets::Atlas;
use crate::mesh::Vertex;

/// A pixel box `[x0, y0, x1, y1)` of the target; empty when `x0 >= x1` or `y0 >= y1`.
type Rect = [u32; 4];

const EMPTY: Rect = [u32::MAX, u32::MAX, 0, 0];

fn is_empty(a: Rect) -> bool {
    a[0] >= a[2] || a[1] >= a[3]
}

/// Width in chunks of the square blocks that `Split::worker_of` hands out.
const BLOCK: i32 = 4;

/// Chunks at most this many chunks from the eye chunk draw on the main device: they cover most of
/// the window, and on a worker they make its screen box the whole window (issue #1153).
const NEAR: i32 = 2;

/// Chunk `key` is near the eye chunk `eye`, see [`NEAR`].
pub(super) fn near(key: (i32, i32), eye: (i32, i32)) -> bool {
    (key.0 - eye.0).abs().max((key.1 - eye.1).abs()) <= NEAR
}

fn union(a: Rect, b: Rect) -> Rect {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}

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
    /// The pixels this frame's draws can cover: only they are cleared, read back and merged.
    area: Cell<Rect>,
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
    /// The union of the worker areas: the only pixels `collect` uploads and `draw` composites.
    area: Cell<Rect>,
}

impl Split {
    /// Worker devices for a CPU adapter with enough cores, sized for `view_chunks`; `None` keeps
    /// every draw on `main`.
    pub(super) fn new(
        adapter: &wgpu::Adapter,
        main: &wgpu::Device,
        format: wgpu::TextureFormat,
        atlas: &Atlas,
        levels: u32,
        size: (u32, u32),
        view_chunks: u32,
    ) -> Option<Split> {
        if adapter.get_info().device_type != wgpu::DeviceType::Cpu {
            return None;
        }
        let count = worker_count(view_chunks);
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
            area: Cell::new(EMPTY),
        })
    }

    /// The worker device that owns the opaque mesh of chunk `key` while the eye is in chunk
    /// `eye`; `None` for a chunk near the eye, which the main device owns.
    pub(super) fn device(&self, key: (i32, i32), eye: (i32, i32)) -> Option<&wgpu::Device> {
        (!near(key, eye)).then(|| &self.workers[self.worker_of(key)].device)
    }

    fn worker_of(&self, (cx, cz): (i32, i32)) -> usize {
        // A worker owns blocks of BLOCK x BLOCK chunks, so its far chunks fall in a smaller screen
        // box; neighbouring blocks go to different workers to share any view.
        let (bx, bz) = (cx.div_euclid(BLOCK), cz.div_euclid(BLOCK));
        (bx + 3 * bz).rem_euclid(self.workers.len() as i32) as usize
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
    /// A worker clears and reads back only the screen box of its drawn sections under
    /// `view_proj`; a worker that draws nothing does no work.
    pub(super) fn submit<'a>(
        &self,
        globals: &[u8],
        view_proj: &[[f32; 4]; 4],
        chunks: impl Iterator<Item = OpaqueDraw<'a>>,
        shown: impl Fn((i32, i32), usize) -> bool,
    ) {
        let mut areas = vec![EMPTY; self.workers.len()];
        // A worker gets a render pass only when it draws.
        let mut work: Vec<Option<(wgpu::CommandEncoder, wgpu::RenderPass<'static>)>> =
            self.workers.iter().map(|_| None).collect();
        for (key, mesh, sections) in chunks {
            let drawn = (0..16).fold(0u32, |d, sy| {
                let s = shown(key, sy) && sections[sy + 1] > sections[sy];
                d | u32::from(s) << sy
            });
            if drawn == 0 {
                continue;
            }
            let i = self.worker_of(key);
            let (_, pass) = work[i].get_or_insert_with(|| {
                let w = &self.workers[i];
                let mut enc = w.device.create_command_encoder(&Default::default());
                let pass = w.begin(&mut enc);
                (enc, pass)
            });
            draw_sections(pass, mesh, sections, |sy| drawn >> sy & 1 == 1);
            // One block of margin: fences, walls and offset plants reach past their section.
            let (x, z) = (key.0 as f32 * 16.0 - 1.0, key.1 as f32 * 16.0 - 1.0);
            let lo = drawn.trailing_zeros() as f32 * 16.0 - 1.0;
            let hi = (32 - drawn.leading_zeros()) as f32 * 16.0 + 1.0;
            let a = screen_rect(view_proj, [x, lo, z], [x + 18.0, hi, z + 18.0], self.size);
            areas[i] = union(areas[i], a);
        }
        self.area.set(areas.iter().copied().fold(EMPTY, union));
        for ((w, work), area) in self.workers.iter().zip(work).zip(areas) {
            w.area.set(area);
            let Some((mut enc, pass)) = work else {
                // A device with no submission never frees the memory of its last frames.
                w.queue.submit([w
                    .device
                    .create_command_encoder(&Default::default())
                    .finish()]);
                continue;
            };
            drop(pass);
            if is_empty(area) {
                w.queue.submit([enc.finish()]);
                continue;
            }
            w.queue.write_buffer(&w.globals, 0, globals);
            let origin = wgpu::Origin3d {
                x: area[0],
                y: area[1],
                z: 0,
            };
            let size = extent(area[2] - area[0], area[3] - area[1]);
            let mut clear = w.device.create_command_encoder(&Default::default());
            let at = |texture| wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin,
                aspect: wgpu::TextureAspect::All,
            };
            clear.copy_texture_to_texture(at(&w.far), at(&w.depth), size);
            for (i, (texture, aspect)) in [
                (&w.color, wgpu::TextureAspect::All),
                (&w.depth, wgpu::TextureAspect::DepthOnly),
            ]
            .into_iter()
            .enumerate()
            {
                enc.copy_texture_to_buffer(
                    wgpu::TexelCopyTextureInfo {
                        aspect,
                        ..at(texture)
                    },
                    wgpu::TexelCopyBufferInfo {
                        buffer: &w.readback,
                        layout: self.layout(i as u64 * self.half() + self.offset(area)),
                    },
                    size,
                );
            }
            w.queue.submit([clear.finish(), enc.finish()]);
            w.readback.slice(..).map_async(wgpu::MapMode::Read, |_| ());
        }
    }

    /// Waits for the workers, keeps the nearest of their fragments for each pixel of their areas,
    /// and uploads that color and depth to the main device.
    pub(super) fn collect(
        &self,
        main: &wgpu::Device,
        queue: &wgpu::Queue,
        view_proj: [[f32; 4]; 4],
    ) -> Option<crate::occlude::PrevDepth> {
        // Every worker submitted this frame; the poll frees what its finished frames held.
        for w in &self.workers {
            w.device.poll(wgpu::Maintain::Wait);
        }
        let area = self.area.get();
        if is_empty(area) {
            return None;
        }
        let mut prev = None;
        let drawn: Vec<_> = self
            .workers
            .iter()
            .filter(|w| !is_empty(w.area.get()))
            .collect();
        let (half, start) = (self.half(), u64::from(self.row * area[1]));
        let len = u64::from(self.row * (area[3] - area[1]));
        {
            let views: Vec<_> = drawn
                .iter()
                .map(|w| (w.readback.slice(..).get_mapped_range(), w.area.get()))
                .collect();
            let parts: Vec<(&[u8], Rect)> = views.iter().map(|(v, a)| (&v[..], *a)).collect();
            let size = wgpu::BufferSize::new(len);
            let out = size.and_then(|size| {
                let color = queue.write_buffer_with(&self.merged, start, size)?;
                Some((
                    color,
                    queue.write_buffer_with(&self.merged, half + start, size)?,
                ))
            });
            if let Some((mut color, mut depth)) = out {
                // One thread per band of rows: one thread alone takes several ms for a frame.
                let rows = (area[3] - area[1]).div_ceil(BANDS);
                let band = (self.row * rows) as usize;
                let stride = (self.row / 4) as usize;
                std::thread::scope(|s| {
                    for (b, (c, d)) in color
                        .chunks_mut(band)
                        .zip(depth.chunks_mut(band))
                        .enumerate()
                    {
                        let (parts, top) = (&parts, area[1] + b as u32 * rows);
                        s.spawn(move || merge(top, area, stride, parts, c, d));
                    }
                });
                let depth: &[f32] = bytemuck::cast_slice_mut(&mut depth[..]);
                prev = Some(crate::occlude::PrevDepth::from_area(
                    view_proj, self.size, area, stride, depth,
                ));
            }
        }
        for w in &drawn {
            w.readback.unmap();
        }
        let mut enc = main.create_command_encoder(&Default::default());
        for (part, texture) in [&self.color, &self.depth].into_iter().enumerate() {
            enc.copy_buffer_to_texture(
                wgpu::TexelCopyBufferInfo {
                    buffer: &self.merged,
                    layout: self.layout(part as u64 * half + self.offset(area)),
                },
                wgpu::TexelCopyTextureInfo {
                    texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d {
                        x: area[0],
                        y: area[1],
                        z: 0,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                extent(area[2] - area[0], area[3] - area[1]),
            );
        }
        queue.submit([enc.finish()]);
        prev
    }

    /// Bytes of the color rows of a readback, and the offset of its depth rows.
    fn half(&self) -> u64 {
        u64::from(self.row * self.size.1)
    }

    /// The byte offset of the top left pixel of `area` in the color rows.
    fn offset(&self, area: Rect) -> u64 {
        u64::from(self.row * area[1] + 4 * area[0])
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
        let a = self.area.get();
        if is_empty(a) {
            return;
        }
        pass.set_scissor_rect(a[0], a[1], a[2] - a[0], a[3] - a[1]);
        pass.set_pipeline(&self.composite_pipe);
        pass.set_bind_group(0, &self.composite_group, &[]);
        pass.draw(0..3, 0..1);
        pass.set_scissor_rect(0, 0, self.size.0, self.size.1);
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
            area: Cell::new(EMPTY),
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

/// Keeps the nearest fragment of each pixel over the worker readbacks `parts`, each with the area
/// it drew, the earlier worker on a tie. `color` and `depth` hold whole rows of `stride` pixels
/// from row `top`; only the columns of `area` change, and a pixel no worker drew gets depth 1.
fn merge(
    top: u32,
    area: Rect,
    stride: usize,
    parts: &[(&[u8], Rect)],
    color: &mut [u8],
    depth: &mut [u8],
) {
    let color: &mut [u32] = bytemuck::cast_slice_mut(color);
    let depth: &mut [f32] = bytemuck::cast_slice_mut(depth);
    let end = top + (color.len() / stride) as u32;
    let cols = |r: u32, a: Rect| {
        let r = r as usize * stride;
        r + a[0] as usize..r + a[2] as usize
    };
    for r in 0..end - top {
        color[cols(r, area)].fill(0);
        depth[cols(r, area)].fill(1.0);
    }
    for &(part, a) in parts {
        let (c, d) = part.split_at(part.len() / 2);
        let c: &[u32] = bytemuck::cast_slice(c);
        let d: &[f32] = bytemuck::cast_slice(d);
        for r in a[1].max(top)..a[3].min(end) {
            let out = cols(r - top, a);
            let pixels = color[out.clone()].iter_mut().zip(&mut depth[out]);
            for ((out_c, out_d), (&c, &d)) in pixels.zip(c[cols(r, a)].iter().zip(&d[cols(r, a)])) {
                if d < *out_d {
                    *out_d = d;
                    *out_c = c;
                }
            }
        }
    }
}

/// The pixels of the target `(width, height)` that the box `min..max` can cover under
/// `view_proj`, one pixel wider on each side; the part before the near plane is cut off.
fn screen_rect(
    view_proj: &[[f32; 4]; 4],
    min: [f32; 3],
    max: [f32; 3],
    (width, height): (u32, u32),
) -> Rect {
    let clip: [[f32; 4]; 8] = std::array::from_fn(|i| {
        let p = [0, 1, 2].map(|a| if i >> a & 1 == 0 { min[a] } else { max[a] });
        std::array::from_fn(|r| {
            view_proj[0][r] * p[0]
                + view_proj[1][r] * p[1]
                + view_proj[2][r] * p[2]
                + view_proj[3][r]
        })
    });
    // wgpu clips at z = 0: keep the corners in front, and the points where edges cross it.
    let mut points = Vec::with_capacity(20);
    for (i, a) in clip.iter().enumerate() {
        if a[2] >= 0.0 {
            points.push(*a);
        }
        for b in (0..3)
            .map(|bit| i | 1 << bit)
            .filter(|&j| j != i)
            .map(|j| clip[j])
        {
            if (a[2] >= 0.0) != (b[2] >= 0.0) {
                let t = a[2] / (a[2] - b[2]);
                points.push(std::array::from_fn(|k| a[k] + t * (b[k] - a[k])));
            }
        }
    }
    if points.iter().any(|p| p[3] <= 0.0) {
        return [0, 0, width, height];
    }
    let (w, h) = (width as f32, height as f32);
    let mut r = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    for p in points {
        let (x, y) = ((p[0] / p[3] + 1.0) * 0.5 * w, (1.0 - p[1] / p[3]) * 0.5 * h);
        r = [r[0].min(x), r[1].min(y), r[2].max(x), r[3].max(y)];
    }
    let px = |v: f32, size: f32| v.clamp(0.0, size) as u32;
    [
        px(r[0].floor() - 1.0, w),
        px(r[1].floor() - 1.0, h),
        px(r[2].ceil() + 1.0, w),
        px(r[3].ceil() + 1.0, h),
    ]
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

/// Worker devices for this host at a render distance of `view_chunks`: one per 12 cores, at most
/// 8, or `FERROCRAFT_WORLD_DEVICES`. Up to 16 chunks, half of them but at least 2: each device has
/// a fixed cost per frame (depth copy, binning, readback, merge), and on a 96-thread host 4 devices
/// give the fps of 8 at RD 8 and 16 for about 0.2 CPU s per frame less; RD 32 needs 8 (issue #1158).
/// The split exists or not for the same hosts at each distance, as `limit_raster_threads` expects.
fn worker_count(view_chunks: u32) -> usize {
    let all = (std::thread::available_parallelism().map_or(1, usize::from) / 12).min(8);
    let near = (all / 2).max(all.min(2));
    std::env::var("FERROCRAFT_WORLD_DEVICES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(if view_chunks <= 16 { near } else { all })
        .min(8)
}

/// Limits the llvmpipe rasterizer threads of each device when the world pass splits. Each worker
/// has its own rasterizer, and 8 rasterizers of the default 32 threads take more CPU per frame
/// for less fps (issue #1143). A value already set wins. Call before other threads start: it sets
/// a process environment variable.
pub fn limit_raster_threads() {
    if worker_count(32) >= 2 && std::env::var_os("LP_NUM_THREADS").is_none() {
        // shortcut: 8 measured best (vs 4, 12, 32) on a 96-thread host; measure again on other hosts.
        std::env::set_var("LP_NUM_THREADS", "8");
    }
}

#[cfg(test)]
mod tests {
    use super::{screen_rect, Rect};

    /// One worker readback of `pixels`, as words: color rows, then depth rows.
    fn part(pixels: &[(u32, f32)]) -> Vec<u32> {
        let color = pixels.iter().map(|p| p.0);
        color.chain(pixels.iter().map(|p| p.1.to_bits())).collect()
    }

    /// Merges a 2 x 2 target of `parts`, each drawn in its area.
    fn merge(parts: &[(Vec<u32>, Rect)]) -> ([u32; 4], [f32; 4]) {
        let parts: Vec<(&[u8], Rect)> = parts
            .iter()
            .map(|(p, a)| (bytemuck::cast_slice(p), *a))
            .collect();
        let (mut color, mut depth) = ([7u32; 4], [7f32; 4]);
        super::merge(
            0,
            [0, 0, 2, 2],
            2,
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
        let full = [0, 0, 2, 2];
        let parts = [(a.clone(), full), (b.clone(), full)];
        assert_eq!(merge(&parts), ([2, 0, 1, 2], [0.4, 1.0, 0.3, 0.2]));
        // Pixels outside a worker's area are stale and never win.
        let parts = [(a, full), (b, [0, 0, 1, 1])];
        assert_eq!(merge(&parts), ([2, 0, 1, 1], [0.4, 1.0, 0.3, 0.7]));
    }

    #[test]
    fn screen_rect_covers_the_projected_box_and_cuts_at_the_near_plane() {
        // Identity view, perspective with w = -z and z = -z - 1: the near plane is z = -1.
        let m = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, -1.0, -1.0],
            [0.0, 0.0, -1.0, 0.0],
        ];
        // x and y in -1..0 at z = -2 are -0.5..0 on screen: a quarter, plus the 1 pixel margin.
        let r = screen_rect(&m, [-1.0, -1.0, -2.0], [0.0, 0.0, -2.0], (100, 100));
        assert_eq!(r, [24, 49, 51, 76]);
        // A box through the eye still covers the whole screen.
        let r = screen_rect(&m, [-1.0, -1.0, -3.0], [1.0, 1.0, 3.0], (100, 100));
        assert_eq!(r, [0, 0, 100, 100]);
        // A box behind the near plane covers nothing.
        assert!(super::is_empty(screen_rect(
            &m,
            [-1.0, -1.0, -0.9],
            [1.0, 1.0, -0.5],
            (100, 100)
        )));
    }
}
