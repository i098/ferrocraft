//! CPU chunk meshing: one quad per visible block face with vanilla smooth lighting and ambient occlusion
//! (one flat light per face when smooth lighting is off),
//! plus crosses, liquids and box shapes (faces next to an opaque block are culled, including across chunk borders).

use crate::assets::Atlas;
use crate::biome::{blended, Tint as BiomeTint};
use crate::blocks::{
    cached, emission, is_ao_normal_cube, is_block_translucent, is_opaque_cube, material_solid,
    tint_color, uses_neighbor_light, Kind, Look, Tint, DOWN, NORTH, SOUTH, UP, WEST,
};
use crate::light::Light;
use crate::models::{Models, Quad};
use crate::shapes::{bit, boxes, Bx, BREWING_SPOKES};
use bytemuck::{Pod, Zeroable};

mod flow;
mod plants;
mod variants;

pub const HEIGHT: usize = 256;
/// Blocks of one chunk, index `(y * 16 + z) * 16 + x`, 1.8 block state ids.
pub type Blocks = [u16];

pub fn index(x: usize, y: usize, z: usize) -> usize {
    (y * 16 + z) * 16 + x
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug, PartialEq)]
pub struct Vertex {
    pub pos: [f32; 3],
    pub uv: [f32; 2],
    /// Tint, face shade and ambient occlusion; alpha is 1.
    pub color: [f32; 4],
    /// Sky and block light, `level / 15`.
    pub light: [f32; 2],
}

#[derive(Clone, Default)]
pub struct MeshData {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

impl MeshData {
    pub fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }

    /// Adds the triangles of `other` after this mesh's own.
    pub fn append(&mut self, other: MeshData) {
        let base = self.vertices.len() as u32;
        self.vertices.extend(other.vertices);
        self.indices
            .extend(other.indices.into_iter().map(|i| i + base));
    }
}

#[derive(Default)]
pub struct Meshes {
    /// Opaque and alpha-tested geometry (lava included).
    pub opaque: MeshData,
    /// Blended geometry: water, ice, stained glass, slime.
    pub water: MeshData,
    /// Light of the chunk, `x` and `z` in `-1..=16`.
    pub light: Option<Light>,
    /// `SetVisibility` of each section, bottom first (see `cull::section_visibility`).
    pub vis: [u64; 16],
    /// Bit `sy` is set when section `sy` drew a block (vanilla `!CompiledChunk.isEmpty()`).
    pub drawn: u16,
    /// Opaque index offset where each section starts, then the end: section `sy` is `sections[sy]..sections[sy + 1]`.
    pub sections: [u32; 17],
    /// Solid boxes for occlusion culling: the longest run of heights `[low, high)` where every block of an area is
    /// view-opaque, for the areas of [`SOLID_AREAS`].
    pub solid: Vec<[u8; 2]>,
    /// The box `[min, max]` of each section's opaque vertices, chunk-relative; empty sections keep zeros.
    pub bounds: [[[f32; 3]; 2]; 16],
}

/// Areas of [`Meshes::solid`]: a mask of 2 x 2 column cells (bit `z / 2 * 8 + x / 2`), its first block `[x, z]` and
/// its size `[x, z]` in blocks. The 64 small cells, the 16 cells of 4 x 4, the 4 rows along x, the 4 rows along z,
/// then the whole chunk.
pub const SOLID_AREAS: [(u64, [u8; 2], [u8; 2]); 89] = {
    let mut a = [(0, [0; 2], [0; 2]); 89];
    let mut i = 0;
    while i < 64 {
        a[i] = (1 << i, [i as u8 % 8 * 2, i as u8 / 8 * 2], [2, 2]);
        i += 1;
    }
    while i < 80 {
        let (x, z) = ((i - 64) % 4 * 2, (i - 64) / 4 * 2);
        a[i] = (0x303 << (z * 8 + x), [x as u8 * 2, z as u8 * 2], [4, 4]);
        i += 1;
    }
    let mut r = 0;
    while r < 4 {
        a[80 + r] = (0xffff << (16 * r), [0, r as u8 * 4], [16, 4]);
        a[84 + r] = (0x0303_0303_0303_0303 << (2 * r), [r as u8 * 4, 0], [4, 16]);
        r += 1;
    }
    a[88] = (u64::MAX, [0, 0], [16, 16]);
    a
};

/// The box of each section's opaque vertices, see [`Meshes::bounds`].
fn section_bounds(out: &Meshes) -> [[[f32; 3]; 2]; 16] {
    let v = &out.opaque.vertices;
    std::array::from_fn(|sy| {
        let (start, end) = (out.sections[sy] as usize, out.sections[sy + 1] as usize);
        if start == end {
            return [[0.0; 3]; 2];
        }
        out.opaque.indices[start..end].iter().fold(
            [[f32::MAX; 3], [f32::MIN; 3]],
            |[lo, hi], &i| {
                let p = v[i as usize].pos;
                [
                    std::array::from_fn(|a| lo[a].min(p[a])),
                    std::array::from_fn(|a| hi[a].max(p[a])),
                ]
            },
        )
    })
}

/// [`Meshes::solid`] of a chunk whose block `(x, y, z)` is view-opaque when `opaque` says so.
fn solid_runs(opaque: impl Fn(i32, i32, i32) -> bool) -> Vec<[u8; 2]> {
    // Bit `z / 2 * 8 + x / 2` of a layer is set when that 2 x 2 cell is all view-opaque.
    let layers: Vec<u64> = (0..HEIGHT as i32)
        .map(|y| {
            (0..256)
                .filter(|&i| !opaque(i & 15, y, i >> 4))
                .fold(u64::MAX, |cells, i| {
                    cells & !(1 << ((i >> 4) / 2 * 8 + (i & 15) / 2))
                })
        })
        .collect();
    let mut solid: Vec<[u8; 2]> = SOLID_AREAS
        .iter()
        .map(|&(mask, _, _)| longest_run(&layers, mask))
        .collect();
    // An area whose run equals the run of the area that holds it adds nothing.
    for i in 0..88 {
        let parent = if i < 64 {
            64 + i / 16 * 4 + i % 8 / 2
        } else {
            88
        };
        if solid[i] == solid[parent] {
            solid[i] = [0, 0];
        }
    }
    solid
}

/// The longest run of heights `[low, high)` whose layers hold every bit of `mask`.
fn longest_run(layers: &[u64], mask: u64) -> [u8; 2] {
    let (mut best, mut start) = ([0u8; 2], 0);
    for y in 0..=layers.len() {
        if y < layers.len() && layers[y] & mask == mask {
            continue;
        }
        if y - start > usize::from(best[1] - best[0]) {
            best = [start as u8, y.min(255) as u8];
        }
        start = y + 1;
    }
    best
}

