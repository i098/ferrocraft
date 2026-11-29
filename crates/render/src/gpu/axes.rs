//! `EntityRenderer.drawDebugAxes`: while F3 shows the full debug screen the client draws three world axes
//! 0.1 in front of the camera, after the hand and ignoring its depth (vanilla clears it), in place of the crosshair. The view is
//! `translate(0, 0, -0.1)`, the pitch, the yaw and the hand projection: no bobbing, no hurt tilt. Each axis is a box
//! outline of 1 px lines (`GL11.glLineWidth(1.0)`): x red 0.005 long, z blue 0.005 long, y green 0.0033 long, each 0.0001 wide.
//! A line on two pixel rows is a horizontal line on a pixel row boundary, which GL paints on two rows; every other line is one pixel wide.

use super::*;

/// Edges of three boxes, two vertices each.
const EDGE_VERTICES: usize = 3 * 12 * 2;
/// Every edge is drawn twice.
pub(super) const VERTICES: u32 = EDGE_VERTICES as u32 * 2;
const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
const GREEN: [f32; 4] = [0.0, 1.0, 0.0, 1.0];
const BLUE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];
const WIDTH: f32 = 1.0e-4;

/// The axes' uniforms and vertices; drawn only while `on`.
pub(super) struct Axes {
    pub on: bool,
    globals: wgpu::Buffer,
    group: wgpu::BindGroup,
    base: Vec<Vertex>,
    lines: wgpu::Buffer,
    pipe: wgpu::RenderPipeline,
}

impl Axes {
    pub fn new(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
        view: &wgpu::TextureView,
        pipe: wgpu::RenderPipeline,
    ) -> Self {
        let globals = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("axes globals"),
            size: std::mem::size_of::<Globals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let group = bind_group(device, layout, &globals, sampler, view);
        let base = lines();
        let lines = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("axes lines"),
            size: (VERTICES as usize * std::mem::size_of::<Vertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Axes {
            on: false,
            globals,
            group,
            base,
            lines,
            pipe,
        }
    }

    /// The lines projected on the CPU into clip space (the shader then uses an identity matrix): the ends of the
    /// y-major lines moved to the pixels GL paints, each line drawn on two pixel rows or on one pixel column.
    pub fn write(&self, queue: &wgpu::Queue, cam: &Camera, size: (u32, u32)) {
        if !self.on {
            return;
        }
        let mut globals = <Globals as bytemuck::Zeroable>::zeroed();
        globals.view_proj = IDENTITY;
        queue.write_buffer(&self.globals, 0, bytemuck::bytes_of(&globals));
        let m = view_proj(&matrix_camera(cam), size.0 as f32 / size.1 as f32);
        let out = widen(&self.base, &m, size);
        queue.write_buffer(&self.lines, 0, bytemuck::cast_slice(&out));
    }

    pub fn draw<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) {
        if !self.on {
            return;
        }
        pass.set_bind_group(0, &self.group, &[]);
        pass.set_pipeline(&self.pipe);
        pass.set_vertex_buffer(0, self.lines.slice(..));
        pass.draw(0..VERTICES, 0..1);
    }
}

const IDENTITY: [[f32; 4]; 4] = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

/// Clip-space ends of a line that is not drawn: z outside the [0, 1] depth range.
const BEHIND: [[f32; 3]; 2] = [[0.0, 0.0, 2.0]; 2];

/// `a`'s end that sits at major-axis pixel coordinate `from`, moved along the line to `to`; `b` is the other end at `other`.
fn slide(a: [f32; 3], b: [f32; 3], (from, other, to): (f32, f32, f32)) -> [f32; 3] {
    let t = (to - from) / (other - from);
    [0, 1, 2].map(|k| a[k] + (b[k] - a[k]) * t)
}

/// GL's line rule at the end `p` of a line that goes on to `q`, both in pixels: the end's pixel is painted when
/// the sum of both axis distances from its centre to the line is below 0.5, that is when the line reaches the
/// diamond inside the pixel.
fn gl_paints(p: [f32; 2], q: [f32; 2]) -> bool {
    let c = p.map(|v| v.floor() + 0.5);
    let d = |r: [f32; 2]| (r[0] - c[0]).abs() + (r[1] - c[1]).abs();
    let mut best = d(p).min(d(q));
    for k in 0..2 {
        // A zero divisor gives inf or NaN, which never changes `best`.
        let t = (c[k] - p[k]) / (q[k] - p[k]);
        if (0.0..=1.0).contains(&t) {
            best = best.min(d([p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t]));
        }
    }
    best < 0.5
}

