//! Asset loading from the 1.8.9 client jar (or an extracted copy): block atlas and the ascii font.

use crate::animation::Animation;
use crate::biome::Colormaps;
use crate::blocks::texture_names;
use crate::mip;
use crate::models::Models;
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};

const TILE: usize = 16;
const COLUMNS: usize = 16;
/// Gutter on each side of every atlas sprite: `1 << 4` px (the most mip levels), so every level keeps at least 1 px.
/// It repeats the sprite's edge texels: llvmpipe can sample a little past a sprite edge on faces at a grazing angle,
/// and a transparent neighbour sprite there fails the alpha test and lets the sky show through (#1039).
pub(crate) const PAD: usize = 16;
/// The wgpu default `max_texture_dimension_2d`, which every adapter offers; the block atlas and the entity skin atlas stay within it.
const MAX_ATLAS_SIDE: usize = 8192;

pub enum AssetSource {
    Jar(zip::ZipArchive<std::fs::File>),
    Dir(PathBuf),
    /// `FallbackResourceManager`: the selected resource packs, top first, over the client jar.
    Layers(Vec<AssetSource>),
}

impl AssetSource {
    pub fn open(path: &Path) -> Option<AssetSource> {
        if path.is_dir() {
            return Some(AssetSource::Dir(path.to_path_buf()));
        }
        let file = std::fs::File::open(path).ok()?;
        zip::ZipArchive::new(file).ok().map(AssetSource::Jar)
    }

    /// `packs` (top first, each a zip or a folder) over `base`; a pack that cannot be opened is
    /// skipped, as vanilla skips it.
    pub fn layered(packs: &[PathBuf], base: &Path) -> Option<AssetSource> {
        let base = Self::open(base)?;
        if packs.is_empty() {
            return Some(base);
        }
        let mut layers: Vec<AssetSource> = packs.iter().filter_map(|p| Self::open(p)).collect();
        layers.push(base);
        Some(AssetSource::Layers(layers))
    }

    /// `name` is a jar path such as `assets/minecraft/textures/font/ascii.png`.
    pub fn read(&mut self, name: &str) -> Option<Vec<u8>> {
        match self {
            AssetSource::Jar(zip) => {
                let mut bytes = Vec::new();
                zip.by_name(name).ok()?.read_to_end(&mut bytes).ok()?;
                Some(bytes)
            }
            AssetSource::Dir(dir) => {
                let stripped = name.strip_prefix("assets/").unwrap_or(name);
                std::fs::read(dir.join(name))
                    .or_else(|_| std::fs::read(dir.join(stripped)))
                    .ok()
            }
            AssetSource::Layers(layers) => layers.iter_mut().find_map(|l| l.read(name)),
        }
    }

    /// `getAllResources`: every layer's copy of `name`, bottom first.
    pub fn read_all(&mut self, name: &str) -> Vec<Vec<u8>> {
        match self {
            AssetSource::Layers(layers) => layers
                .iter_mut()
                .rev()
                .flat_map(|l| l.read_all(name))
                .collect(),
            single => single.read(name).into_iter().collect(),
        }
    }
}

pub struct Image {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

pub fn decode_png(bytes: &[u8]) -> Option<Image> {
    let mut decoder = png::Decoder::new(bytes);
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    buf.truncate(info.buffer_size());
    let rgba = match info.color_type {
        png::ColorType::Rgba => buf,
        png::ColorType::Rgb => buf
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect(),
        png::ColorType::GrayscaleAlpha => buf
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[0], p[0], p[1]])
            .collect(),
        png::ColorType::Grayscale => buf.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::Indexed => return None,
    };
    Some(Image {
        width: info.width as usize,
        height: info.height as usize,
        rgba,
    })
}