/// The chunk to mesh plus its eight neighbours (when loaded), row by row over `dz` then `dx` in `-1..=1`, skipping the chunk itself.
pub struct Neighborhood<'a> {
    /// Chunk coordinates of `center`.
    pub origin: (i32, i32),
    pub center: &'a Blocks,
    pub neighbors: [Option<&'a Blocks>; 8],
    /// Biome ids of the columns (index `z * 16 + x`) of the chunk and its neighbours, row by row over
    /// `dz` then `dx` in `-1..=1`; a missing column counts as plains.
    pub biomes: [Option<&'a [u8; 256]>; 9],
    /// Server light of the chunk and its neighbours (`sky << 4 | block` per block, indexed like blocks), ordered like
    /// `biomes`. When every loaded chunk has it, the light is read from it, as vanilla keeps the server light and
    /// relights only after a block change; otherwise it is flooded from the blocks.
    pub lights: [Option<&'a [u8]>; 9],
}

/// Chunk offsets `(dx, dz)` of `Neighborhood::neighbors`.
pub const AROUND: [(i32, i32); 8] = [
    (-1, -1),
    (0, -1),
    (1, -1),
    (-1, 0),
    (1, 0),
    (-1, 1),
    (0, 1),
    (1, 1),
];

impl Neighborhood<'_> {
    /// Block state id at chunk-local `x`, `z` in `-16..=31` and any `y`; 0 (air) outside the loaded data.
    pub(crate) fn block(&self, x: i32, y: i32, z: i32) -> u16 {
        if !(0..HEIGHT as i32).contains(&y) {
            return 0;
        }
        let (dx, dz) = (x.div_euclid(16), z.div_euclid(16));
        let data = match (dx, dz) {
            (0, 0) => Some(self.center),
            (-1..=1, -1..=1) => {
                let slot = ((dz + 1) * 3 + dx + 1) as usize;
                self.neighbors[slot - usize::from(slot > 4)]
            }
            _ => None,
        };
        data.map_or(0, |d| {
            d[index(
                x.rem_euclid(16) as usize,
                y as usize,
                z.rem_euclid(16) as usize,
            )]
        })
    }

    /// Biome id at chunk-local `x`, `z` in `-16..=31`; plains outside the loaded data.
    pub(crate) fn biome(&self, x: i32, z: i32) -> u8 {
        let slot = ((z.div_euclid(16) + 1) * 3 + x.div_euclid(16) + 1) as usize;
        let column = self.biomes.get(slot).copied().flatten();
        column.map_or(1, |b| {
            b[(z.rem_euclid(16) * 16 + x.rem_euclid(16)) as usize]
        })
    }

    /// Whether the chunk at offset `dx`, `dz` is loaded, for `dx` and `dz` in `-1..=1`.
    pub(crate) fn loaded(&self, dx: i32, dz: i32) -> bool {
        let slot = ((dz + 1) * 3 + dx + 1) as usize;
        slot == 4 || self.neighbors[slot - usize::from(slot > 4)].is_some()
    }
}

/// Face directions in `UP, DOWN, NORTH, SOUTH, WEST, EAST` order.
pub(crate) const DIRS: [[i32; 3]; 6] = [
    [0, 1, 0],
    [0, -1, 0],
    [0, 0, -1],
    [0, 0, 1],
    [-1, 0, 0],
    [1, 0, 0],
];
/// `BlockFluidRenderer.f8`: how far a liquid top is lowered and its sides are moved inside the block.
const LIQUID_EDGE: f32 = 0.001;
/// Vanilla per-face brightness.
const SHADE: [f32; 6] = [1.0, 0.5, 0.8, 0.8, 0.6, 0.6];
/// Corners of each face, counter-clockwise seen from outside.
pub(crate) const CORNERS: [[[f32; 3]; 4]; 6] = [
    [[0., 1., 0.], [0., 1., 1.], [1., 1., 1.], [1., 1., 0.]],
    [[0., 0., 0.], [1., 0., 0.], [1., 0., 1.], [0., 0., 1.]],
    [[1., 0., 0.], [0., 0., 0.], [0., 1., 0.], [1., 1., 0.]],
    [[0., 0., 1.], [1., 0., 1.], [1., 1., 1.], [0., 1., 1.]],
    [[0., 0., 0.], [0., 0., 1.], [0., 1., 1.], [0., 1., 0.]],
    [[1., 0., 1.], [1., 0., 0.], [1., 1., 0.], [1., 1., 1.]],
];

/// Texture coordinates of the block-local point `p` on `face` (vanilla default model UVs).
pub(crate) fn face_uv(face: usize, p: [f32; 3]) -> [f32; 2] {
    match face {
        0 => [p[0], p[2]],
        1 => [p[0], 1.0 - p[2]],
        2 => [1.0 - p[0], 1.0 - p[1]],
        3 => [p[0], 1.0 - p[1]],
        4 => [p[2], 1.0 - p[1]],
        _ => [1.0 - p[2], 1.0 - p[1]],
    }
}

pub(crate) fn rot_uv([u, v]: [f32; 2], quarter_turns: u8) -> [f32; 2] {
    (0..quarter_turns).fold([u, v], |[u, v], _| [v, 1.0 - u])
}

#[derive(Clone, Copy, PartialEq)]
enum Pass {
    Opaque,
    Blend,
}

pub fn view_opaque(state: u16, fancy: bool) -> bool {
    is_opaque_cube(state) || (!fancy && is_leaves(state))
}

pub(crate) fn model_face_visible(
    quad: &Quad,
    state: u16,
    fancy: bool,
    nb: impl FnOnce(i32, i32, i32) -> u16,
) -> bool {
    !quad.cull.is_some_and(|face| {
        let [dx, dy, dz] = DIRS[face];
        let neighbour = nb(dx, dy, dz);
        view_opaque(neighbour, fancy) || (state >> 4 == 102 && neighbour >> 4 == 102)
    })
}

pub(crate) fn fallback_boxes(
    state: u16,
    nb: &dyn Fn(i32, i32, i32) -> u16,
    models: &Models,
) -> Vec<Bx> {
    let mut shapes = boxes(state, nb);
    if state >> 4 == 102 && !models.has_glass_panes() {
        for (face, &[dx, dy, dz]) in DIRS.iter().enumerate().skip(2) {
            if nb(dx, dy, dz) >> 4 == 102 {
                for b in shapes.iter_mut().filter(|b| box_on_border(b, face)) {
                    b.mask &= !bit(face);
                }
            }
        }
    }
    shapes
}

pub(crate) fn box_on_border(b: &Bx, face: usize) -> bool {
    let axis = [1, 2, 0][face / 2];
    match face {
        1 | 2 | 4 => b.min[axis] <= 0.0,
        _ => b.max[axis] >= 1.0,
    }
}

fn is_leaves(state: u16) -> bool {
    matches!(state >> 4, 18 | 161)
}

/// Vertex alpha that tells `fs_world` to sample the atlas at level 0 (`CUTOUT`, not `MIPPED_CUTOUT`).
pub(crate) const UNMIPPED: f32 = 3.0;

/// Blocks of vanilla's `CUTOUT` layer, drawn after `setBlurMipmap(false, false)` (`EntityRenderer.renderWorldPass`):
/// plants, torches, rails, doors, glass, webs, fire and the like. Leaves, bars and panes are `CUTOUT_MIPPED`, so they and
/// every `SOLID` block keep the mip levels.
const CUTOUT_BLOCKS: [u16; 51] = [
    6, 20, 26, 27, 28, 30, 31, 32, 37, 38, 39, 40, 50, 51, 52, 55, 59, 64, 65, 66, 71, 75, 76, 81,
    83, 92, 93, 94, 96, 104, 105, 106, 111, 115, 117, 127, 138, 140, 141, 142, 149, 150, 157, 167,
    175, 193, 194, 195, 196, 197, 255,
];

fn is_unmipped(state: u16) -> bool {
    CUTOUT_BLOCKS.contains(&(state >> 4))
}

struct Mesher<'a> {
    hood: &'a Neighborhood<'a>,
    atlas: &'a Atlas,
    /// `GameSettings.ambientOcclusion != 0`: per-corner smooth lighting, else one flat light per face.
    smooth: bool,
    /// `GameSettings.fancyGraphics`: leaves are cutout cubes keeping inner faces; else solid, culled cubes.
    fancy: bool,
    light: Light,
    out: Meshes,
    /// Colors keep the tint only: no face shade and no ambient occlusion (the GUI lights the block itself).
    flat: bool,
    /// The block being meshed draws in vanilla's `CUTOUT` layer: no mip levels (see [`is_unmipped`]).
    unmipped: bool,
}

/// Mesh the chunk into opaque/cutout geometry and blended geometry, in chunk-local coordinates.
/// Uses skylight for the supplied blocks.
pub fn mesh_chunk(hood: &Neighborhood, atlas: &Atlas, smooth: bool, fancy: bool) -> Meshes {
    mesh(hood, atlas, smooth, fancy, false, true)
}

/// [`mesh_chunk`] with vertex colors holding the tint alone, as vanilla's GUI item draws a block.
pub fn mesh_chunk_flat(hood: &Neighborhood, atlas: &Atlas, smooth: bool, fancy: bool) -> Meshes {
    mesh(hood, atlas, smooth, fancy, true, true)
}

pub(crate) fn mesh(
    hood: &Neighborhood,
    atlas: &Atlas,
    smooth: bool,
    fancy: bool,
    flat: bool,
    has_skylight: bool,
) -> Meshes {
    let mut m = Mesher {
        flat,
        hood,
        atlas,
        unmipped: false,
        smooth,
        fancy,
        light: Light::compute(hood, has_skylight),
        out: Meshes::default(),
    };
    let quads = |m: &Mesher| m.out.opaque.indices.len() + m.out.water.indices.len();
    for y in 0..HEIGHT as i32 {
        if y & 15 == 0 {
            m.out.sections[(y >> 4) as usize] = m.out.opaque.indices.len() as u32;
        }
        let before = quads(&m);
        for z in 0..16 {
            for x in 0..16 {
                let state = hood.block(x, y, z);
                if state >> 4 != 0 {
                    m.block([x, y, z], state);
                }
            }
        }
        m.out.drawn |= u16::from(quads(&m) > before) << (y >> 4);
    }
    m.out.sections[16] = m.out.opaque.indices.len() as u32;
    let vis = std::array::from_fn(|sy| {
        crate::cull::section_visibility(|x, y, z| {
            m.opaque(hood.block(x as i32, (sy * 16 + y) as i32, z as i32))
        })
    });
    m.out.vis = vis;
    m.out.bounds = section_bounds(&m.out);
    m.out.solid = solid_runs(|x, y, z| m.opaque(hood.block(x, y, z)));
    m.out.light = Some(m.light);
    m.out
}

