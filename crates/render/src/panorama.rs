//! `GuiMainMenu.renderSkybox` on the CPU: the panorama cube seen through a 120° lens into a
//! 256x256 view, then `rotateAndBlurSkybox` six times (the texture the final quad samples holds
//! the copy taken before the 7th pass).

use crate::assets::Image;

const SIZE: usize = 256;

type M3 = [[f32; 3]; 3];

/// `GlStateManager.rotate(deg, axis)` for a unit axis 0 = x, 1 = y, 2 = z.
fn rot(deg: f32, axis: usize) -> M3 {
    let (s, c) = deg.to_radians().sin_cos();
    match axis {
        0 => [[1.0, 0.0, 0.0], [0.0, c, -s], [0.0, s, c]],
        1 => [[c, 0.0, s], [0.0, 1.0, 0.0], [-s, 0.0, c]],
        _ => [[c, -s, 0.0], [s, c, 0.0], [0.0, 0.0, 1.0]],
    }
}

fn mul(a: M3, b: M3) -> M3 {
    std::array::from_fn(|i| std::array::from_fn(|j| (0..3).map(|k| a[i][k] * b[k][j]).sum()))
}

/// The blurred view at `timer` (`panoramaTimer + partialTicks`), rows from `v = 0` (GL bottom).
/// `faces` are `panorama_0..5.png`.
/// shortcut: one pass, not the 64 sub-pixel jittered passes of `drawPanorama`; the blur hides the difference.
pub fn render(faces: &[Image; 6], timer: f32) -> Image {
    let view = [
        rot(180.0, 0),
        rot(90.0, 2),
        rot((timer / 400.0).sin() * 25.0 + 20.0, 0),
        rot(-timer * 0.1, 1),
    ]
    .into_iter()
    .reduce(mul)
    .unwrap();
    let face_rot = [
        rot(0.0, 1),
        rot(90.0, 1),
        rot(180.0, 1),
        rot(-90.0, 1),
        rot(90.0, 0),
        rot(-90.0, 0),
    ];
    let eyes = face_rot.map(|f| mul(view, f));
    let tan = 60f32.to_radians().tan();
    let mut g = vec![[0f32; 3]; SIZE * SIZE];
    for y in 0..SIZE {
        for x in 0..SIZE {
            let ndc = |p: usize| ((p as f32 + 0.5) / (SIZE / 2) as f32 - 1.0) * tan;
            let d = [ndc(x), ndc(y), -1.0];
            for (a, img) in eyes.iter().zip(faces) {
                // Face-local direction: the transpose undoes the rotation.
                let l: [f32; 3] = std::array::from_fn(|i| (0..3).map(|k| a[k][i] * d[k]).sum());
                if l[2] <= 0.0 || l[0].abs() > l[2] || l[1].abs() > l[2] {
                    continue;
                }
                let u = (l[0] / l[2] + 1.0) / 2.0;
                let v = (l[1] / l[2] + 1.0) / 2.0;
                let px = ((u * img.width as f32) as usize).min(img.width - 1);
                let py = ((v * img.height as f32) as usize).min(img.height - 1);
                let o = (py * img.width + px) * 4;
                g[y * SIZE + x] = std::array::from_fn(|c| img.rgba[o + c] as f32);
                break;
            }
        }
    }
    for _ in 0..6 {
        g = blur_transpose(&g);
    }
    Image {
        width: SIZE,
        height: SIZE,
        rgba: g
            .iter()
            .flat_map(|p| [p[0] as u8, p[1] as u8, p[2] as u8, 255])
            .collect(),
    }
}

/// One `rotateAndBlurSkybox` pass: the quad maps texture `u` to screen rows and `v` to columns,
/// and the three draws at `u` offsets -1, 0, +1 texel (alpha 1, 1/2, 1/3) average evenly.
fn blur_transpose(g: &[[f32; 3]]) -> Vec<[f32; 3]> {
    let mut out = vec![[0f32; 3]; SIZE * SIZE];
    for y in 0..SIZE {
        for x in 0..SIZE {
            let at = |sx: usize| g[x * SIZE + sx % SIZE];
            let (a, b, c) = (at(y + SIZE - 1), at(y), at(y + 1));
            out[y * SIZE + x] = std::array::from_fn(|i| (a[i] + b[i] + c[i]) / 3.0);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blur_transposes_and_averages_with_wrap() {
        let mut g = vec![[0f32; 3]; SIZE * SIZE];
        g[5 * SIZE] = [90.0; 3]; // x = 0, y = 5
        let out = blur_transpose(&g);
        // G'(X, Y) = avg G(Y-1..=Y+1, X): the dot moves to X = 5, Y = 0 and spreads in Y with wrap.
        for y in [SIZE - 1, 0, 1] {
            assert_eq!(out[y * SIZE + 5], [30.0; 3]);
        }
        assert_eq!(out[2 * SIZE + 5], [0.0; 3]);
    }

    #[test]
    fn every_ray_hits_a_face() {
        let faces: [Image; 6] = std::array::from_fn(|i| Image {
            width: 1,
            height: 1,
            rgba: vec![(i as u8 + 1) * 40, 0, 0, 255],
        });
        let img = render(&faces, 123.0);
        assert!(img.rgba.chunks(4).all(|p| p[0] > 0));
    }
}
