//! `WorldGenMinable` and `BiomeDecorator.generateOres` with the default `ChunkProviderSettings`.

use crate::server::{
    gen::decorate::{area::Area, block},
    JavaRandom,
};

/// One `generateOre` row: the ore state, the vein size, the count and the height range.
struct Ore {
    state: u16,
    size: i32,
    count: i32,
    min: i32,
    max: i32,
}

/// The default `ChunkProviderSettings` ores in `generateOres` order (diorite before granite).
const ORES: [Ore; 10] = [
    Ore {
        state: 3 << 4,
        size: 33,
        count: 10,
        min: 0,
        max: 256,
    },
    Ore {
        state: 13 << 4,
        size: 33,
        count: 8,
        min: 0,
        max: 256,
    },
    Ore {
        state: 1 << 4 | 3,
        size: 33,
        count: 10,
        min: 0,
        max: 80,
    },
    Ore {
        state: 1 << 4 | 1,
        size: 33,
        count: 10,
        min: 0,
        max: 80,
    },
    Ore {
        state: 1 << 4 | 5,
        size: 33,
        count: 10,
        min: 0,
        max: 80,
    },
    Ore {
        state: 16 << 4,
        size: 17,
        count: 20,
        min: 0,
        max: 128,
    },
    Ore {
        state: 15 << 4,
        size: 9,
        count: 20,
        min: 0,
        max: 64,
    },
    Ore {
        state: 14 << 4,
        size: 9,
        count: 2,
        min: 0,
        max: 32,
    },
    Ore {
        state: 73 << 4,
        size: 8,
        count: 8,
        min: 0,
        max: 16,
    },
    Ore {
        state: 56 << 4,
        size: 8,
        count: 1,
        min: 0,
        max: 16,
    },
];

/// `BiomeDecorator.generateOres` for the chunk at block `[x0, z0]`: `genStandardOre1` for each
/// row (all rows have `min < max`) then `genStandardOre2` for lapis (size 7, centre 16, spread 16).
pub(in crate::server::gen::decorate) fn ores(a: &mut Area, r: &mut JavaRandom, [x0, z0]: [i32; 2]) {
    for o in &ORES {
        for _ in 0..o.count {
            let x = x0 + r.next_int(16);
            let y = r.next_int(o.max - o.min) + o.min;
            let z = z0 + r.next_int(16);
            ore(a, r, [x, y, z], o.state, o.size);
        }
    }
    let x = x0 + r.next_int(16);
    let y = r.next_int(16) + r.next_int(16);
    let z = z0 + r.next_int(16);
    ore(a, r, [x, y, z], 21 << 4, 7);
}

/// `WorldGenMinable(state, amount).generate`: a vein of spheres along a line, replacing stone
/// (any variant, `BlockHelper.forBlock(Blocks.stone)`).
pub(in crate::server::gen::decorate) fn ore(
    a: &mut Area,
    r: &mut JavaRandom,
    [x, y, z]: [i32; 3],
    state: u16,
    amount: i32,
) {
    let f = r.next_float() * std::f32::consts::PI;
    let (s, c, n) = (crate::sin(f), crate::cos(f), amount as f32);
    let x1 = f64::from((x + 8) as f32 + s * n / 8.0);
    let x2 = f64::from((x + 8) as f32 - s * n / 8.0);
    let z1 = f64::from((z + 8) as f32 + c * n / 8.0);
    let z2 = f64::from((z + 8) as f32 - c * n / 8.0);
    let y1 = f64::from(y + r.next_int(3) - 2);
    let y2 = f64::from(y + r.next_int(3) - 2);
    for i in 0..amount {
        let t = i as f32 / n;
        let centre = [
            x1 + (x2 - x1) * f64::from(t),
            y1 + (y2 - y1) * f64::from(t),
            z1 + (z2 - z1) * f64::from(t),
        ];
        let size = r.next_double() * f64::from(amount) / 16.0;
        let w = f64::from(crate::sin(std::f32::consts::PI * t) + 1.0) * size + 1.0;
        blob(a, centre, w, state);
    }
}

/// One sphere of `WorldGenMinable` (width and height are equal) around `centre`.
fn blob(a: &mut Area, [cx, cy, cz]: [f64; 3], w: f64, state: u16) {
    let h = w / 2.0;
    let lo = |c: f64| (c - h).floor() as i32;
    let hi = |c: f64| (c + h).floor() as i32;
    for x in lo(cx)..=hi(cx) {
        let dx = (f64::from(x) + 0.5 - cx) / h;
        if dx * dx >= 1.0 {
            continue;
        }
        for y in lo(cy)..=hi(cy) {
            let dy = (f64::from(y) + 0.5 - cy) / h;
            if dx * dx + dy * dy >= 1.0 {
                continue;
            }
            for z in lo(cz)..=hi(cz) {
                let dz = (f64::from(z) + 0.5 - cz) / h;
                if dx * dx + dy * dy + dz * dz < 1.0 && block::id(a.block([x, y, z])) == 1 {
                    a.put([x, y, z], state);
                }
            }
        }
    }
}