impl Mesher<'_> {
    /// A face shade, or 1 when the colors hold the tint alone.
    fn lit(&self, shade: f32) -> f32 {
        if self.flat {
            1.0
        } else {
            shade
        }
    }

    fn st(&self, at: [i32; 3], d: [i32; 3]) -> u16 {
        self.hood.block(at[0] + d[0], at[1] + d[1], at[2] + d[2])
    }

    fn light_at(&self, at: [i32; 3], d: [i32; 3]) -> [f32; 2] {
        let p = [at[0] + d[0], at[1] + d[1], at[2] + d[2]];
        let (s, b) = if uses_neighbor_light(self.hood.block(p[0], p[1], p[2])) {
            [[0, 1, 0], [1, 0, 0], [-1, 0, 0], [0, 0, 1], [0, 0, -1]]
                .iter()
                .map(|o| self.light.get(p[0] + o[0], p[1] + o[1], p[2] + o[2]))
                .fold((0, 0), |(s, b), (s2, b2)| (s.max(s2), b.max(b2)))
        } else {
            self.light.get(p[0], p[1], p[2])
        };
        [s as f32 / 15.0, b as f32 / 15.0]
    }

    fn slab_side_light(&self, [x, y, z]: [i32; 3]) -> [u8; 2] {
        let combined = |y, state| {
            let (sky, block) = if uses_neighbor_light(state) {
                let mut sky = 0;
                let mut block = 0;
                for [dx, dy, dz] in DIRS {
                    let (s, b) = self.light.sample_slab(self.hood, x + dx, y + dy, z + dz);
                    sky = sky.max(s);
                    block = block.max(b);
                    if sky == 15 && block == 15 {
                        break;
                    }
                }
                (sky, block)
            } else {
                self.light.sample_slab(self.hood, x, y, z)
            };
            [sky, block.max(emission(state))]
        };
        let state = self.hood.block(x, y, z);
        let light = combined(y, state);
        if light == [0, 0] && matches!(state >> 4, 43 | 44 | 125 | 126 | 181 | 182) {
            combined(y - 1, self.hood.block(x, y - 1, z))
        } else {
            light
        }
    }

    /// Brighter of the block's own cell and its neighbour in direction `d`.
    fn flat_light(&self, at: [i32; 3], d: [i32; 3]) -> [f32; 2] {
        let (a, b) = (self.light_at(at, [0; 3]), self.light_at(at, d));
        [a[0].max(b[0]), a[1].max(b[1])]
    }

    fn block(&mut self, at: [i32; 3], state: u16) {
        self.unmipped = is_unmipped(state);
        let l = *cached(state);
        match l.kind {
            Kind::Skip => {}
            Kind::Opaque | Kind::Cutout => {
                self.cube(at, state, &l);
                if state >> 4 == 165 {
                    self.slime_core(at, &l);
                }
            }
            Kind::Water | Kind::Lava => self.liquid(at, state, &l),
            Kind::Cross => self.cross(at, state, &l),
            // Chests are drawn as models (`blockent.rs`); their box only serves picking and cracks.
            Kind::Shape if matches!(state >> 4, 54 | 130 | 146) => {}
            Kind::Shape => {
                let nb = |dx, dy, dz| self.hood.block(at[0] + dx, at[1] + dy, at[2] + dz);
                if let Some(quads) = self.atlas.models.quads(state, &nb) {
                    self.modelled(at, quads, &l, state);
                    return;
                }
                let list = fallback_boxes(state, &nb, &self.atlas.models);
                // `waterlily.json`: four y turns picked by the position hash.
                let orient = if state >> 4 == 111 {
                    self.orient_at(at, state)
                } else {
                    variants::Orient::default()
                };
                let light = self.box_light(state);
                for b in &list {
                    self.boxed(at, b, Self::pass_of(state), orient, light);
                }
                if state >> 4 == 117 {
                    self.brewing_spokes(at, state & 7);
                }
            }
        }
    }

    fn pass_of(state: u16) -> Pass {
        match state >> 4 {
            8 | 9 | 79 | 90 | 95 | 160 | 165 => Pass::Blend,
            _ => Pass::Opaque,
        }
    }

    fn target(&mut self, p: Pass) -> &mut MeshData {
        match p {
            Pass::Opaque => &mut self.out.opaque,
            Pass::Blend => &mut self.out.water,
        }
    }

    /// Color a texel is multiplied by; flat colors stand in for the texture when no assets are loaded.
    fn base_color(&self, l: &Look, tint: Tint, at: [i32; 3]) -> [f32; 3] {
        if !self.atlas.textured {
            return l.color;
        }
        let biome_tint = match tint {
            Tint::Grass => BiomeTint::Grass,
            Tint::Foliage => BiomeTint::Foliage,
            Tint::Water => BiomeTint::Water,
            _ => return tint_color(tint),
        };
        let (cx, cz) = self.hood.origin;
        let pos = (cx * 16 + at[0], at[1], cz * 16 + at[2]);
        blended(&self.atlas.colormaps, biome_tint, pos, |x, z| {
            self.hood.biome(x - cx * 16, z - cz * 16)
        })
    }

    fn push_quad(&mut self, pass: Pass, mut v: [Vertex; 4], flip: bool) {
        if self.unmipped && pass == Pass::Opaque {
            for vert in &mut v {
                vert.color[3] = UNMIPPED;
            }
        }
        let t = self.target(pass);
        let base = t.vertices.len() as u32;
        t.vertices.extend_from_slice(&v);
        let idx: [u32; 6] = if flip {
            [1, 2, 3, 1, 3, 0]
        } else {
            [0, 1, 2, 0, 2, 3]
        };
        t.indices.extend(idx.map(|i| base + i));
    }

    fn visible(&self, state: u16, l: &Look, n: u16) -> bool {
        if self.opaque(n) {
            return false;
        }
        // Glass, ice and slime hide the faces they share with the same block; fancy leaves keep them.
        !(l.kind == Kind::Cutout && n >> 4 == state >> 4 && !matches!(state >> 4, 18 | 161))
    }

    /// `Block.isOpaqueCube`: leaves are opaque on Fast (`BlockLeaves.isOpaqueCube` is `!fancyGraphics`).
    fn opaque(&self, state: u16) -> bool {
        view_opaque(state, self.fancy)
    }

    /// Leaves drawn as solid blocks: the world shader skips its alpha test for vertex alpha 2.
    fn solid_leaves(&self, state: u16) -> bool {
        !self.fancy && is_leaves(state)
    }

    /// The blockstate variant of the cube at `at` (see `variants`).
    fn orient_at(&self, at: [i32; 3], state: u16) -> variants::Orient {
        let world = [
            self.hood.origin.0 * 16 + at[0],
            at[1],
            self.hood.origin.1 * 16 + at[2],
        ];
        variants::orient(state, world, matches!(self.st(at, [0, 1, 0]) >> 4, 78 | 80))
    }

    fn cube(&mut self, at: [i32; 3], state: u16, l: &Look) {
        let pass = Self::pass_of(state);
        let emissive = crate::blocks::emission(state) > 0;
        let alpha = if self.solid_leaves(state) { 2.0 } else { 1.0 };
        let orient = self.orient_at(at, state);
        for f in 0..6 {
            let n = self.st(at, DIRS[f]);
            if !self.visible(state, l, n) {
                continue;
            }
            let mut tex = l.tex[f];
            if state >> 4 == 2 && f >= NORTH && matches!(self.st(at, [0, 1, 0]) >> 4, 78 | 80) {
                tex = "grass_side_snowed";
            }
            let tint = match (l.kind, f) {
                (Kind::Opaque, UP) | (Kind::Cutout, _) => l.tint,
                _ => Tint::None,
            };
            let rgb = self.base_color(l, tint, at);
            let mut verts = [Vertex::zeroed(); 4];
            let mut ao = [1.0f32; 4];
            for (i, c) in CORNERS[f].iter().enumerate() {
                let (light, a) = self.corner_light(at, f, *c, emissive);
                ao[i] = a;
                let k = self.lit(SHADE[f] * a);
                verts[i] = Vertex {
                    pos: [
                        at[0] as f32 + c[0],
                        at[1] as f32 + c[1],
                        at[2] as f32 + c[2],
                    ],
                    uv: self.atlas.uv(tex, orient.uv(f, *c)),
                    color: [rgb[0] * k, rgb[1] * k, rgb[2] * k, alpha],
                    light,
                };
            }
            let flip = ao[0] + ao[2] > ao[1] + ao[3];
            self.push_quad(pass, verts, flip);
            if state >> 4 == 2 && f >= NORTH && tex == l.tex[f] && self.atlas.textured {
                self.grass_overlay(l, at, f, verts, flip);
            }
        }
    }

    /// `grass_side_overlay` over the side of a grass block, tinted by the biome (vanilla's second model layer).
    /// It shares the side's exact positions and comes after it, so the `LessEqual` depth test keeps it on top at any
    /// distance; an outward offset loses to depth precision far away and shows the untinted side.
    fn grass_overlay(
        &mut self,
        l: &Look,
        at: [i32; 3],
        f: usize,
        mut verts: [Vertex; 4],
        flip: bool,
    ) {
        let tint = self.base_color(l, Tint::Grass, at);
        for (v, c) in verts.iter_mut().zip(CORNERS[f]) {
            // The side is untinted, so its red channel is the face shade times ambient occlusion.
            let shade = v.color[0];
            v.color = [tint[0] * shade, tint[1] * shade, tint[2] * shade, 1.0];
            v.uv = self.atlas.uv("grass_side_overlay", face_uv(f, c));
        }
        self.push_quad(Pass::Opaque, verts, flip);
    }

    /// Light and occlusion of one face corner; flat lighting (and emissive blocks) skip the corner average.
    fn corner_light(&self, at: [i32; 3], f: usize, c: [f32; 3], emissive: bool) -> ([f32; 2], f32) {
        match (emissive, self.smooth) {
            (true, _) => (self.flat_light(at, DIRS[f]), 1.0),
            // `BlockModelRenderer.renderModelFlat`: the light of the cell the face looks at.
            (false, false) => (self.light_at(at, DIRS[f]), 1.0),
            (false, true) => self.smooth(at, f, c, false),
        }
    }

    /// Vanilla smooth lighting at one corner of a face: light is the average of the four cells around
    /// the corner on the face's outer side (the block's own cell when `inset`, as `updateVertexBrightness`
    /// does for quads off the block boundary); occlusion darkens corners next to opaque blocks.
    fn smooth(&self, at: [i32; 3], face: usize, corner: [f32; 3], inset: bool) -> ([f32; 2], f32) {
        let dir = if inset { [0; 3] } else { DIRS[face] };
        let axis = DIRS[face].iter().position(|d| *d != 0).unwrap();
        let (b, c) = match axis {
            0 => (1, 2),
            1 => (0, 2),
            _ => (0, 1),
        };
        let sign = |a: usize| if corner[a] > 0.5 { 1 } else { -1 };
        let off = |db: i32, dc: i32| {
            let mut d = dir;
            d[b] += db * sign(b);
            d[c] += dc * sign(c);
            d
        };
        let base = self.light_at(at, dir);
        let sample = |d: [i32; 3]| {
            if self.opaque(self.st(at, d)) {
                (base, 0.2)
            } else {
                (self.light_at(at, d), 1.0)
            }
        };
        let (s1, a1) = sample(off(1, 0));
        let (s2, a2) = sample(off(0, 1));
        let (sc, ac) = if a1 < 1.0 && a2 < 1.0 {
            (s1, 0.2)
        } else {
            sample(off(1, 1))
        };
        let light = [0, 1].map(|i| (base[i] + s1[i] + s2[i] + sc[i]) / 4.0);
        (light, (1.0 + a1 + a2 + ac) / 4.0)
    }

    fn liquid(&mut self, at: [i32; 3], state: u16, l: &Look) {
        let lava = l.kind == Kind::Lava;
        let same = |s: u16| matches!(s >> 4, 8 | 9) != lava && matches!(s >> 4, 8..=11);
        let pass = if lava { Pass::Opaque } else { Pass::Blend };
        let rgb = self.base_color(l, l.tint, at);
        let h = [
            [
                self.corner_h(at, &same, 0, 0),
                self.corner_h(at, &same, 0, 1),
            ],
            [
                self.corner_h(at, &same, 1, 0),
                self.corner_h(at, &same, 1, 1),
            ],
        ];
        let own = self.light_at(at, [0; 3]);
        // `BlockFluidRenderer.renderFluid`: a rendered top is lowered by `f8`, and the sides follow it.
        let drop = if same(self.st(at, DIRS[UP])) {
            0.0
        } else {
            LIQUID_EDGE
        };
        let h = h.map(|r| r.map(|y| y - drop));
        let gap = self.liquid_gap_above(at, &same);
        let flow = self.flow_angle(at, state, &same);
        for (f, &dir) in DIRS.iter().enumerate() {
            let n = self.st(at, dir);
            // `BlockLiquid.shouldSideBeRendered`: the top face shows even under an opaque block.
            if same(n) || (f != UP && self.opaque(n)) {
                continue;
            }
            let mut light = self.liquid_light(at, f, own);
            if lava {
                light[1] = 1.0;
            }
            let mut verts = self.liquid_face(at, f, &h, (l, flow.filter(|_| f == UP)), rgb, light);
            self.push_quad(pass, verts, false);
            if f >= NORTH || (f == UP && gap) {
                verts.reverse();
                self.push_quad(pass, verts, false);
            }
        }
    }

    /// `BlockLiquid.getMixedBrightnessForBlock` of the cell a face looks at: the brighter of it and the cell above it
    /// (the top reads its own cell, the bottom the cell below).
    fn liquid_light(&self, at: [i32; 3], f: usize, own: [f32; 2]) -> [f32; 2] {
        let brighter = |a: [f32; 2], b: [f32; 2]| [a[0].max(b[0]), a[1].max(b[1])];
        match f {
            UP => brighter(own, self.light_at(at, [0, 1, 0])),
            DOWN => brighter(self.light_at(at, DIRS[f]), own),
            _ => {
                let d = DIRS[f];
                brighter(self.light_at(at, d), self.light_at(at, [d[0], 1, d[2]]))
            }
        }
    }

    /// `LiquidRenderer` draws sides from both sides, and the top too while a cell above is open
    /// (`isNeighboringGap`).
    fn liquid_gap_above(&self, at: [i32; 3], same: &dyn Fn(u16) -> bool) -> bool {
        (-1..=1).any(|dx| {
            (-1..=1).any(|dz| {
                let s = self.st(at, [dx, 1, dz]);
                !same(s) && !self.opaque(s)
            })
        })
    }

    fn liquid_face(
        &self,
        at: [i32; 3],
        f: usize,
        h: &[[f32; 2]; 2],
        (l, angle): (&Look, Option<f32>),
        rgb: [f32; 3],
        light: [f32; 2],
    ) -> [Vertex; 4] {
        let k = self.lit(SHADE[f]);
        // `BlockFluidRenderer`: a flowing top uses the `_flow` sprite turned by the flow angle.
        let tex = match angle {
            Some(_) => l.tex[2],
            None => l.tex[f],
        };
        CORNERS[f].map(|c| {
            let y = if c[1] > 0.5 {
                h[c[0] as usize][c[2] as usize]
            } else {
                0.0
            };
            let p = [c[0], y, c[2]];
            // The side quads sit `f8` inside the block, so they never fight the neighbour's faces.
            let mut q = p;
            if f >= NORTH {
                let axis = if f < WEST { 2 } else { 0 };
                q[axis] = if DIRS[f][axis] < 0 {
                    LIQUID_EDGE
                } else {
                    1.0 - LIQUID_EDGE
                };
            }
            Vertex {
                pos: [
                    at[0] as f32 + q[0],
                    at[1] as f32 + q[1],
                    at[2] as f32 + q[2],
                ],
                uv: self.atlas.uv(
                    tex,
                    angle.map_or_else(|| liquid_uv(f, p), |a| flow::flow_uv(a, c)),
                ),
                color: [rgb[0] * k, rgb[1] * k, rgb[2] * k, 1.0],
                light,
            }
        })
    }

    fn corner_h(&self, at: [i32; 3], same: &dyn Fn(u16) -> bool, cx: i32, cz: i32) -> f32 {
        let (mut f, mut n) = (0.0f32, 0.0f32);
        for i in 0..4 {
            let d = [cx - (i & 1), 0, cz - (i >> 1 & 1)];
            if same(self.st(at, [d[0], 1, d[2]])) {
                return 1.0;
            }
            let s = self.st(at, d);
            if same(s) {
                let m = s & 15;
                let pct = (if m >= 8 { 0 } else { m } + 1) as f32 / 9.0;
                if m >= 8 || m == 0 {
                    f += pct * 10.0;
                    n += 10.0;
                }
                f += pct;
                n += 1.0;
            } else if !material_solid(s) {
                f += 1.0;
                n += 1.0;
            }
        }
        1.0 - f / n
    }

    /// The three crossed planes of a brewing stand; a set bottle bit shows the bottle half of the texture.
    fn brewing_spokes(&mut self, at: [i32; 3], bottles: u16) {
        let tex = "brewing_stand";
        let light = self.light_at(at, [0; 3]);
        for (tip, i) in BREWING_SPOKES {
            let (u_centre, u_tip) = if bottles >> i & 1 == 1 {
                (0.5, 0.0)
            } else {
                (0.5, 1.0)
            };
            let ends = [([8.0, 8.0], u_centre), (tip, u_tip)];
            let corner = |(xz, u): ([f32; 2], f32), y: f32| Vertex {
                pos: [
                    at[0] as f32 + xz[0] / 16.0,
                    at[1] as f32 + y,
                    at[2] as f32 + xz[1] / 16.0,
                ],
                uv: self.atlas.uv(tex, [u, 1.0 - y]),
                color: [1.0, 1.0, 1.0, 1.0],
                light,
            };
            let quad = [
                corner(ends[0], 0.0),
                corner(ends[1], 0.0),
                corner(ends[1], 1.0),
                corner(ends[0], 1.0),
            ];
            let mut back = quad;
            back.reverse();
            self.push_quad(Pass::Opaque, quad, false);
            self.push_quad(Pass::Opaque, back, false);
        }
    }

    /// Quads baked from the block's vanilla model: explicit uv, face and element rotation are kept.
    fn modelled(&mut self, at: [i32; 3], quads: &[Quad], l: &Look, state: u16) {
        let (plain, tinted) = (
            self.base_color(l, Tint::None, at),
            self.base_color(l, l.tint, at),
        );
        for q in quads {
            let rgb = if q.tint { tinted } else { plain };
            if !model_face_visible(q, state, self.fancy, |dx, dy, dz| self.st(at, [dx, dy, dz])) {
                continue;
            }
            // `fillQuadBounds`: a flat quad is on the boundary when `isFullCube`, which only the end portal frame
            // among the modelled blocks keeps at its default of true.
            let on_boundary = q.on_boundary || (q.planar && state >> 4 == 120);
            let light_face = q.cull.or(on_boundary.then_some(q.face));
            let flat_light = self.light_at(at, light_face.map_or([0; 3], |f| DIRS[f]));
            let smooth = self.smooth && !self.flat && crate::blocks::emission(state) == 0;
            let axis = q.smooth_axis().filter(|_| smooth);
            let verts = std::array::from_fn(|i| {
                let (light, ao) = axis.map_or((flat_light, 1.0), |a| {
                    self.model_corner(at, q.face, a, q.pos[i], !on_boundary)
                });
                let shade = if q.shade { SHADE[q.shade_face] } else { 1.0 };
                let k = if q.shade || ao < 1.0 {
                    self.lit(shade * ao)
                } else {
                    1.0
                };
                Vertex {
                    pos: [0, 1, 2].map(|a| at[a] as f32 + q.pos[i][a]),
                    uv: self.atlas.uv(&q.tex, q.uv[i]),
                    color: [rgb[0] * k, rgb[1] * k, rgb[2] * k, 1.0],
                    light,
                }
            });
            self.push_quad(Pass::Opaque, verts, false);
        }
    }

    /// `AmbientOcclusionFace` for a flat model quad: the four face-corner values of `smooth`, blended by the
    /// vertex position inside the face plane (the quad is the part of the plane it covers).
    fn model_corner(
        &self,
        at: [i32; 3],
        face: usize,
        axis: usize,
        p: [f32; 3],
        inset: bool,
    ) -> ([f32; 2], f32) {
        let (b, c) = match axis {
            0 => (1, 2),
            1 => (0, 2),
            _ => (0, 1),
        };
        let (u, v) = (p[b], p[c]);
        let mut light = [0.0; 2];
        let mut ao = 0.0;
        for (cu, cv) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
            let w = (if cu == 1 { u } else { 1.0 - u }) * (if cv == 1 { v } else { 1.0 - v });
            let mut corner = [0.0; 3];
            corner[b] = cu as f32;
            corner[c] = cv as f32;
            let (l, a) = self.smooth(at, face, corner, inset);
            light[0] += l[0] * w;
            light[1] += l[1] * w;
            ao += a * w;
        }
        (light, ao)
    }

    /// `AmbientOcclusionFace` samples on the far side of the slab face's block boundary.
    fn slab_side_corners(&self, at: [i32; 3], face: usize) -> [([f32; 2], f32); 4] {
        let dir = DIRS[face];
        let axis = if face <= SOUTH { 0 } else { 2 };
        let adjacent = [0, 1, 2].map(|i| at[i] + dir[i]);
        let ao = |d| {
            if is_ao_normal_cube(self.st(adjacent, d)) {
                0.2
            } else {
                1.0
            }
        };
        let base_light = self.slab_side_light(adjacent);
        let base_ao = ao([0; 3]);
        let sample = |d: [i32; 3]| {
            let light = self.slab_side_light([0, 1, 2].map(|i| adjacent[i] + d[i]));
            (if light == [0, 0] { base_light } else { light }, ao(d))
        };
        let edge = |d: [i32; 3]| {
            let beyond = [0, 1, 2].map(|i| d[i] + dir[i]);
            (sample(d), !is_block_translucent(self.st(adjacent, beyond)))
        };
        let vertical = [-1, 1].map(|y| edge([0, y, 0]));
        let horizontal = [-1, 1].map(|sign| {
            let mut d = [0; 3];
            d[axis] = sign;
            edge(d)
        });
        CORNERS[face].map(|p| {
            let h = p[axis] as usize;
            let v = p[1] as usize;
            let ((h_light, h_ao), h_blocks) = horizontal[h];
            let ((v_light, v_ao), v_blocks) = vertical[v];
            // Vanilla's first neighbor pair is horizontal on SOUTH and vertical on the other sides.
            let (d_light, d_ao) = match (h_blocks && v_blocks, face) {
                (true, SOUTH) => (h_light, h_ao),
                (true, _) => (v_light, v_ao),
                (false, _) => {
                    let mut d = [0, 2 * v as i32 - 1, 0];
                    d[axis] = 2 * h as i32 - 1;
                    sample(d)
                }
            };
            let light = [0, 1]
                .map(|i| f32::from(h_light[i] + v_light[i] + d_light[i] + base_light[i]) * 0.25);
            (light, (h_ao + v_ao + d_ao + base_ao) * 0.25)
        })
    }

    /// Blend the full-height corner samples at the slab model's bottom and top.
    fn slab_side_lighting(&self, at: [i32; 3], face: usize, b: &Bx) -> [([f32; 2], f32); 4] {
        let corners = self.slab_side_corners(at, face);
        std::array::from_fn(|i| {
            // The last two vertices reverse the horizontal order of the first two.
            let side = i.min(3 - i);
            let (low, low_ao) = corners[side];
            let (high, high_ao) = corners[3 - side];
            let y = if i < 2 { b.min[1] } else { b.max[1] };
            let light = [0, 1].map(|j| (low[j] * (1.0 - y) + high[j] * y) / 15.0);
            (light, low_ao * (1.0 - y) + high_ao * y)
        })
    }

    fn boxed(
        &mut self,
        at: [i32; 3],
        b: &Bx,
        pass: Pass,
        orient: variants::Orient,
        light: BoxLight,
    ) {
        let l = Look {
            kind: Kind::Shape,
            tint: b.tint,
            color: [0.6; 3],
            tex: b.tex,
        };
        let rgb = self.base_color(&l, b.tint, at);
        for f in 0..6 {
            if b.mask >> f & 1 == 0 {
                continue;
            }
            let on_border = box_on_border(b, f);
            if b.cull && on_border && self.opaque(self.st(at, DIRS[f])) {
                continue;
            }
            let lighting = self.box_face_lighting(at, b, f, light);
            let mut verts = [Vertex::zeroed(); 4];
            for (i, c) in CORNERS[f].iter().enumerate() {
                let p = [0, 1, 2].map(|a| if c[a] > 0.5 { b.max[a] } else { b.min[a] });
                let mut uv = orient.uv(f, p);
                if f == UP {
                    uv = rot_uv(uv, b.rot);
                }
                let (light, ao) = lighting[i];
                let k = self.lit(SHADE[f] * ao);
                verts[i] = Vertex {
                    pos: [
                        at[0] as f32 + p[0],
                        at[1] as f32 + p[1],
                        at[2] as f32 + p[2],
                    ],
                    uv: self.atlas.uv(b.tex[f], uv),
                    color: [rgb[0] * k, rgb[1] * k, rgb[2] * k, 1.0],
                    light,
                };
            }
            self.push_quad(pass, verts, false);
        }
    }

    /// How a fallback box is lit: slab sides and fences (no model here, but vanilla's `fence_*.json`
    /// boxes take smooth lighting) follow smooth lighting; the rest take one flat light per face.
    fn box_light(&self, state: u16) -> BoxLight {
        if !self.smooth || self.flat {
            return BoxLight::Flat;
        }
        match state >> 4 {
            44 | 126 | 182 => BoxLight::Slab,
            85 | 113 | 188..=192 => BoxLight::Smooth,
            _ => BoxLight::Flat,
        }
    }

    fn box_face_lighting(
        &self,
        at: [i32; 3],
        b: &Bx,
        f: usize,
        light: BoxLight,
    ) -> [([f32; 2], f32); 4] {
        let on_border = box_on_border(b, f);
        match light {
            BoxLight::Slab if f >= NORTH => self.slab_side_lighting(at, f, b),
            BoxLight::Smooth => {
                let axis = DIRS[f].iter().position(|d| *d != 0).unwrap_or(1);
                CORNERS[f].map(|c| {
                    let p = [0, 1, 2].map(|a| if c[a] > 0.5 { b.max[a] } else { b.min[a] });
                    self.model_corner(at, f, axis, p, !on_border)
                })
            }
            _ => {
                [(
                    self.flat_light(at, if on_border { DIRS[f] } else { [0; 3] }),
                    1.0,
                ); 4]
            }
        }
    }

    /// `slime.json` second element: a 3..13 px cube inside the shell, drawn on all six faces.
    fn slime_core(&mut self, at: [i32; 3], l: &Look) {
        let core = Bx {
            min: [3.0 / 16.0; 3],
            max: [13.0 / 16.0; 3],
            tex: l.tex,
            tint: Tint::None,
            mask: 0x3f,
            rot: 0,
            cull: false,
        };
        self.boxed(
            at,
            &core,
            Pass::Blend,
            variants::Orient::default(),
            BoxLight::Flat,
        );
    }
}

