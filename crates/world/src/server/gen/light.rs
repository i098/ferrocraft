//! Light of a generated chunk as vanilla 1.8.9 leaves it after `World.checkLightFor`: the
//! column sky light of `Chunk.generateSkylightMap` and the light of emitters, spread to the
//! six neighbours less the opacity of each block (at least one).

use std::collections::HashMap;

use super::decorate::{area::Raw, emission, opacity};

/// The width of the 3x3 chunks around the lit chunk.
const W: usize = 48;

/// The sky and block light of chunk `x`, `z`, indexed `y << 8 | z << 4 | x` up to the top of
/// the highest of the 3x3 chunks around it. Light spreads through those chunks, which covers
/// the 15 blocks light can travel.
/// shortcut: chunks that are not in `chunks` count as solid; a gap stays dark until a neighbour
/// is generated, which `finish` always does first.
pub(in crate::server) fn light(chunks: &HashMap<(i32, i32), Raw>, x: i32, z: i32) -> [Vec<u8>; 2] {
    let near: Vec<_> = (0..3)
        .flat_map(|a| (0..3).map(move |b| (a, b)))
        .filter_map(|(cx, cz)| Some((cx, cz, chunks.get(&(x + cx as i32 - 1, z + cz as i32 - 1))?)))
        .collect();
    let h = near
        .iter()
        .filter_map(|(_, _, raw)| {
            (0..65536)
                .filter(|&i| raw.blocks[i] != 0)
                .map(|i| i & 255)
                .max()
        })
        .max()
        .map_or(16, |y| (y + 16) & !15);
    let at = |gx: usize, y: usize, gz: usize| (y * W + gz) * W + gx;
    let mut op = vec![15u8; W * W * h];
    let mut sky = vec![0u8; W * W * h];
    let mut block = vec![0u8; W * W * h];
    for &(cx, cz, raw) in &near {
        for (lx, lz) in (0..16).flat_map(|a| (0..16).map(move |b| (a, b))) {
            let (gx, gz) = (cx * 16 + lx, cz * 16 + lz);
            let mut l = 15;
            for y in (0..h).rev() {
                let s = raw.blocks[lx << 12 | lz << 8 | y];
                let o = opacity(s);
                let i = at(gx, y, gz);
                op[i] = o.min(15) as u8;
                block[i] = emission(s).clamp(0, 15) as u8;
                // `Chunk.generateSkylightMap`: below the first opaque block each block takes one.
                l -= if o == 0 && l != 15 { 1 } else { o }.min(l);
                sky[i] = l as u8;
            }
        }
    }
    spread(&mut sky, &op, h);
    spread(&mut block, &op, h);
    let centre = |v: &[u8]| {
        (0..h << 8)
            .map(|i| v[at(16 + (i & 15), i >> 8, 16 + (i >> 4 & 15))])
            .collect()
    };
    [centre(&sky), centre(&block)]
}

/// `World.checkLightFor` from every lit cell: a neighbour gets the light less its opacity
/// (at least one), brightest first so each cell is set once at its final value.
fn spread(light: &mut [u8], op: &[u8], h: usize) {
    let mut levels: Vec<Vec<u32>> = vec![Vec::new(); 16];
    for (i, &l) in light.iter().enumerate() {
        if l > 1 {
            levels[l as usize].push(i as u32);
        }
    }
    for l in (2..16).rev() {
        let mut k = 0;
        while k < levels[l].len() {
            let i = levels[l][k] as usize;
            k += 1;
            if usize::from(light[i]) != l {
                continue;
            }
            let (gx, gz, y) = (i % W, i / W % W, i / (W * W));
            let near = [
                (gx > 0).then(|| i - 1),
                (gx + 1 < W).then(|| i + 1),
                (gz > 0).then(|| i - W),
                (gz + 1 < W).then(|| i + W),
                (y > 0).then(|| i - W * W),
                (y + 1 < h).then(|| i + W * W),
            ];
            for n in near.into_iter().flatten() {
                let v = l.saturating_sub(usize::from(op[n]).max(1));
                if v > usize::from(light[n]) {
                    light[n] = v as u8;
                    levels[v].push(n as u32);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A one-block gap under a stone roof: the light falls one per block from the open edge.
    #[test]
    fn sky_light_spreads_under_an_overhang() {
        let h = 4;
        let mut op = vec![0u8; W * W * h];
        let mut sky = vec![15u8; W * W * h];
        // A roof at y = 3 over gx < 30; below it, no column light.
        for gz in 0..W {
            for gx in 0..30 {
                op[(3 * W + gz) * W + gx] = 15;
                for y in 0..4 {
                    sky[(y * W + gz) * W + gx] = 0;
                }
            }
        }
        spread(&mut sky, &op, h);
        let at = |gx: usize| sky[(W + 20) * W + gx];
        assert_eq!((at(30), at(29), at(25), at(16)), (15, 14, 10, 1));
        assert_eq!(sky[(3 * W + 20) * W + 29], 0, "the roof stays dark");
    }
}