/// The ends of a y-major edge moved along the line to where GL stops painting. GL paints the pixel of an end
/// when the line reaches the diamond inside it. The renderers measured here leave that pixel out for a line
/// that stops short of the pixel centre at its second vertex: the green axis of the vanilla client is one
/// pixel longer at its tip. An end that stops short of the centre of its pixel moves a quarter pixel past it
/// when GL paints it.
fn reach_pixels(na: [f32; 3], nb: [f32; 3], size: [f32; 2]) -> ([f32; 3], [f32; 3]) {
    let px = |n: [f32; 3]| [0, 1].map(|k| n[k] * size[k] / 2.0 + size[k] / 2.0);
    let (pa, pb) = (px(na), px(nb));
    let reach = |p: [f32; 2], q: [f32; 2]| {
        let dir = (q[1] - p[1]).signum();
        let centre = p[1].floor() + 0.5;
        if (centre - p[1]) * dir < 0.0 && gl_paints(p, q) {
            centre - 0.25 * dir
        } else {
            p[1]
        }
    };
    let (a, b) = (reach(pa, pb), reach(pb, pa));
    (
        slide(na, nb, (pa[1], pb[1], a)),
        slide(na, nb, (pa[1], pb[1], b)),
    )
}

/// One edge's clip-space ends as NDC positions, and the same ends moved one pixel across the minor axis.
/// x-major edges cover two pixel rows only when the line is horizontal and on a pixel row boundary: GL paints
/// two rows there. Any other x-major line is one pixel wide, so its second copy is behind the camera.
/// The vanilla client's y-major edges (the green axis) were measured
/// one pixel wide, on the column left of a line that falls on a pixel boundary: both copies snap to that column.
/// The second copy of a y-major edge runs the other way: Mesa GL leaves out the end pixel of a line at its second
/// vertex, so each end is the first vertex of one copy.
/// x-major edges keep their projected ends: the red line of the vanilla client already matches them.
fn widen_edge(ends: [[f32; 4]; 2], (w, h): (f32, f32)) -> ([[f32; 3]; 2], [[f32; 3]; 2]) {
    let ndc = |c: [f32; 4]| [c[0] / c[3], c[1] / c[3], c[2] / c[3]];
    let [na, nb] = ends.map(ndc);
    let x_major = ((nb[0] - na[0]) * w).abs() >= ((nb[1] - na[1]) * h).abs();
    let (na, nb) = if x_major {
        (na, nb)
    } else {
        reach_pixels(na, nb, [w, h])
    };
    if !x_major {
        let px = (na[0] + nb[0]) * w / 4.0 + w / 2.0;
        let x = ((px - 0.01).ceil() - 0.5) * 2.0 / w - 1.0;
        let snap = |n: [f32; 3]| [x, n[1], n[2]];
        return ([snap(na), snap(nb)], [snap(nb), snap(na)]);
    }
    let centre = (na[1] + nb[1]) * h / 4.0;
    let pixel_y = centre + h / 2.0;
    let flat = (na[1] - nb[1]).abs() * h / 2.0 < 1.0e-3;
    let on_boundary = (pixel_y - pixel_y.round()).abs() < 1.0e-3;
    if !(flat && on_boundary) {
        return ([na, nb], BEHIND);
    }
    let sign = if centre - centre.floor() <= 0.5 {
        -1.0
    } else {
        1.0
    };
    let shift = |n: [f32; 3]| [n[0], n[1] + sign * 2.0 / h, n[2]];
    ([na, nb], [shift(na), shift(nb)])
}

/// Each line of `base` projected by the column-major `m`, then widened by `widen_edge`. Lines behind the
/// camera are collapsed to a point.
fn widen(base: &[Vertex], m: &[[f32; 4]; 4], (w, h): (u32, u32)) -> Vec<Vertex> {
    let (w, h) = (w as f32, h as f32);
    let clip = |v: &Vertex| {
        let c = |r: usize| (0..3).map(|k| m[k][r] * v.pos[k]).sum::<f32>() + m[3][r];
        [c(0), c(1), c(2), c(3)]
    };
    let behind = Vertex {
        pos: [0.0, 0.0, 2.0],
        ..base[0]
    };
    let mut out = Vec::with_capacity(base.len() * 2);
    let mut shifted = Vec::with_capacity(base.len());
    for pair in base.as_chunks::<2>().0 {
        let (a, b) = (clip(&pair[0]), clip(&pair[1]));
        if a[3] <= 1.0e-6 || b[3] <= 1.0e-6 {
            out.extend([behind; 2]);
            shifted.extend([behind; 2]);
            continue;
        }
        let ([na, nb], [sa, sb]) = widen_edge([a, b], (w, h));
        out.extend([Vertex { pos: na, ..pair[0] }, Vertex { pos: nb, ..pair[1] }]);
        shifted.extend([Vertex { pos: sa, ..pair[0] }, Vertex { pos: sb, ..pair[1] }]);
    }
    out.append(&mut shifted);
    out
}

/// A camera at the origin that looks along the player's view with the hand's field of view and nothing else
/// applied; the 0.1 offset along the view moves the axes in front of it (`translate(0, 0, -0.1)`).
fn matrix_camera(cam: &Camera) -> Camera {
    let fwd = look_vector(cam);
    Camera {
        pos: fwd.map(|c| f64::from(-0.1 * c)),
        yaw: cam.yaw,
        pitch: cam.pitch,
        fov_deg: cam.hand_fov_deg,
        ..Camera::default()
    }
}