#[derive(Clone, Copy)]
enum BoxLight {
    Flat,
    Slab,
    Smooth,
}

fn liquid_uv(f: usize, p: [f32; 3]) -> [f32; 2] {
    let uv = face_uv(f, p);
    if f >= NORTH {
        [uv[0] * 0.5, (1.0 - p[1]) * 0.5]
    } else if f == DOWN {
        [p[0], p[2]]
    } else {
        uv
    }
}

/// The vanilla `MathHelper.getPositionRandom` hash for the supplied coordinates.
pub(crate) fn position_random(x: i32, y: i32, z: i32) -> i64 {
    let i = x.wrapping_mul(3129871) as i64 ^ (z as i64).wrapping_mul(116129781) ^ y as i64;
    i.wrapping_mul(i)
        .wrapping_mul(42317861)
        .wrapping_add(i.wrapping_mul(11))
}

/// Quads of a plant model for the block-break overlay (see `plants::cross_quads`).
pub(crate) fn cross_quads(id: u16, at: [i32; 3]) -> Vec<[([f32; 3], [f32; 2]); 4]> {
    plants::cross_quads(id, at)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(f: impl Fn(usize, usize, usize) -> u16) -> Vec<u16> {
        let mut v = vec![0u16; 16 * 16 * HEIGHT];
        for y in 0..HEIGHT {
            for z in 0..16 {
                for x in 0..16 {
                    v[index(x, y, z)] = f(x, y, z);
                }
            }
        }
        v
    }

    fn mesh(c: &[u16], neighbors: [Option<&[u16]>; 8]) -> Meshes {
        mesh_smooth(c, neighbors, true)
    }

    fn mesh_smooth(c: &[u16], neighbors: [Option<&[u16]>; 8], smooth: bool) -> Meshes {
        mesh_chunk(
            &Neighborhood {
                origin: (0, 0),
                center: c,
                neighbors,
                biomes: [None; 9],
                lights: [None; 9],
            },
            &Atlas::flat(),
            smooth,
            true,
        )
    }

    #[test]
    fn buried_section_draws_nothing_like_an_empty_compiled_chunk() {
        let stone = flat(|_, y, _| if y < 48 { 1 << 4 } else { 0 });
        let m = mesh(&stone, [Some(&stone); 8]);
        assert_eq!(m.drawn >> 1 & 1, 0, "section 1 is buried: {:016b}", m.drawn);
        assert_eq!(
            m.drawn >> 2,
            1,
            "only the top stone section draws above 1: {:016b}",
            m.drawn
        );
    }

    #[test]
    fn poppy_quad_centers_match_vanilla_in_terrain_and_damage() {
        let poppy = 38 << 4;
        let mut blocks = vec![0; 16 * 16 * HEIGHT];
        blocks[index(0, 4, 3)] = poppy;
        let vanilla_1_8_9_standard_centers = [
            (0, [16.683_334, 4.5, 3.583_333_3]),
            (1, [16.383_333, 4.5, 19.75]),
        ];
        let atlas = Atlas::flat();
        for (chunk_z, expected) in vanilla_1_8_9_standard_centers {
            let hood = Neighborhood {
                origin: (1, chunk_z),
                center: &blocks,
                neighbors: [None; 8],
                biomes: [None; 9],
                lights: [None; 9],
            };
            let at = [16, 4, chunk_z * 16 + 3];
            let terrain = mesh_chunk(&hood, &atlas, true, true).opaque.vertices;
            let damage = crate::crack::quads(at, poppy, &|_, _, _| 0, &atlas.models, true);
            for (path, vertices, origin) in [
                ("terrain", terrain, [16.0, 0.0, (chunk_z * 16) as f32]),
                ("damage", damage, [0.0; 3]),
            ] {
                assert_eq!(vertices.len(), 16, "{path} at {at:?}");
                for quad in vertices.as_chunks::<4>().0 {
                    let center = [0, 1, 2].map(|axis| {
                        quad.iter().map(|v| v.pos[axis]).sum::<f32>() / 4.0 + origin[axis]
                    });
                    assert!(
                        center
                            .into_iter()
                            .zip(expected)
                            .all(|(a, b)| (a - b).abs() < 1e-5),
                        "{path} at {at:?}: expected {expected:?}, got {center:?}",
                    );
                }
            }
        }
    }

    #[test]
    fn cutout_layer_blocks_skip_mip_levels_and_solid_ones_keep_them() {
        // Poppy (`CUTOUT`), oak leaves (`MIPPED_CUTOUT`) and stone (`SOLID`) side by side.
        let c = flat(|x, y, z| match (x, y, z) {
            (2, 70, 4) => 38 << 4,
            (5, 70, 4) => 18 << 4,
            (8, 70, 4) => 1 << 4,
            _ => 0,
        });
        let quads = mesh(&c, [None; 8]).opaque.vertices;
        let by_x = |lo: f32, hi: f32| -> Vec<f32> {
            quads
                .iter()
                .filter(|v| (lo..hi).contains(&v.pos[0]))
                .map(|v| v.color[3])
                .collect()
        };
        let (poppy, leaves, stone) = (by_x(1.5, 3.6), by_x(5.0, 6.0), by_x(8.0, 9.0));
        assert!(!poppy.is_empty() && poppy.iter().all(|&a| a == UNMIPPED));
        assert!(!leaves.is_empty() && leaves.iter().all(|&a| a == 1.0));
        assert!(!stone.is_empty() && stone.iter().all(|&a| a == 1.0));
    }

    #[test]
    fn fast_leaves_are_solid_and_cull_inner_faces() {
        // Two oak leaves side by side: `BlockLeaves.isOpaqueCube` is `!fancyGraphics`.
        let c = flat(|x, y, z| {
            if y == 70 && z == 4 && (x == 4 || x == 5) {
                18 << 4
            } else {
                0
            }
        });
        let leaves = |fancy| {
            let hood = Neighborhood {
                origin: (0, 0),
                center: &c,
                neighbors: [None; 8],
                biomes: [None; 9],
                lights: [None; 9],
            };
            mesh_chunk(&hood, &Atlas::flat(), true, fancy)
                .opaque
                .vertices
        };
        let (fast, fancy) = (leaves(false), leaves(true));
        assert_eq!(fancy.len(), 12 * 4, "fancy keeps the inner faces");
        assert!(
            fancy.iter().all(|v| v.color[3] == 1.0),
            "fancy is alpha tested"
        );
        assert_eq!(fast.len(), 10 * 4, "fast hides the shared faces");
        assert!(
            fast.iter().all(|v| v.color[3] > 1.5),
            "fast skips the alpha test"
        );
    }

    #[test]
    fn flat_lighting_gives_every_face_one_light() {
        // The block above-beside shades the top corners next to it only under smooth lighting.
        let c = flat(|x, y, z| match (x, y, z) {
            (4, 70, 4) | (5, 71, 4) => 1 << 4,
            _ => 0,
        });
        let faces_equal = |m: &Meshes| {
            m.opaque
                .vertices
                .chunks(4)
                .all(|q| q.iter().all(|v| v.light == q[0].light))
        };
        assert!(!faces_equal(&mesh_smooth(&c, [None; 8], true)));
        assert!(faces_equal(&mesh_smooth(&c, [None; 8], false)));
    }

    #[test]
    fn single_block_has_six_faces() {
        let c = flat(|x, y, z| if (x, y, z) == (4, 70, 4) { 1 << 4 } else { 0 });
        let m = mesh(&c, [None; 8]);
        assert_eq!(m.opaque.vertices.len(), 24);
        assert_eq!(m.opaque.indices.len(), 36);
    }

    #[test]
    fn adjacent_blocks_hide_shared_faces() {
        let c = flat(|x, y, z| {
            if y == 70 && z == 4 && (x == 4 || x == 5) {
                1 << 4
            } else {
                0
            }
        });
        assert_eq!(mesh(&c, [None; 8]).opaque.vertices.len(), 10 * 4);
    }

    #[test]
    fn neighbor_chunk_hides_border_face() {
        let a = flat(|x, y, z| if (x, y, z) == (15, 70, 4) { 1 << 4 } else { 0 });
        let b = flat(|x, y, z| if (x, y, z) == (0, 70, 4) { 1 << 4 } else { 0 });
        let alone = mesh(&a, [None; 8]);
        let next = mesh(&a, [None, None, None, None, Some(&b), None, None, None]);
        assert_eq!(alone.opaque.vertices.len() - next.opaque.vertices.len(), 4);
    }

    #[test]
    fn water_next_to_water_is_culled_and_goes_to_water_mesh() {
        let c = flat(|x, y, z| {
            if y == 60 && z == 4 && (x == 4 || x == 5) {
                9 << 4
            } else {
                0
            }
        });
        let m = mesh(&c, [None; 8]);
        assert!(m.opaque.is_empty());
        // 2 tops and 2 bottoms, plus 6 open sides drawn from both sides and 2 top back faces (air above).
        assert_eq!(m.water.vertices.len(), 18 * 4);
        // Corners average with the empty neighbours, so a lone source block is lower than 8/9.
        assert!(m.water.vertices.iter().all(|v| v.pos[1] < 60.89));
        assert!(m.water.vertices.iter().any(|v| v.pos[1] > 60.6));
    }

    #[test]
    fn water_top_is_lowered_and_sides_sit_inside_the_block() {
        // `BlockFluidRenderer.f8` = 0.001: the top drops by it, the side quads follow the top and move inward.
        let c = flat(|x, y, z| if (x, y, z) == (4, 60, 4) { 9 << 4 } else { 0 });
        let m = mesh(&c, [None; 8]);
        let quads: Vec<_> = m.water.vertices.chunks(4).collect();
        let near = |a: f32, b: f32| (a - b).abs() < 1e-4;
        let lone_corner = 60.0 + 1.0 - (1.0 / 9.0 * 11.0 + 3.0) / 14.0 - 0.001;
        let tops: Vec<_> = quads
            .iter()
            .filter(|q| {
                q.iter()
                    .all(|v| v.pos[1] > 60.5 && near(v.pos[1], q[0].pos[1]))
            })
            .collect();
        assert!(tops
            .iter()
            .any(|q| q.iter().any(|v| near(v.pos[1], lone_corner))));
        let sides: Vec<_> = quads
            .iter()
            .filter(|q| {
                q.iter().any(|v| v.pos[1] > 60.5)
                    && q.iter().any(|v| v.pos[1] == 60.0)
                    && (q.iter().all(|v| v.pos[0] == q[0].pos[0])
                        || q.iter().all(|v| v.pos[2] == q[0].pos[2]))
            })
            .collect();
        assert_eq!(sides.len(), 8, "four sides, each drawn from both sides");
        for q in sides {
            let axis = if q.iter().all(|v| v.pos[0] == q[0].pos[0]) {
                0
            } else {
                2
            };
            let edge = q[0].pos[axis] - 4.0;
            assert!(near(edge, 0.001) || near(edge, 0.999), "{edge}");
            assert!(q.iter().all(|v| near(v.pos[axis], q[0].pos[axis])));
            assert!(q.iter().all(|v| v.pos[1] == 60.0 || v.pos[1] < 60.7));
        }
    }

    #[test]
    fn water_side_light_is_the_brighter_of_the_neighbour_and_the_cell_above_it() {
        // `BlockLiquid.getMixedBrightnessForBlock`: a side face reads the neighbour and the cell over it, not its own cell.
        let c = flat(|x, y, z| match (x, y, z) {
            (4, 60, 4) => 9 << 4,
            (3, 61, 4) => 89 << 4,
            _ => 0,
        });
        let hood = Neighborhood {
            origin: (0, 0),
            center: &c,
            neighbors: [None; 8],
            biomes: [None; 9],
            lights: [None; 9],
        };
        let m = mesh_chunk(&hood, &Atlas::flat(), true, true);
        let west: Vec<_> = m
            .water
            .vertices
            .chunks(4)
            .filter(|q| q.iter().all(|v| (v.pos[0] - 4.001).abs() < 1e-4))
            .collect();
        assert!(!west.is_empty());
        let light = Light::compute(&hood, true);
        let (side, above) = (light.get(3, 60, 4), light.get(3, 61, 4));
        let want = [
            f32::from(side.0.max(above.0)) / 15.0,
            f32::from(side.1.max(above.1)) / 15.0,
        ];
        assert!(west.iter().all(|q| q.iter().all(|v| v.light == want)));
    }

    #[test]
    fn water_under_water_is_full_height() {
        let c = flat(|x, y, z| {
            if (x, z) == (4, 4) && (59..=60).contains(&y) {
                9 << 4
            } else {
                0
            }
        });
        let m = mesh(&c, [None; 8]);
        assert!(m
            .water
            .vertices
            .iter()
            .any(|v| (v.pos[1] - 60.698).abs() < 1e-3));
        assert!(m.water.vertices.iter().all(|v| v.pos[1] <= 60.9));
        assert!(m.water.vertices.iter().any(|v| v.pos[1] == 60.0));
    }

    #[test]
    fn corner_next_to_a_wall_is_darker_than_open_floor() {
        // Floor at y=59 with a pillar at (5,60,4): the floor vertex touching the pillar is occluded.
        let c = flat(|x, y, z| match (x, y, z) {
            (_, 0..=59, _) => 1 << 4,
            (5, 60, 4) => 1 << 4,
            _ => 0,
        });
        let m = mesh(&c, [None; 8]);
        let at = |x: f32, z: f32| {
            m.opaque
                .vertices
                .iter()
                .filter(|v| v.pos == [x, 60.0, z])
                .map(|v| v.color[0])
                .fold(f32::MAX, f32::min)
        };
        assert!(at(5.0, 4.0) < at(8.0, 8.0) * 0.8);
    }

    #[test]
    fn bottom_slab_is_half_height() {
        let c = flat(|x, y, z| if (x, y, z) == (4, 70, 4) { 44 << 4 } else { 0 });
        let m = mesh(&c, [None; 8]);
        assert!(m.opaque.vertices.iter().all(|v| v.pos[1] <= 70.5));
        assert!(m.opaque.vertices.iter().any(|v| v.pos[1] == 70.5));
    }

    #[test]
    fn fence_post_side_darkens_toward_the_floor() {
        let c = flat(|x, y, z| match (x, y, z) {
            (_, 69, _) => 1 << 4,
            (4, 70, 4) => 85 << 4,
            _ => 0,
        });
        for (smooth, bottom) in [(true, 0.6), (false, 1.0)] {
            let mesh = mesh_smooth(&c, [None; 8], smooth);
            let west = mesh
                .opaque
                .vertices
                .as_chunks::<4>()
                .0
                .iter()
                .find(|q| q.iter().all(|v| v.pos[0] == 4.0 + 6.0 / 16.0))
                .expect("post west side");
            for v in west {
                let want = 0.6 * SHADE[WEST] * if v.pos[1] == 70.0 { bottom } else { 1.0 };
                assert!((v.color[0] - want).abs() < 1e-6, "{v:?}");
            }
        }
    }

    #[test]
    fn lower_stone_slab_side_blends_floor_occlusion_over_half_its_height() {
        let c = flat(|x, y, z| match (x, y, z) {
            (_, 69, _) => 1 << 4,
            (4, 70, 4) => 44 << 4,
            _ => 0,
        });
        for (smooth, expected) in [(true, [0.6, 0.8]), (false, [1.0; 2])] {
            let mesh = mesh_smooth(&c, [None; 8], smooth);
            let sides: Vec<_> = mesh
                .opaque
                .vertices
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|q| q[0].pos[1] == 70.0 && q[2].pos[1] == 70.5)
                .collect();
            assert_eq!(sides.len(), 4);
            for q in sides {
                let face = if q[0].pos[0] == q[1].pos[0] {
                    WEST
                } else {
                    NORTH
                };
                for (i, v) in q.iter().enumerate() {
                    let want = 0.6 * SHADE[face] * expected[i / 2];
                    assert!((v.color[0] - want).abs() < 1e-6, "{v:?}");
                }
            }
        }
    }

    #[test]
    fn lower_stone_slab_side_uses_vanillas_neighbor_order_for_blocked_diagonals() {
        for (blocker, south_ao) in [
            (30 << 4, 0.8),
            (crate::flower_pot_state(38, 0), 0.6),
            (crate::flower_pot_state(38, 8), 0.6),
        ] {
            let c = flat(|x, y, z| match (x, y, z) {
                (_, 69, _) | (3, 70, 2) => 1 << 4,
                (3, 70, 6) => blocker,
                (4, 70, 4) => 44 << 4,
                _ => 0,
            });
            let mesh = mesh_smooth(&c, [None; 8], true);
            for (z, ao) in [(4.0, 0.6), (5.0, south_ao)] {
                let corner = mesh
                    .opaque
                    .vertices
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .find(|q| q[2].pos[1] == 70.5 && q.iter().all(|v| v.pos[2] == z))
                    .unwrap()
                    .iter()
                    .find(|v| v.pos == [4.0, 70.0, z])
                    .unwrap();
                assert!((corner.color[0] - 0.6 * SHADE[NORTH] * ao).abs() < 1e-6);
            }
        }
    }

    #[test]
    fn lower_stone_slab_side_uses_vanilla_occlusion_for_slime_and_barriers() {
        for (id, ao) in [(165, 0.8), (166, 1.0)] {
            for sample in [(4, 70, 3), (3, 70, 3), (4, 69, 3), (3, 69, 3)] {
                let c = flat(|x, y, z| match (x, y, z) {
                    (4, 70, 4) => 44 << 4,
                    p if p == sample => id << 4,
                    _ => 0,
                });
                let mesh = mesh(&c, [None; 8]);
                let corner = mesh
                    .opaque
                    .vertices
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .find(|q| q[2].pos[1] == 70.5 && q.iter().all(|v| v.pos[2] == 4.0))
                    .unwrap()
                    .iter()
                    .find(|v| v.pos == [4.0, 70.0, 4.0])
                    .unwrap();
                assert!((corner.color[0] - 0.6 * SHADE[NORTH] * ao).abs() < 1e-6);
            }
        }
    }

    #[test]
    fn lower_stone_slab_side_reads_light_below_and_beyond_the_chunk_border() {
        let c = flat(|x, y, z| if (x, y, z) == (15, 70, 4) { 44 << 4 } else { 0 });
        let dark = vec![0; c.len()];
        for (source, flooded_level) in [((0, 69, 4), 14.25), ((1, 70, 4), 13.25)] {
            let east = flat(|x, y, z| match (x, y, z) {
                (0, 70, 4) => 44 << 4 | 8,
                p if p == source => 89 << 4,
                _ => 0,
            });
            let mut east_light = dark.clone();
            east_light[index(source.0, source.1, source.2)] = 15;
            let mut server = [None; 9];
            server[4] = Some(dark.as_slice());
            server[5] = Some(east_light.as_slice());
            for (lights, level) in [([None; 9], flooded_level), (server, 15.0)] {
                let hood = Neighborhood {
                    origin: (0, 0),
                    center: &c,
                    neighbors: [None, None, None, None, Some(&east), None, None, None],
                    biomes: [None; 9],
                    lights,
                };
                let mesh = mesh_chunk(&hood, &Atlas::flat(), true, true);
                let corner = mesh
                    .opaque
                    .vertices
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .find(|q| q.iter().all(|v| v.pos[0] == 16.0))
                    .unwrap()
                    .iter()
                    .find(|v| v.pos == [16.0, 70.0, 4.0])
                    .unwrap();
                assert!((corner.light[1] - level / 15.0).abs() < 1e-6, "{corner:?}");
            }
        }
    }

    #[test]
    fn slab_side_at_unloaded_chunk_uses_empty_chunk_light() {
        let c = flat(|x, y, z| match (x, y, z) {
            (15, 70, 4) => 44 << 4,
            (15, 69, 4) => 89 << 4,
            (_, 71, _) => 1 << 4,
            _ => 0,
        });
        let mut sent = vec![0; c.len()];
        sent[index(15, 69, 4)] = 15;
        let mut server = [None; 9];
        server[4] = Some(sent.as_slice());
        for lights in [[None; 9], server] {
            let hood = Neighborhood {
                origin: (0, 0),
                center: &c,
                neighbors: [None; 8],
                biomes: [None; 9],
                lights,
            };
            let mesh = mesh_chunk(&hood, &Atlas::flat(), true, true);
            let side = mesh
                .opaque
                .vertices
                .as_chunks::<4>()
                .0
                .iter()
                .find(|q| {
                    q[0].pos[1] == 70.0 && q[2].pos[1] == 70.5 && q.iter().all(|v| v.pos[0] == 16.0)
                })
                .unwrap();
            assert!(side.iter().all(|v| v.light == [1.0, 0.0]), "{side:?}");
        }
    }

    #[test]
    fn slab_sides_have_no_skylight_at_either_no_sky_world_limit() {
        for (y, meta) in [(0, 0), (HEIGHT - 1, 8)] {
            let c = flat(|x, row, z| match (x, row, z) {
                (4, row, 4) if row == y => 44 << 4 | meta,
                (5, row, 4) if row == y => 44 << 4 | (meta ^ 8),
                _ => 0,
            });
            let dark = vec![0; c.len()];
            let mut server = [None; 9];
            server[4] = Some(dark.as_slice());
            for lights in [[None; 9], server] {
                let hood = Neighborhood {
                    origin: (0, 0),
                    center: &c,
                    neighbors: [None; 8],
                    biomes: [None; 9],
                    lights,
                };
                let mesh = super::mesh(&hood, &Atlas::flat(), true, true, false, false);
                let mut sides = 0;
                for q in mesh.opaque.vertices.as_chunks::<4>().0 {
                    if q[0].pos[1] != q[2].pos[1] {
                        sides += 1;
                        assert!(q.iter().all(|v| v.light == [0.0, 0.0]), "{q:?}");
                    }
                }
                assert_eq!(sides, 8);
            }
        }
    }

    #[test]
    fn plant_is_two_crossed_quads_drawn_from_both_sides() {
        let c = flat(|x, y, z| if (x, y, z) == (4, 70, 4) { 37 << 4 } else { 0 });
        assert_eq!(mesh(&c, [None; 8]).opaque.vertices.len(), 16);
    }

    #[test]
    fn water_top_back_face_needs_a_gap_above() {
        // `LiquidRenderer` draws the top's underside only while `isNeighboringGap` sees a non-opaque cell above.
        let walled = |gap: bool| {
            flat(move |x, y, z| match (x, y, z) {
                (4, 60, 4) => 9 << 4,
                (5, 61, 5) if gap => 0,
                (3..=5, 61, 3..=5) => 1 << 4,
                (3, 60, 4) | (5, 60, 4) | (4, 60, 3) | (4, 60, 5) | (4, 59, 4) => 1 << 4,
                _ => 0,
            })
        };
        assert_eq!(mesh(&walled(false), [None; 8]).water.vertices.len(), 4);
        assert_eq!(mesh(&walled(true), [None; 8]).water.vertices.len(), 8);
    }

    #[test]
    fn stained_glass_pane_blends_and_packed_ice_does_not() {
        let at = |id: u16| flat(move |x, y, z| if (x, y, z) == (4, 70, 4) { id << 4 } else { 0 });
        let pane = mesh(&at(160), [None; 8]);
        assert!(pane.opaque.is_empty() && !pane.water.is_empty());
        let ice = mesh(&at(174), [None; 8]);
        assert!(ice.water.is_empty() && !ice.opaque.is_empty());
    }

    #[test]
    fn nether_portal_is_a_blended_slab() {
        let m = mesh(
            &flat(|x, y, z| if (x, y, z) == (4, 70, 4) { 90 << 4 } else { 0 }),
            [None; 8],
        );
        assert!(m.opaque.is_empty());
        assert_eq!(m.water.vertices.len(), 8, "two broad faces only");
    }

    #[test]
    #[ignore = "needs a JDK and downloads the 1.8.9 client jar"]
    fn unmipped_blocks_are_the_cutout_layer_of_the_1_8_9_jar() {
        let layers = oracle::Oracle::get().run("layer\n").unwrap();
        assert_eq!(layers.len(), 256, "{layers:?}");
        for (id, layer) in layers.iter().enumerate() {
            assert_eq!(
                is_unmipped((id as u16) << 4),
                layer == "Cutout",
                "block {id} is {layer}"
            );
        }
    }
}