pub fn encode_png(path: &Path, width: u32, height: u32, rgba: &[u8]) -> std::io::Result<()> {
    let file = std::io::BufWriter::new(std::fs::File::create(path)?);
    let mut encoder = png::Encoder::new(file, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(std::io::Error::other)?;
    writer.write_image_data(rgba).map_err(std::io::Error::other)
}

/// Block texture atlas: square tiles in a grid, `tile` px wide (the largest block texture, rounded up to a power of two, at least 16), each inside a [`PAD`] px gutter; tile 0 is solid white (flat colors use it).
pub struct Atlas {
    pub textured: bool,
    pub width: u32,
    pub height: u32,
    pub tile: u32,
    pub rgba: Vec<u8>,
    pub(crate) cells: HashMap<String, u32>,
    /// Animated cells (`.png.mcmeta`), stepped by [`crate::animation::Animator`].
    pub(crate) animations: Vec<Animation>,
    /// Grass and foliage color maps of the biome tints.
    pub colormaps: Colormaps,
    /// Blocks drawn from their vanilla models.
    pub(crate) models: Models,
}

impl Atlas {
    /// Only the white tile: every block draws with its flat color.
    pub fn flat() -> Atlas {
        Atlas {
            textured: false,
            width: TILE as u32,
            height: TILE as u32,
            tile: TILE as u32,
            rgba: vec![255; TILE * TILE * 4],
            cells: HashMap::new(),
            animations: Vec::new(),
            colormaps: Colormaps::plains(),
            models: Models::default(),
        }
    }

    pub fn from_assets(source: &mut AssetSource) -> Atlas {
        let models = Models::load(source);
        let mut names: Vec<String> = texture_names().into_iter().map(String::from).collect();
        names.extend(models.textures().iter().map(|t| t.to_string()));
        names.sort_unstable();
        names.dedup();
        let mut images: Vec<Image> = Vec::with_capacity(names.len());
        for name in &names {
            let path = format!("assets/minecraft/textures/blocks/{name}.png");
            let image = source.read(&path).and_then(|b| decode_png(&b));
            images.push(image.unwrap_or_else(|| Image {
                width: 0,
                height: 0,
                rgba: Vec::new(),
            }));
        }
        let loaded = images.iter().filter(|i| i.width > 0).count();
        let rows = (names.len() + 1).div_ceil(COLUMNS);
        let tile = atlas_tile(images.iter().map(|i| i.width.min(i.height)), rows);
        let pitch = tile + 2 * PAD;
        let (w, h) = (COLUMNS * pitch, rows * pitch);
        let mut rgba = vec![0u8; w * h * 4];
        let mut cells = HashMap::new();
        let mut animations = Vec::new();
        let white = Image {
            width: 1,
            height: 1,
            rgba: vec![255; 4],
        };
        blit(&mut rgba, w, tile, 0, &white);
        for (i, (name, image)) in names.iter().zip(&images).enumerate() {
            let cell = i + 1;
            if image.width == 0 {
                blit(&mut rgba, w, tile, cell, &missing_tile());
            } else {
                blit(&mut rgba, w, tile, cell, image);
                let meta = source.read(&format!(
                    "assets/minecraft/textures/blocks/{name}.png.mcmeta"
                ));
                animations.extend(meta.and_then(|m| Animation::new(cell as u32, image, tile, &m)));
            }
            cells.insert(name.clone(), cell as u32);
        }
        if loaded == 0 {
            eprintln!("ferrocraft-render: no block textures found; blocks use the missing tile");
        }
        Atlas {
            textured: true,
            width: w as u32,
            height: h as u32,
            tile: tile as u32,
            rgba,
            cells,
            animations,
            colormaps: Colormaps::load(source),
            models,
        }
    }
    /// Most mip levels the atlas can hold: the side of a tile halves per level down to 1 px, and the Mipmap Levels
    /// option stops at 4. A flat atlas has none.
    pub(crate) fn max_levels(&self) -> u32 {
        if self.textured {
            4.min(self.tile.ilog2())
        } else {
            0
        }
    }

    /// Side of one grid cell: the tile plus its gutter on both sides.
    pub(crate) fn pitch(&self) -> u32 {
        self.tile + 2 * PAD as u32
    }

    /// Levels 1..=`levels` of the atlas: every sprite tile gets its own [`mip::chain`] and gutter, and the levels are
    /// stitched side by side like level 0.
    pub(crate) fn mips(&self, levels: u32) -> Vec<Vec<u8>> {
        let (width, height) = (self.width as usize, self.height as usize);
        let (tile, pitch) = (self.tile as usize, self.pitch() as usize);
        let mut out: Vec<Vec<u8>> = (1..=levels)
            .map(|l| vec![0; (width >> l) * (height >> l) * 4])
            .collect();
        if levels == 0 {
            // Nothing to build; a flat atlas also has no gutters to read sprites from.
            return out;
        }
        let last = self.cells.values().copied().max().unwrap_or(0) as usize;
        for cell in 0..=last {
            let (ox, oy) = origin(cell, pitch);
            let sprite = self.tile_at(ox + PAD, oy + PAD);
            for (l, level) in mip::chain(&sprite, tile, levels).iter().enumerate() {
                let shift = l + 1;
                blit_level(
                    &mut out[l],
                    &padded(level, tile >> shift, PAD >> shift),
                    width >> shift,
                    (ox >> shift, oy >> shift),
                );
            }
        }
        out
    }

    /// The RGBA pixels of the tile whose top-left corner is `(ox, oy)`.
    fn tile_at(&self, ox: usize, oy: usize) -> Vec<u8> {
        let (width, tile) = (self.width as usize, self.tile as usize);
        let mut out = Vec::with_capacity(tile * tile * 4);
        for y in oy..oy + tile {
            let at = (y * width + ox) * 4;
            out.extend_from_slice(&self.rgba[at..at + tile * 4]);
        }
        out
    }

    /// Atlas coordinates for texture `name` at tile-local `(u, v)` in `0..=1`.
    pub fn uv(&self, name: &str, [u, v]: [f32; 2]) -> [f32; 2] {
        let cell = self.cells.get(name).copied().unwrap_or(0) as usize;
        if !self.textured || cell == 0 {
            return [0.5 / self.width as f32, 0.5 / self.height as f32];
        }
        let (tile, pitch) = (self.tile as usize, self.pitch() as usize);
        let (cx, cy) = origin(cell, pitch);
        let (sx, sy) = ((cx + PAD) as f64, (cy + PAD) as f64);
        // `TextureAtlasSprite.initSprite`: each sprite's bounds shrink by 0.01 atlas px, so a sample on a quad edge
        // never reads the neighbouring sprite.
        let (inset_u, inset_v) = (0.01 / f64::from(self.width), 0.01 / f64::from(self.height));
        let tile = tile as f64;
        [
            ((sx / f64::from(self.width) + inset_u)
                + f64::from(u) * (tile / f64::from(self.width) - 2.0 * inset_u)) as f32,
            ((sy / f64::from(self.height) + inset_v)
                + f64::from(v) * (tile / f64::from(self.height) - 2.0 * inset_v))
                as f32,
        ]
    }

    /// Atlas cell of texture `name`, when the atlas is textured and has it.
    pub(crate) fn cell(&self, name: &str) -> Option<u32> {
        self.cells
            .get(name)
            .copied()
            .filter(|&c| self.textured && c != 0)
    }
}

/// `uv` of a merged quad that repeats the sprite of `cell` once per block: `u` is `TILED + column + (local + 16) / 33`
/// and `v` is `row + (local + 16) / 33`, for sprite coordinates `local` in `-15..=16`. `fs_world` turns it back into the
/// atlas coordinates of [`Atlas::uv`] at the fractional part of `local`, with the mip level of the unrepeated sprite.
pub(crate) fn tiled_uv(cell: u32, [u, v]: [f32; 2]) -> [f32; 2] {
    let cell = cell as usize;
    [
        TILED + (cell % COLUMNS) as f32 + (u + 16.0) / 33.0,
        (cell / COLUMNS) as f32 + (v + 16.0) / 33.0,
    ]
}

/// Lowest `u` of [`tiled_uv`]: every other world vertex has `u` in `0..=1`.
const TILED: f32 = 16.0;

/// Copies the square `tile` into a mip level `width` px wide at `(ox, oy)`.
fn blit_level(level: &mut [u8], tile: &[u8], width: usize, (ox, oy): (usize, usize)) {
    let side = tile.len() / 4;
    let side = side.isqrt();
    for (y, row) in tile.chunks_exact(side * 4).enumerate() {
        let dst = ((oy + y) * width + ox) * 4;
        level[dst..dst + side * 4].copy_from_slice(row);
    }
}

pub(crate) fn missing_tile() -> Image {
    let rgba = (0..TILE * TILE)
        .flat_map(|i| {
            if (i % TILE / 8 + i / TILE / 8).is_multiple_of(2) {
                [248, 0, 248, 255]
            } else {
                [0, 0, 0, 255]
            }
        })
        .collect();
    Image {
        width: TILE,
        height: TILE,
        rgba,
    }
}

/// Tile edge for the block atlas: the largest sprite side, rounded up to a power of two, at least 16,
/// and small enough that the `COLUMNS` x `rows` grid of guttered cells fits the device texture limit (larger packs
/// downsample).
fn atlas_tile(sides: impl Iterator<Item = usize>, rows: usize) -> usize {
    let fit = (MAX_ATLAS_SIDE / rows.max(COLUMNS))
        .saturating_sub(2 * PAD)
        .max(TILE);
    let tile = sides.max().unwrap_or(0).max(TILE).next_power_of_two();
    tile.min(1 << fit.ilog2())
}

/// Top-left corner of grid `cell` (gutter included) in a level whose cells are `pitch` px.
fn origin(cell: usize, pitch: usize) -> (usize, usize) {
    ((cell % COLUMNS) * pitch, (cell / COLUMNS) * pitch)
}

/// The `side` px square `sprite` with a `pad` px border that repeats its edge texels.
pub(crate) fn padded(sprite: &[u8], side: usize, pad: usize) -> Vec<u8> {
    let full = side + 2 * pad;
    let mut out = Vec::with_capacity(full * full * 4);
    for y in 0..full {
        let row = &sprite[y.saturating_sub(pad).min(side - 1) * side * 4..][..side * 4];
        out.extend(row[..4].repeat(pad));
        out.extend_from_slice(row);
        out.extend(row[(side - 1) * 4..].repeat(pad));
    }
    out
}

/// Nearest-sample the top-left square of `image` to `tile` px (animated strips keep frame 0).
pub(crate) fn resample(image: &Image, tile: usize) -> Vec<u8> {
    let side = image.width.min(image.height).max(1);
    let mut out = Vec::with_capacity(tile * tile * 4);
    for y in 0..tile {
        for x in 0..tile {
            let src = ((y * side / tile) * image.width + x * side / tile) * 4;
            out.extend_from_slice(&image.rgba[src..src + 4]);
        }
    }
    out
}

/// Copy the resampled `image` into grid `cell`, with its gutter.
fn blit(atlas: &mut [u8], atlas_width: usize, tile: usize, cell: usize, image: &Image) {
    let sprite = padded(&resample(image, tile), tile, PAD);
    blit_level(atlas, &sprite, atlas_width, origin(cell, tile + 2 * PAD));
}

/// Vanilla `FontRenderer` metrics: `charWidth` of the 256 `ascii.png` glyphs and the
/// `glyph_sizes.bin` table of the unicode pages (high nibble first column, low nibble last).
pub struct Font {
    pub ascii: [u8; 256],
    pub unicode: Vec<u8>,
    pub force_unicode: bool,
}

impl Font {
    pub fn load(source: &mut AssetSource) -> Option<Font> {
        let image = decode_png(&source.read("assets/minecraft/textures/font/ascii.png")?)?;
        if image.width % 16 != 0 || image.height % 16 != 0 {
            return None;
        }
        let (cell_w, cell_h) = (image.width / 16, image.height / 16);
        let f = 8.0 / cell_w as f64;
        let mut ascii = [0u8; 256];
        for (c, w) in ascii.iter_mut().enumerate() {
            if c == 32 {
                *w = 4;
                continue;
            }
            let (gx, gy) = ((c % 16) * cell_w, (c / 16) * cell_h);
            let used = (0..cell_w).rev().find(|&x| {
                (0..cell_h).any(|y| image.rgba[((gy + y) * image.width + gx + x) * 4 + 3] != 0)
            });
            let columns = used.map_or(0, |x| x + 1);
            *w = ((0.5 + columns as f64 * f) as u8) + 1;
        }
        let mut unicode = source
            .read("assets/minecraft/font/glyph_sizes.bin")
            .unwrap_or_default();
        unicode.resize(65536, 0);
        Some(Font {
            ascii,
            unicode,
            force_unicode: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(side: usize, px: [u8; 4]) -> Image {
        Image {
            width: side,
            height: side,
            rgba: px.repeat(side * side),
        }
    }

    #[test]
    fn tile_follows_largest_sprite_and_uvs_stay_in_cell() {
        assert_eq!(atlas_tile([16, 16].into_iter(), 20), 16);
        assert_eq!(atlas_tile([16, 32, 0].into_iter(), 20), 32);
        assert_eq!(atlas_tile([48].into_iter(), 20), 64);
        // 317 cells = 20 rows: 256x gives 4096x5120, 512x would give 10240 high, over 8192
        assert_eq!(atlas_tile([256].into_iter(), 20), 256);
        assert_eq!(atlas_tile([512, 1024].into_iter(), 20), 256);
        let tile = 32;
        let pitch = tile + 2 * PAD;
        let mut rgba = vec![0u8; 16 * pitch * 2 * pitch * 4];
        blit(&mut rgba, 16 * pitch, tile, 1, &solid(16, [1, 2, 3, 255]));
        blit(&mut rgba, 16 * pitch, tile, 2, &solid(32, [9, 9, 9, 255]));
        // `x`, `y` count from the top-left of the cell's gutter.
        let px = |cell: usize, x: usize, y: usize| {
            let i = (y * 16 * pitch + cell * pitch + x) * 4;
            rgba[i]
        };
        // a 16x sprite scales by 2 and fills its whole 32 px cell; a 32x sprite copies 1:1
        let (a, b) = (PAD, PAD + tile - 1);
        assert_eq!((px(1, a, a), px(1, b, b)), (1, 1));
        assert_eq!((px(2, a, a), px(2, b, b)), (9, 9));
        // The gutter repeats the edge texels, so a sample just past the sprite never reads the neighbour.
        assert_eq!((px(1, 0, 0), px(1, pitch - 1, pitch - 1)), (1, 1));
        assert_eq!((px(2, 0, pitch - 1), px(2, pitch - 1, 0)), (9, 9));
        let atlas = Atlas {
            textured: true,
            width: (16 * pitch) as u32,
            height: (2 * pitch) as u32,
            tile: tile as u32,
            rgba: Vec::new(),
            cells: HashMap::from([("a".to_owned(), 17)]),
            animations: Vec::new(),
            colormaps: Colormaps::plains(),
            models: Models::default(),
        };
        // The cell's corners sit 0.01 atlas px inside it, as in `TextureAtlasSprite.initSprite`.
        let (w, h) = (atlas.width as f32, atlas.height as f32);
        let (iu, iv) = (0.01 / w, 0.01 / h);
        let [u0, v0] = atlas.uv("a", [0.0, 0.0]);
        let [u1, v1] = atlas.uv("a", [1.0, 1.0]);
        let near = |a: f32, b: f32| (a - b).abs() < 1e-6;
        let (start, end) = ((pitch + PAD) as f32, (pitch + PAD + tile) as f32);
        assert!(near(u0, start / w + iu) && near(v0, start / h + iv));
        assert!(near(u1, end / w - iu) && near(v1, end / h - iv));
    }

    #[test]
    fn mip_levels_keep_a_gutter_around_each_sprite() {
        // An opaque sprite next to a transparent cell: every level must keep the opaque border (#1039).
        let tile = 16;
        let pitch = tile + 2 * PAD;
        let (w, h) = (COLUMNS * pitch, pitch);
        let mut rgba = vec![0u8; w * h * 4];
        blit(&mut rgba, w, tile, 0, &solid(16, [7, 7, 7, 255]));
        let atlas = Atlas {
            textured: true,
            width: w as u32,
            height: h as u32,
            tile: tile as u32,
            rgba,
            cells: HashMap::from([("a".to_owned(), 0), ("b".to_owned(), 1)]),
            animations: Vec::new(),
            colormaps: Colormaps::plains(),
            models: Models::default(),
        };
        for (l, level) in atlas.mips(4).iter().enumerate() {
            let shift = l + 1;
            let (lw, side, pad) = (w >> shift, tile >> shift, PAD >> shift);
            let alpha = |x: usize, y: usize| level[(y * lw + x) * 4 + 3];
            assert!(pad >= 1, "level {shift}");
            // The last gutter texel right of the sprite and the first gutter texel of cell 1.
            assert_eq!(alpha(pad + side + pad - 1, pad), 255, "level {shift}");
            assert_eq!(alpha(pitch >> shift, pad), 0, "level {shift}");
        }
    }

    #[test]
    fn read_all_returns_every_layer_bottom_first() {
        let root = std::env::temp_dir().join(format!("assets_read_all_{}", std::process::id()));
        let (top, bottom, empty) = (root.join("top"), root.join("bottom"), root.join("empty"));
        for (dir, text) in [
            (&top, Some("top")),
            (&bottom, Some("bottom")),
            (&empty, None),
        ] {
            std::fs::create_dir_all(dir.join("assets/minecraft/lang")).unwrap();
            if let Some(text) = text {
                std::fs::write(dir.join("assets/minecraft/lang/en_US.lang"), text).unwrap();
            }
        }
        let mut src = AssetSource::Layers(vec![
            AssetSource::Dir(top),
            AssetSource::Dir(empty),
            AssetSource::Dir(bottom),
        ]);
        let name = "assets/minecraft/lang/en_US.lang";
        assert_eq!(
            src.read_all(name),
            vec![b"bottom".to_vec(), b"top".to_vec()]
        );
        assert_eq!(src.read(name), Some(b"top".to_vec()));
        std::fs::remove_dir_all(root).unwrap();
    }
}