/// The 12 edges of a unit cube as corner index pairs: corner `i` has bit `a` set when it sits at the far end of axis `a`.
fn cube_edges() -> impl Iterator<Item = (usize, usize)> {
    (0..8usize)
        .flat_map(|c| (0..3).map(move |axis| (c, axis)))
        .filter(|&(c, axis)| c & (1 << axis) == 0)
        .map(|(c, axis)| (c, c | 1 << axis))
}

/// The 12 edges of one box of `size` as line vertices.
fn box_lines(size: [f32; 3], color: [f32; 4]) -> impl Iterator<Item = Vertex> {
    let corner = move |i: usize| [0, 1, 2].map(|a| size[a] * ((i >> a) & 1) as f32);
    cube_edges().flat_map(|(a, b)| [a, b]).map(move |i| Vertex {
        pos: corner(i),
        uv: [0.0; 2],
        color,
        light: [1.0; 2],
    })
}

/// The three boxes as line vertices.
fn lines() -> Vec<Vertex> {
    [
        ([0.005, WIDTH, WIDTH], RED),
        ([WIDTH, WIDTH, 0.005], BLUE),
        ([WIDTH, 0.0033, WIDTH], GREEN),
    ]
    .into_iter()
    .flat_map(|(size, color)| box_lines(size, color))
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_line_is_drawn_twice_one_pixel_apart() {
        let v = |x: f32, y: f32| Vertex {
            pos: [x, y, 0.5],
            uv: [0.0; 2],
            color: [1.0; 4],
            light: [1.0; 2],
        };
        // Identity matrix: a horizontal line at the pixel boundary y = 0 on a 100 x 100 target.
        let out = widen(&[v(-0.1, 0.0), v(0.1, 0.0)], &IDENTITY, (100, 100));
        assert_eq!(out.len(), 4);
        assert_eq!(out[0].pos[1], 0.0);
        assert!(((out[2].pos[1] - out[0].pos[1]).abs() - 0.02).abs() < 1.0e-6);
        assert_eq!(out[2].pos[0], out[0].pos[0]);
    }

    #[test]
    fn a_vertical_line_on_a_pixel_boundary_is_one_column_left_of_it() {
        let v = |x: f32, y: f32| Vertex {
            pos: [x, y, 0.5],
            uv: [0.0; 2],
            color: [1.0; 4],
            light: [1.0; 2],
        };
        // On a 100 px wide target x = 0 is the boundary between columns 49 and 50; both copies draw column 49.
        let out = widen(&[v(0.0, -0.1), v(0.0, 0.1)], &IDENTITY, (100, 100));
        let column = |x: f32| ((x + 1.0) * 50.0).floor();
        assert!(out.iter().all(|p| column(p.pos[0]) == 49.0));
    }

    #[test]
    fn a_slanted_line_and_a_line_between_rows_are_one_pixel_wide() {
        let v = |x: f32, y: f32| Vertex {
            pos: [x, y, 0.5],
            uv: [0.0; 2],
            color: [1.0; 4],
            light: [1.0; 2],
        };
        // A slanted x-major line keeps one copy; the second is behind the camera.
        let out = widen(&[v(-0.1, 0.0), v(0.1, 0.05)], &IDENTITY, (100, 100));
        assert_eq!(out.len(), 4);
        assert_eq!(out[2].pos[2], 2.0);
        // A horizontal line between two rows (pixel y = 50.5) also keeps one copy.
        let out = widen(&[v(-0.1, 0.01), v(0.1, 0.01)], &IDENTITY, (100, 100));
        assert_eq!(out[2].pos[2], 2.0);
    }

    #[test]
    fn a_vertical_line_gets_the_pixels_gl_paints_at_both_ends() {
        let v = |x: f32, y: f32| Vertex {
            pos: [x, y, 0.5],
            uv: [0.0; 2],
            color: [1.0; 4],
            light: [1.0; 2],
        };
        // On 100 px, y = 0.208 is row 60.4 on the centre column: GL paints row 60, so the end moves to 60.75.
        let out = widen(&[v(-0.01, -0.2), v(-0.01, 0.208)], &IDENTITY, (100, 100));
        assert!((out[0].pos[1] + 0.2).abs() < 1.0e-5);
        assert!((out[1].pos[1] - 0.215).abs() < 1.0e-5);
        // The second copy starts at that end.
        assert!((out[2].pos[1] - 0.215).abs() < 1.0e-5);
        assert!((out[3].pos[1] + 0.2).abs() < 1.0e-5);
        // The same end 0.3 px off its centre column does not reach the diamond: the end stays.
        let out = widen(&[v(0.0, -0.2), v(0.204, 0.204)], &IDENTITY, (100, 100));
        assert!((out[1].pos[1] - 0.204).abs() < 1.0e-5);
    }
}
