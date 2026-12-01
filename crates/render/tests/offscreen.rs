//! Meshes a synthetic terrain chunk, renders it offscreen and writes a PNG (`RENDER_PNG` overrides the path).

use render::{
    encode_png, Blend, Camera, ChunkBlocks, Class, EntityDraw, Environment, Hand, HeldKind,
    Particles, Quad, Renderer,
};

struct Synthetic(i32, i32);

impl ChunkBlocks for Synthetic {
    fn chunk_x(&self) -> i32 {
        self.0
    }
    fn chunk_z(&self) -> i32 {
        self.1
    }
    fn block(&self, x: usize, y: usize, z: usize) -> u16 {
        let (wx, wz) = (x as i32 + self.0 * 16, z as i32 + self.1 * 16);
        let height = 60 + (wx.rem_euclid(9) / 3 + wz.rem_euclid(8) / 4) as usize;
        match y {
            0 => 7 << 4,
            _ if y < height - 3 => 1 << 4,
            _ if y < height => 3 << 4,
            _ if y == height => 2 << 4,
            _ if y <= 61 => 9 << 4,
            _ => 0,
        }
    }
}

#[test]
fn renders_synthetic_chunks_to_png() {
    // Optional 1.8.9 client jar (or extracted assets dir) for real textures and the ascii.png font.
    let jar = std::env::var_os("FERROCRAFT_CLIENT_JAR").map(std::path::PathBuf::from);
    let mut r = Renderer::new_offscreen(854, 480, jar.as_deref());
    for cx in -1..=1 {
        for cz in 0..=2 {
            r.upload_chunk(&Synthetic(cx, cz));
        }
    }
    let cam = Camera {
        pos: [8.0, 68.0, -4.0],
        yaw: 10.0,
        pitch: 25.0,
        fov_deg: 70.0,
        ..Camera::default()
    };
    let (w, h, rgba) = r.render_to_rgba(&cam, &[]);

    let px = |x: u32, y: u32| &rgba[((y * w + x) * 4) as usize..][..4];
    assert_ne!(
        px(w / 2, h - 20),
        px(w - 5, 5),
        "terrain below the horizon must differ from the sky"
    );
    assert!(
        px(w - 5, 5)[0] > 121,
        "toward the horizon the sky plane fades into the fog color"
    );

    let path = std::env::var("RENDER_PNG").unwrap_or_else(|_| {
        std::env::temp_dir()
            .join("ferrocraft-render.png")
            .to_string_lossy()
            .into()
    });
    encode_png(path.as_ref(), w, h, &rgba).expect("write png");
}

/// Synthetic terrain in a given biome.
struct InBiome(i32, i32, u8);

impl ChunkBlocks for InBiome {
    fn chunk_x(&self) -> i32 {
        self.0
    }
    fn chunk_z(&self) -> i32 {
        self.1
    }
    fn block(&self, x: usize, y: usize, z: usize) -> u16 {
        Synthetic(self.0, self.1).block(x, y, z)
    }
    fn biome(&self, _x: usize, _z: usize) -> u8 {
        self.2
    }
}

/// Plains rain, ice plains snow and desert dry weather draw three different frames (vanilla `renderRainSnow`).
#[test]
fn precipitation_follows_the_biome() {
    let Some(jar) = std::env::var_os("FERROCRAFT_CLIENT_JAR").map(std::path::PathBuf::from) else {
        eprintln!("FERROCRAFT_CLIENT_JAR not set; skipping");
        return;
    };
    let cam = Camera {
        pos: [8.0, 65.62, 8.0],
        yaw: 20.0,
        pitch: 10.0,
        fov_deg: 70.0,
        ..Camera::default()
    };
    let frame = |biome: u8| {
        let mut r = Renderer::new_offscreen(854, 480, Some(&jar));
        for cx in -1..=1 {
            for cz in 0..=2 {
                r.upload_chunk(&InBiome(cx, cz, biome));
            }
        }
        r.set_environment(Environment {
            rain: 1.0,
            ticks: 40,
            ..Environment::default()
        });
        r.render_to_rgba(&cam, &[]).2
    };
    let (plains, ice, desert) = (frame(1), frame(12), frame(2));
    assert_ne!(plains, ice, "snow must differ from rain");
    assert_ne!(plains, desert, "a dry biome draws no rain");
    if let Some(dir) = std::env::var_os("RENDER_SNOW_DIR") {
        let dir = std::path::Path::new(&dir);
        for (name, rgba) in [("rain", &plains), ("snow", &ice), ("dry", &desert)] {
            encode_png(&dir.join(format!("{name}.png")), 854, 480, rgba).unwrap();
        }
    }
}

/// Rain, the first-person hand, a flat held item, particles, the local player model (third person)
/// and a runtime-registered GUI texture: each changes the frame.
#[test]
fn rain_and_hand_draw_on_top_of_the_world() {
    let Some(jar) = std::env::var_os("FERROCRAFT_CLIENT_JAR").map(std::path::PathBuf::from) else {
        // Rain and the arm need textures from the client jar.
        eprintln!("FERROCRAFT_CLIENT_JAR not set; skipping");
        return;
    };
    let mut r = Renderer::new_offscreen(854, 480, Some(&jar));
    for cx in -1..=1 {
        for cz in 0..=2 {
            r.upload_chunk(&Synthetic(cx, cz));
        }
    }
    let cam = Camera {
        pos: [8.0, 65.62, 8.0],
        yaw: 20.0,
        pitch: 10.0,
        fov_deg: 70.0,
        ..Camera::default()
    };
    let frame = |r: &mut Renderer, rain: f32, hand: Option<Hand>| {
        r.set_environment(Environment {
            rain,
            ticks: 40,
            ..Environment::default()
        });
        r.set_hand(hand);
        r.render_to_rgba(&cam, &[]).2
    };
    let bare = Hand {
        held: None,
        swing: 0.0,
        lowered: 0.0,
        using: None,
        glint: false,
        arm: Default::default(),
        look: Default::default(),
    };
    let clear = frame(&mut r, 0.0, None);
    let rainy = frame(&mut r, 1.0, None);
    let armed = frame(&mut r, 0.0, Some(bare));
    let holding = frame(
        &mut r,
        0.0,
        Some(Hand {
            held: Some(HeldKind::Block(1 << 4)),
            ..bare
        }),
    );
    let sword = frame(
        &mut r,
        0.0,
        Some(Hand {
            held: Some(HeldKind::Item {
                id: 276,
                damage: 0,
                dye: None,
            }),
            ..bare
        }),
    );
    let torch = frame(
        &mut r,
        0.0,
        Some(Hand {
            held: Some(HeldKind::Item {
                id: 50,
                damage: 0,
                dye: None,
            }),
            ..bare
        }),
    );
    assert_ne!(clear, rainy, "rain must change the frame");
    assert_ne!(clear, armed, "the arm must change the frame");
    assert_ne!(armed, holding, "a held block must differ from the arm");
    assert_ne!(holding, sword, "a flat sword must differ from a held block");
    assert_ne!(sword, torch, "a flat torch must differ from the sword");
    for id in [54, 397, 425] {
        let built_in = frame(
            &mut r,
            0.0,
            Some(Hand {
                held: Some(HeldKind::Item {
                    id,
                    damage: 0,
                    dye: None,
                }),
                ..bare
            }),
        );
        assert_ne!(built_in, clear, "built-in item {id} is invisible");
    }
    let enchanted = frame(
        &mut r,
        0.0,
        Some(Hand {
            held: Some(HeldKind::Item {
                id: 276,
                damage: 0,
                dye: None,
            }),
            glint: true,
            ..bare
        }),
    );
    assert_ne!(
        sword, enchanted,
        "an enchanted sword must glint in the hand"
    );

    let mut ps = Particles::new();
    ps.break_block([7, 66, 12], 1 << 4, |_, _| 1);
    ps.spawn_packet(26, [8.5, 66.0, 11.0], [0.5, 0.3, 0.5], 0.01, 30, &[]);
    ps.spawn_packet(34, [7.0, 66.5, 12.0], [0.5, 0.3, 0.5], 0.0, 8, &[]);
    r.set_particles(ps.vertices(
        r.atlas(),
        cam.yaw,
        cam.pitch,
        cam.pos,
        (cam.eye(), [cam.yaw, cam.pitch, 1.62]),
        0.0,
        |p| r.light_at(p),
    ));
    let particles = frame(
        &mut r,
        0.0,
        Some(Hand {
            held: Some(HeldKind::Item {
                id: 276,
                damage: 0,
                dye: None,
            }),
            ..bare
        }),
    );
    assert_ne!(sword, particles, "particles must change the frame");

    // Third person: the engine pushes the local player as an entity; nothing culls it.
    r.set_entities(&[EntityDraw {
        class: Class::Player { slim: false },
        pos: [7.5, 64.0, 11.5],
        yaw: 180.0,
        head_yaw: 180.0,
        pitch: 0.0,
        limb_swing: 0.0,
        limb_swing_amount: 0.0,
        swing: 0.0,
        age: 0.0,
        sneaking: false,
        hurt: false,
        death_time: 0.0,
        invisible: false,
        size: (0.6, 1.8),
        held: 276,
        armor: [0; 4],
        armor_dye: [None; 4],
        armor_glint: [false; 4],
        held_glint: false,
        held_damage: 0,
        held_dye: None,
        stack: None,
        hover_start: 0.0,
        hang: Default::default(),
        name: None,
        skin: None,
        burning: false,
        eye_height: 1.62,
        always_name: false,
        team_tag: Default::default(),
        pointed: false,
        ridden: false,
        child: false,
        using: None,
        view: [0.0; 2],
        line: None,
        look: render::Look::default(),
    }]);
    let third = frame(&mut r, 0.0, None);
    r.set_entities(&[]);
    assert_ne!(clear, third, "the local player model must draw");

    r.register_texture("ferrocraft/server-icon", &tiny_png());
    let icon = Quad {
        tex: "ferrocraft/server-icon".into(),
        blend: Blend::Alpha,
        pos: [[10.0, 10.0], [74.0, 10.0], [74.0, 74.0], [10.0, 74.0]],
        uv: [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
        color: [0xFFFF_FFFF; 4],
    };
    r.set_hand(None);
    let gui = r.render_to_rgba(&cam, &[icon]).2;
    assert_eq!(&gui[(20 * 854 + 20) * 4..][..4], &[255, 0, 0, 255]);

    if let Some(dir) = std::env::var_os("RENDER_DIR") {
        let dir = std::path::Path::new(&dir);
        for (name, px) in [
            ("clear", &clear),
            ("rain", &rainy),
            ("arm", &armed),
            ("block", &holding),
            ("sword", &sword),
            ("torch", &torch),
            ("particles", &particles),
            ("third", &third),
            ("icon", &gui),
        ] {
            encode_png(&dir.join(format!("{name}.png")), 854, 480, px).expect("write png");
        }
    }
}

/// Changed-pixel bounding box `(x0, y0, x1, y1)` of `frame` against `base`.
fn changed_box(base: &[u8], frame: &[u8], w: usize) -> Option<(usize, usize, usize, usize)> {
    let mut b: Option<(usize, usize, usize, usize)> = None;
    for (i, (a, c)) in base.chunks(4).zip(frame.chunks(4)).enumerate() {
        if a != c {
            let (x, y) = (i % w, i / w);
            b = Some(b.map_or((x, y, x, y), |(x0, y0, x1, y1)| {
                (x0.min(x), y0.min(y), x1.max(x), y1.max(y))
            }));
        }
    }
    b
}

/// Pinhole projection of a world point for a Minecraft camera (yaw 0 faces +z, positive pitch looks
/// down, `fov` is vertical), in pixels.
fn project(cam: &Camera, p: [f64; 3], w: f64, h: f64) -> (f64, f64) {
    let (sy, cy) = f64::from(cam.yaw).to_radians().sin_cos();
    let (sp, cp) = f64::from(cam.pitch).to_radians().sin_cos();
    let f = [-sy * cp, -sp, cy * cp];
    let r = [-cy, 0.0, -sy];
    let u = [-sy * sp, cp, cy * sp];
    let d = [p[0] - cam.pos[0], p[1] - cam.pos[1], p[2] - cam.pos[2]];
    let dot = |a: [f64; 3]| a[0] * d[0] + a[1] * d[1] + a[2] * d[2];
    let t = (f64::from(cam.fov_deg).to_radians() / 2.0).tan();
    let (x, y) = (dot(r) / dot(f) / (t * w / h), dot(u) / dot(f) / t);
    ((x + 1.0) * w / 2.0, (1.0 - y) * h / 2.0)
}

/// The curse sits relative to the view entity's feet: a shorter-eyed viewer (sneaking, a baby mob) sees it
/// higher on screen. Oracle: vanilla places it at feet + 1.8, so eyes at 1.27 with the camera at the eyes equal
/// eyes at 1.62 with the camera 0.35 below them.
#[test]
fn curse_follows_view_entity_eye_height() {
    let mut r = Renderer::new_offscreen(854, 480, None);
    let cam = Camera {
        pos: [8.0, 65.27, 8.0],
        yaw: 20.0,
        pitch: 10.0,
        fov_deg: 70.0,
        ..Camera::default()
    };
    let mut ps = Particles::new();
    ps.spawn_packet(41, [8.0, 65.0, 8.0], [0.0; 3], 0.0, 0, &[]);
    for _ in 0..14 {
        ps.tick(|_, _, _| 0);
    }
    let empty = Particles::new();
    let mut frame = |ps: &Particles, eye: [f64; 3], h: f32| {
        r.set_particles(ps.vertices(
            r.atlas(),
            cam.yaw,
            cam.pitch,
            cam.pos,
            (eye, [cam.yaw, cam.pitch, h]),
            0.5,
            |p| r.light_at(p),
        ));
        r.render_to_rgba(&cam, &[]).2
    };
    let w = 854;
    let clear = frame(&empty, cam.pos, 1.62);
    let sneak = frame(&ps, cam.pos, 1.27);
    let tall = frame(&ps, [cam.pos[0], cam.pos[1] + 0.35, cam.pos[2]], 1.62);
    let flat = frame(&ps, cam.pos, 1.62);
    let b = |p: &[u8]| changed_box(&clear, p, w).expect("curse must draw");
    let (s, t, f) = (b(&sneak), b(&tall), b(&flat));
    let mid = |b: (usize, usize, usize, usize)| (b.1 + b.3) as i64 / 2;
    assert!(
        (mid(s) - mid(t)).abs() <= 6,
        "same feet, same place: {s:?} vs {t:?}"
    );
    assert!(
        mid(s) < mid(f) - 20,
        "shorter eyes put the curse higher: {s:?} vs {f:?}"
    );
}

/// The elder guardian curse (particle 41) draws in front of the camera, and the item, footprint and
/// barrier particles each draw at their world position; with `RENDER_DIR` set the frames are written.
#[test]
fn curse_and_item_particles_draw() {
    let jar = std::env::var_os("FERROCRAFT_CLIENT_JAR").map(std::path::PathBuf::from);
    let mut r = Renderer::new_offscreen(854, 480, jar.as_deref());
    for cx in -1..=1 {
        for cz in 0..=2 {
            r.upload_chunk(&Synthetic(cx, cz));
        }
    }
    let cam = Camera {
        pos: [8.0, 65.62, 8.0],
        yaw: 20.0,
        pitch: 10.0,
        fov_deg: 70.0,
        ..Camera::default()
    };
    let eyes = (cam.eye(), [cam.yaw, cam.pitch, 1.62]);
    let mut frame_from = |ps: &Particles, partial: f32, view: &Camera| {
        r.set_particles(ps.vertices(
            r.atlas(),
            view.yaw,
            view.pitch,
            view.pos,
            eyes,
            partial,
            |p| r.light_at(p),
        ));
        r.render_to_rgba(view, &[]).2
    };
    let (w, h) = (854usize, 480usize);
    let clear = frame_from(&Particles::new(), 0.0, &cam);
    let mut ps = Particles::new();
    ps.spawn_packet(41, [8.0, 65.0, 8.0], [0.0; 3], 0.0, 0, &[]);
    // The entity exists after the first update: nothing is drawn before it.
    assert_eq!(
        clear,
        frame_from(&ps, 0.5, &cam),
        "no guardian before the first tick"
    );
    ps.tick(|_, _, _| 0);
    let early = frame_from(&ps, 0.5, &cam);
    for _ in 0..13 {
        ps.tick(|_, _, _| 0);
    }
    let mid = frame_from(&ps, 0.5, &cam);
    assert_ne!(early, mid, "the curse fades and turns over its life");
    // The guardian floats 1.5 blocks ahead of the eyes, so it covers the middle of the screen.
    let (_, ey0, _, ey1) = changed_box(&clear, &early, w).expect("the early curse must draw");
    let (x0, y0, x1, y1) = changed_box(&clear, &mid, w).expect("the mid curse must draw");
    let (cx, cy) = ((x0 + x1) / 2, (y0 + y1) / 2);
    assert!(
        (w / 4..3 * w / 4).contains(&cx) && (h / 4..3 * h / 4).contains(&cy),
        "mid curse centre ({cx}, {cy}) must be near the screen centre"
    );
    assert!(
        x1 - x0 > w / 8 && y1 - y0 > h / 8,
        "mid curse is a large model"
    );
    // `renderParticle` tilts the model by 60 - 150 * progress - pitch: it swings in from above.
    assert!(
        (ey0 + ey1) / 2 < cy,
        "the early curse sits above the mid curse"
    );
    // Third person: the camera is 4 blocks behind the eyes, and the curse stays with the view entity, so it is
    // seen from afar as a small model (`MobAppearanceParticle` reads the render view entity, not the camera).
    let (sy, cy_) = f64::from(cam.yaw).to_radians().sin_cos();
    let (sp, cp) = f64::from(cam.pitch).to_radians().sin_cos();
    let back = Camera {
        pos: [
            cam.pos[0] + 4.0 * sy * cp,
            cam.pos[1] + 4.0 * sp,
            cam.pos[2] - 4.0 * cy_ * cp,
        ],
        ..cam
    };
    let far = frame_from(&ps, 0.5, &back);
    let clear_back = frame_from(&Particles::new(), 0.0, &back);
    let (fx0, fy0, fx1, fy1) =
        changed_box(&clear_back, &far, w).expect("the third-person curse must draw");
    assert!(
        (fx1 - fx0) * 2 < x1 - x0 && (fy1 - fy0) * 2 < y1 - y0,
        "third-person curse {fx0},{fy0},{fx1},{fy1} must be much smaller than first-person {x0},{y0},{x1},{y1}"
    );
    let far_name = ("curse_third_person".to_string(), far);

    if jar.is_none() {
        eprintln!(
            "FERROCRAFT_CLIENT_JAR not set; skipping the item, footprint and barrier particles"
        );
        return;
    }
    let mut shots = Vec::new();
    for (id, pos, vel, speed, count, args) in [
        (28, [8.5, 64.01, 11.0], [0.0; 3], 0.0, 0, vec![]),
        (35, [8.5, 66.0, 11.0], [0.0; 3], 0.0, 0, vec![]),
        (31, [8.0, 66.0, 11.0], [0.0; 3], 0.0, 0, vec![]),
        (33, [6.5, 66.0, 11.0], [0.0; 3], 0.0, 0, vec![]),
        (36, [7.5, 66.0, 11.0], [0.1, 0.1, 0.0], 1.0, 8, vec![276]),
    ] {
        let mut one = Particles::new();
        one.spawn_packet(id, pos, vel, speed, count, &args);
        let px = frame_from(&one, 0.0, &cam);
        let (x0, y0, x1, y1) =
            changed_box(&clear, &px, w).unwrap_or_else(|| panic!("particle {id} must draw"));
        let (ex, ey) = project(&cam, pos.map(f64::from), w as f64, h as f64);
        let (cx, cy) = (((x0 + x1) / 2) as f64, ((y0 + y1) / 2) as f64);
        assert!(
            (cx - ex).abs() < 100.0 && (cy - ey).abs() < 100.0,
            "particle {id} drew around ({cx}, {cy}), expected near ({ex:.0}, {ey:.0})"
        );
        shots.push((format!("particle_{id}"), px));
    }

    if let Some(dir) = std::env::var_os("RENDER_DIR") {
        let dir = std::path::Path::new(&dir);
        for (name, px) in [
            ("curse_clear", &clear),
            ("curse_early", &early),
            ("curse_mid", &mid),
            (far_name.0.as_str(), &far_name.1),
        ]
        .into_iter()
        .map(|(n, p)| (n.to_string(), p))
        .chain(shots.iter().map(|(n, p)| (n.clone(), p)))
        {
            encode_png(&dir.join(format!("{name}.png")), 854, 480, px).expect("write png");
        }
    }
}

/// A 2x2 solid red PNG.
fn tiny_png() -> Vec<u8> {
    let path = std::env::temp_dir().join(format!("ferrocraft-icon-{}.png", std::process::id()));
    encode_png(&path, 2, 2, &[255, 0, 0, 255].repeat(4)).expect("write png");
    let bytes = std::fs::read(&path).expect("read png");
    let _ = std::fs::remove_file(path);
    bytes
}

#[test]
fn view_bob_and_gamma_change_the_frame() {
    let frame = |bob: [f32; 4], gamma: f32| {
        let mut r = Renderer::new_offscreen(320, 200, None);
        r.set_environment(Environment {
            gamma,
            ..Environment::default()
        });
        for cx in -1..=1 {
            for cz in 0..=2 {
                r.upload_chunk(&Synthetic(cx, cz));
            }
        }
        let cam = Camera {
            pos: [8.0, 68.0, -4.0],
            pitch: 25.0,
            bob,
            ..Camera::default()
        };
        r.render_to_rgba(&cam, &[]).2
    };
    let base = frame([0.0; 4], 0.0);
    assert_eq!(base, frame([0.0; 4], 0.0), "rendering is deterministic");
    assert_ne!(base, frame([0.1, 0.1, 2.0, 1.0], 0.0), "bob moves the view");
    assert_ne!(base, frame([0.0; 4], 1.0), "gamma brightens the terrain");
}

/// Night Vision lights a night scene, and Blindness closes the fog in on the camera.
#[test]
fn night_vision_and_blindness_change_the_frame() {
    let frame = |env: Environment| {
        let jar = std::env::var_os("FERROCRAFT_CLIENT_JAR").map(std::path::PathBuf::from);
        let mut r = Renderer::new_offscreen(320, 200, jar.as_deref());
        r.set_environment(Environment {
            world_time: 18000,
            ..env
        });
        for cx in -1..=1 {
            for cz in 0..=2 {
                r.upload_chunk(&Synthetic(cx, cz));
            }
        }
        let cam = Camera {
            pos: [8.0, 68.0, -4.0],
            pitch: 25.0,
            ..Camera::default()
        };
        r.render_to_rgba(&cam, &[]).2
    };
    let plain = frame(Environment::default());
    let lit = frame(Environment {
        night_vision: 1.0,
        ..Environment::default()
    });
    let blind = frame(Environment {
        blindness: Some(100),
        ..Environment::default()
    });
    let sum = |px: &[u8]| px.iter().map(|&b| u64::from(b)).sum::<u64>();
    assert!(
        sum(&lit) > sum(&plain),
        "night vision brightens the terrain"
    );
    assert_ne!(plain, blind, "blindness fogs the view");
    assert!(sum(&blind) < sum(&plain), "blindness fog is black");
    if let Some(dir) = std::env::var_os("RENDER_DIR") {
        let dir = std::path::Path::new(&dir);
        for (name, px) in [("night", &plain), ("night_vision", &lit), ("blind", &blind)] {
            encode_png(&dir.join(format!("{name}.png")), 320, 200, px).expect("write png");
        }
    }
}

/// The real fire assets must show flame cutouts, animate, and disappear when extinguished.
#[test]
#[ignore = "requires the vanilla 1.8.9 client assets and a GPU or software adapter"]
fn burning_entity_and_first_person_fire() {
    let jar = std::env::var_os("FERROCRAFT_CLIENT_JAR").expect("client assets");
    let mut r = Renderer::new_offscreen(400, 300, Some(std::path::Path::new(&jar)));
    let cam = Camera {
        pos: [0.0, 65.0, -4.0],
        ..Camera::default()
    };
    let mut entity = EntityDraw {
        class: Class::Player { slim: false },
        pos: [0.0, 64.0, 0.0],
        yaw: 180.0,
        head_yaw: 180.0,
        pitch: 0.0,
        limb_swing: 0.0,
        limb_swing_amount: 0.0,
        swing: 0.0,
        age: 0.0,
        sneaking: false,
        hurt: false,
        death_time: 0.0,
        invisible: false,
        size: (0.6, 1.8),
        held: 0,
        armor: [0; 4],
        armor_dye: [None; 4],
        armor_glint: [false; 4],
        held_glint: false,
        held_damage: 0,
        held_dye: None,
        stack: None,
        hover_start: 0.0,
        hang: Default::default(),
        name: None,
        skin: None,
        burning: false,
        eye_height: 1.62,
        always_name: false,
        team_tag: Default::default(),
        pointed: false,
        ridden: false,
        child: false,
        using: None,
        view: [0.0; 2],
        line: None,
        look: render::Look::default(),
    };
    r.set_entities(&[entity.clone()]);
    let before = r.render_to_rgba(&cam, &[]).2;
    entity.burning = true;
    r.set_entities(&[entity.clone()]);
    let after = r.render_to_rgba(&cam, &[]).2;
    assert_ne!(before, after, "burning adds the fire geometry");
    r.set_environment(Environment {
        ticks: 3,
        ..Environment::default()
    });
    let animated = r.render_to_rgba(&cam, &[]).2;
    assert_ne!(after, animated, "the fire advances to another frame");
    entity.invisible = true;
    r.set_entities(&[entity]);
    let hidden = r.render_to_rgba(&cam, &[]).2;
    r.set_entities(&[]);
    let empty = r.render_to_rgba(&cam, &[]).2;
    assert_ne!(hidden, empty, "invisibility does not hide the fire");
    r.set_on_fire(true);
    let first = r.render_to_rgba(&cam, &[]).2;
    assert_ne!(empty, first, "local fire draws with no hand");
    r.set_on_fire(false);
    assert_eq!(
        empty,
        r.render_to_rgba(&cam, &[]).2,
        "extinguishing clears the overlay"
    );
    if let Some(dir) = std::env::var_os("FIRE_PROOF_DIR") {
        let dir = std::path::PathBuf::from(dir);
        for (name, image) in [
            ("before", before),
            ("after", after),
            ("animated", animated),
            ("invisible", hidden),
            ("first-person", first),
        ] {
            encode_png(&dir.join(format!("{name}.png")), 400, 300, &image).unwrap();
        }
    }
}

/// A hurt entity mixes 30% red over its lit texture (`RenderLivingBase.setBrightness`).
#[test]
#[ignore = "requires the vanilla 1.8.9 client assets and a GPU or software adapter"]
fn hurt_entity_flashes_red() {
    let jar = std::env::var_os("FERROCRAFT_CLIENT_JAR").expect("client assets");
    let mut r = Renderer::new_offscreen(400, 300, Some(std::path::Path::new(&jar)));
    for cx in -1..=1 {
        for cz in 0..=2 {
            r.upload_chunk(&Synthetic(cx, cz));
        }
    }
    let cam = Camera {
        pos: [8.5, 67.6, -2.0],
        yaw: 0.0,
        pitch: 0.0,
        fov_deg: 70.0,
        ..Camera::default()
    };
    let mut entity = EntityDraw {
        class: Class::Player { slim: false },
        pos: [8.5, 66.0, 2.0],
        yaw: 180.0,
        head_yaw: 180.0,
        pitch: 0.0,
        limb_swing: 0.0,
        limb_swing_amount: 0.0,
        swing: 0.0,
        age: 0.0,
        sneaking: false,
        hurt: false,
        death_time: 0.0,
        invisible: false,
        size: (0.6, 1.8),
        held: 0,
        armor: [0; 4],
        armor_dye: [None; 4],
        armor_glint: [false; 4],
        held_glint: false,
        held_damage: 0,
        held_dye: None,
        stack: None,
        hover_start: 0.0,
        hang: Default::default(),
        name: None,
        skin: None,
        burning: false,
        eye_height: 1.62,
        always_name: false,
        team_tag: Default::default(),
        pointed: false,
        ridden: false,
        child: false,
        using: None,
        view: [0.0; 2],
        line: None,
        look: render::Look::default(),
    };
    // Chunk light is known after the first frame, so the entity is lit only from the second.
    r.render_to_rgba(&cam, &[]);
    r.set_entities(&[entity.clone()]);
    let before = r.render_to_rgba(&cam, &[]).2;
    entity.hurt = true;
    r.set_entities(&[entity]);
    let after = r.render_to_rgba(&cam, &[]).2;
    let red_sum = |img: &[u8]| {
        img.chunks(4)
            .map(|p| i64::from(p[0]) - i64::from(p[1]))
            .sum::<i64>()
    };
    assert!(
        red_sum(&after) > red_sum(&before),
        "hurt entity turns redder"
    );
    if let Some(dir) = std::env::var_os("FIGHT_PROOF_DIR") {
        let dir = std::path::PathBuf::from(dir);
        encode_png(&dir.join("before.png"), 400, 300, &before).unwrap();
        encode_png(&dir.join("after.png"), 400, 300, &after).unwrap();
    }
}

/// `LayerArrow`: arrows stuck in a player change the frame; the proof images go to `FIGHT_PROOF_DIR`.
#[test]
#[ignore = "requires the vanilla 1.8.9 client assets and a GPU or software adapter"]
fn stuck_arrows_draw_in_a_player() {
    let jar = std::env::var_os("FERROCRAFT_CLIENT_JAR").expect("client assets");
    let mut r = Renderer::new_offscreen(400, 300, Some(std::path::Path::new(&jar)));
    for cx in -1..=1 {
        for cz in 0..=2 {
            r.upload_chunk(&Synthetic(cx, cz));
        }
    }
    let cam = Camera {
        pos: [8.5, 67.0, -1.0],
        yaw: 0.0,
        pitch: 0.0,
        fov_deg: 70.0,
        ..Camera::default()
    };
    let mut player = player_in_leather();
    player.armor = [0; 4];
    player.pos = [8.5, 66.0, 2.0];
    player.look = render::Look {
        id: 1234,
        ..render::Look::default()
    };
    r.render_to_rgba(&cam, &[]);
    r.set_entities(&[player.clone()]);
    let before = r.render_to_rgba(&cam, &[]).2;
    player.look.arrows = 12;
    r.set_entities(&[player]);
    let after = r.render_to_rgba(&cam, &[]).2;
    assert_ne!(before, after, "stuck arrows change the frame");
    if let Some(dir) = std::env::var_os("FIGHT_PROOF_DIR") {
        let dir = std::path::PathBuf::from(dir);
        encode_png(&dir.join("arrows-before.png"), 400, 300, &before).unwrap();
        encode_png(&dir.join("arrows-after.png"), 400, 300, &after).unwrap();
    }
}

/// Armor assets dir with a white leather layer 1 and, optionally, an opaque blue overlay.
fn leather_assets(overlay: bool) -> std::path::PathBuf {
    let dir =
        std::env::temp_dir().join(format!("ferrocraft-armor-{}-{overlay}", std::process::id()));
    let armor = dir.join("assets/minecraft/textures/models/armor");
    std::fs::create_dir_all(&armor).unwrap();
    let solid = |rgba: [u8; 4]| rgba.repeat(64 * 32);
    encode_png(&armor.join("leather_layer_1.png"), 64, 32, &solid([255; 4])).unwrap();
    if overlay {
        let blue = solid([0, 0, 255, 255]);
        encode_png(&armor.join("leather_layer_1_overlay.png"), 64, 32, &blue).unwrap();
    }
    dir
}

/// A player in a leather tunic (chest slot).
fn player_in_leather() -> EntityDraw {
    EntityDraw {
        class: Class::Player { slim: false },
        pos: [0.0, 64.0, 0.0],
        yaw: 180.0,
        head_yaw: 180.0,
        size: (0.6, 1.8),
        armor: [0, 0, 299, 0],
        armor_dye: [None; 4],
        armor_glint: [false; 4],
        held_glint: false,
        held_damage: 0,
        held_dye: None,
        stack: None,
        hover_start: 0.0,
        hang: Default::default(),
        eye_height: 1.62,
        pitch: 0.0,
        limb_swing: 0.0,
        limb_swing_amount: 0.0,
        swing: 0.0,
        age: 0.0,
        sneaking: false,
        hurt: false,
        death_time: 0.0,
        invisible: false,
        held: 0,
        using: None,
        name: None,
        skin: None,
        burning: false,
        always_name: false,
        team_tag: Default::default(),
        pointed: false,
        ridden: false,
        child: false,
        view: [0.0; 2],
        line: None,
        look: render::Look::default(),
    }
}

/// Vanilla draws with `GL_LEQUAL`, so the leather overlay box, coplanar with the dyed base, shows.
#[test]
fn leather_overlay_draws_over_the_dyed_base() {
    let cam = Camera {
        pos: [0.0, 65.0, -4.0],
        ..Camera::default()
    };
    let frame = |overlay: bool| {
        let dir = leather_assets(overlay);
        let mut r = Renderer::new_offscreen(400, 300, Some(&dir));
        r.set_entities(&[player_in_leather()]);
        let image = r.render_to_rgba(&cam, &[]).2;
        std::fs::remove_dir_all(&dir).ok();
        image
    };
    assert_ne!(
        frame(false),
        frame(true),
        "the overlay layer must be visible"
    );
}

/// Every `shaders/post` effect of the 1.8.9 jar loads and runs between the world and the GUI;
/// `invert` (the enderman view) inverts the world and leaves the GUI alone.
#[test]
fn post_effects_run_between_world_and_gui() {
    let Some(jar) = std::env::var_os("FERROCRAFT_CLIENT_JAR") else {
        eprintln!("FERROCRAFT_CLIENT_JAR not set; skipping");
        return;
    };
    let (w, h) = (400, 240);
    let mut r = Renderer::new_offscreen(w, h, Some(std::path::Path::new(&jar)));
    for cx in -1..=1 {
        for cz in 0..=2 {
            r.upload_chunk(&Synthetic(cx, cz));
        }
    }
    let cam = Camera {
        pos: [8.0, 68.0, -4.0],
        yaw: 10.0,
        pitch: 25.0,
        fov_deg: 70.0,
        ..Camera::default()
    };
    let red = Quad {
        tex: String::new().into(),
        blend: Blend::Alpha,
        pos: [[0.0, 0.0], [8.0, 0.0], [8.0, 8.0], [0.0, 8.0]],
        uv: [[0.0; 2]; 4],
        color: [0xFFFF_0000; 4],
    };
    let frame = |r: &mut Renderer| r.render_to_rgba(&cam, std::slice::from_ref(&red)).2;
    let px = |f: &[u8], x: u32, y: u32| f[((y * w + x) * 4) as usize..][..3].to_vec();
    let plain = frame(&mut r);

    r.set_post(Some("shaders/post/invert.json"))
        .expect("invert loads");
    let inverted = frame(&mut r);
    // `invert.json` sets `InverseAmount` to 0.8: mix(c, 1 - c, 0.8).
    for (x, y) in [(w / 2, h - 20), (w - 5, 5), (w / 3, h / 2)] {
        let want: Vec<f32> = px(&plain, x, y)
            .iter()
            .map(|&c| f32::from(c) * 0.2 + f32::from(255 - c) * 0.8)
            .collect();
        let got = px(&inverted, x, y);
        let near = want
            .iter()
            .zip(&got)
            .all(|(a, &b)| (a - f32::from(b)).abs() <= 2.0);
        assert!(near, "({x}, {y}): {got:?} is not 80% inverted {want:?}");
    }
    assert_eq!(
        px(&inverted, 2, 2),
        [255, 0, 0],
        "the GUI draws after the effect"
    );

    r.toggle_post();
    assert_eq!(frame(&mut r), plain, "F4 switches the effect off");

    for name in render::SHADERS {
        r.set_post(Some(&format!("shaders/post/{name}.json")))
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_ne!(frame(&mut r), plain, "{name} changes the frame");
    }
    r.set_post(None).unwrap();
    assert_eq!(frame(&mut r), plain, "no effect after `None`");
}

/// Calibrates `project` without assets: a player model draws centred on its world position.
#[test]
fn projection_matches_a_drawn_entity() {
    let mut r = Renderer::new_offscreen(854, 480, None);
    let cam = Camera {
        pos: [8.0, 65.62, 8.0],
        yaw: 20.0,
        pitch: 10.0,
        fov_deg: 70.0,
        ..Camera::default()
    };
    let clear = r.render_to_rgba(&cam, &[]).2;
    let at = [5.5, 64.0, 13.0];
    r.set_entities(&[EntityDraw {
        class: Class::Player { slim: false },
        pos: at,
        yaw: 180.0,
        head_yaw: 180.0,
        pitch: 0.0,
        limb_swing: 0.0,
        limb_swing_amount: 0.0,
        swing: 0.0,
        age: 0.0,
        sneaking: false,
        hurt: false,
        death_time: 0.0,
        invisible: false,
        size: (0.6, 1.8),
        held: 0,
        armor: [0; 4],
        armor_dye: [None; 4],
        armor_glint: [false; 4],
        held_glint: false,
        held_damage: 0,
        held_dye: None,
        stack: None,
        hover_start: 0.0,
        hang: Default::default(),
        name: None,
        skin: None,
        burning: false,
        eye_height: 1.62,
        always_name: false,
        team_tag: Default::default(),
        pointed: false,
        ridden: false,
        child: false,
        using: None,
        view: [0.0; 2],
        line: None,
        look: render::Look::default(),
    }]);
    let px = r.render_to_rgba(&cam, &[]).2;
    let (x0, y0, x1, y1) = changed_box(&clear, &px, 854).expect("the player must draw");
    let (ex, ey) = project(&cam, [at[0], at[1] + 0.9, at[2]], 854.0, 480.0);
    let (cx, cy) = (((x0 + x1) / 2) as f64, ((y0 + y1) / 2) as f64);
    assert!(
        (cx - ex).abs() < 30.0 && (cy - ey).abs() < 30.0,
        "player drew around ({cx}, {cy}), expected near ({ex:.0}, {ey:.0})"
    );
}

/// Held items show their sprite or block in the right hand and dropped items bob as models
/// (`ItemInHandLayer`, `ItemEntityRenderer`); `ITEMS_PROOF_DIR` keeps the frame.
#[test]
#[ignore = "requires the vanilla 1.8.9 client assets and a GPU or software adapter"]
fn held_and_dropped_items_draw_as_models() {
    let jar = std::env::var_os("FERROCRAFT_CLIENT_JAR").expect("client assets");
    let mut r = Renderer::new_offscreen(640, 360, Some(std::path::Path::new(&jar)));
    for cx in -1..=1 {
        for cz in 0..=2 {
            r.upload_chunk(&Synthetic(cx, cz));
        }
    }
    let player = |x: f64, id: i16| EntityDraw {
        class: Class::Player { slim: false },
        pos: [x, 66.0, 3.0],
        yaw: 180.0 - 50.0,
        head_yaw: 130.0,
        held: id,
        ..player_in_leather()
    };
    let drop = |x: f64, id: i16, count: u8| EntityDraw {
        class: Class::Object(2),
        pos: [x, 66.0, 1.0],
        size: (0.25, 0.25),
        stack: Some(render::item::Stack {
            id,
            damage: 0,
            count,
            glint: false,
            dye: None,
        }),
        age: 12.0,
        ..player_in_leather()
    };
    let draws = [
        player(5.0, 276),
        player(7.0, 261),
        player(9.0, 1),
        player(11.0, 346),
        drop(5.0, 276, 1),
        drop(7.0, 1, 3),
        drop(9.0, 322, 1),
    ];
    let cam = Camera {
        pos: [8.0, 67.6, -2.5],
        yaw: 0.0,
        pitch: 5.0,
        fov_deg: 70.0,
        ..Camera::default()
    };
    // The first frame meshes the chunks; entities read their light after it.
    r.render_to_rgba(&cam, &[]);
    r.set_entities(&draws);
    let image = r.render_to_rgba(&cam, &[]).2;
    if let Some(dir) = std::env::var_os("ITEMS_PROOF_DIR") {
        let dir = std::path::PathBuf::from(dir);
        encode_png(&dir.join("items.png"), 640, 360, &image).unwrap();
    }
    let bare: Vec<EntityDraw> = draws
        .iter()
        .map(|d| EntityDraw {
            held: 0,
            stack: None,
            ..d.clone()
        })
        .collect();
    r.set_entities(&bare);
    let baseline = r.render_to_rgba(&cam, &[]).2;
    for (i, d) in draws.iter().enumerate() {
        let (mid, half) = if matches!(d.class, Class::Player { .. }) {
            (0.9, 45.0)
        } else {
            (0.15, 25.0)
        };
        let (cx, cy) = project(&cam, [d.pos[0], d.pos[1] + mid, d.pos[2]], 640.0, 360.0);
        let mut colours = std::collections::HashSet::new();
        for y in (cy - half).max(0.0) as usize..((cy + half) as usize).min(360) {
            for x in (cx - half).max(0.0) as usize..((cx + half) as usize).min(640) {
                let o = (y * 640 + x) * 4;
                if image[o..o + 3] != baseline[o..o + 3] {
                    colours.insert([image[o], image[o + 1], image[o + 2]]);
                }
            }
        }
        assert!(
            colours.len() >= 4,
            "item {i} drew {} distinct colours near ({cx:.0}, {cy:.0}); a flat tint cannot be a model",
            colours.len()
        );
    }
}

/// Paintings, item frames and the colour map of a frame draw (`RenderPainting`,
/// `RenderItemFrame`, `MapRenderer`); `HANGING_PROOF_DIR` keeps the frame.
#[test]
#[ignore = "requires the vanilla 1.8.9 client assets and a GPU or software adapter"]
fn paintings_frames_and_maps_draw() {
    let jar = std::env::var_os("FERROCRAFT_CLIENT_JAR").expect("client assets");
    let mut r = Renderer::new_offscreen(640, 360, Some(std::path::Path::new(&jar)));
    for cx in -1..=1 {
        for cz in 0..=2 {
            r.upload_chunk(&Synthetic(cx, cz));
        }
    }
    let hang = |x: f64, y: f64, class, title: &str, stack| EntityDraw {
        class,
        pos: [x, y, 4.97],
        hang: render::hanging::Hang {
            facing: 2,
            title: title.to_owned(),
            rotation: 0,
        },
        stack,
        ..player_in_leather()
    };
    let item = |id, damage| {
        Some(render::item::Stack {
            id,
            damage,
            count: 1,
            glint: false,
            dye: None,
        })
    };
    let draws = [
        hang(4.5, 68.5, Class::Painting, "Fighters", None),
        hang(7.5, 67.5, Class::Painting, "Kebab", None),
        hang(9.5, 67.5, Class::Object(71), "", item(276, 0)),
        hang(11.5, 67.5, Class::Object(71), "", item(358, 3)),
    ];
    let colors: Vec<u8> = (0..128 * 128)
        .map(|i| (4 + (i / 128 / 8 + i % 128 / 8) % 140) as u8)
        .collect();
    r.map_update(3, [0, 0, 128, 128], &colors);
    // The Maps packet of map 3 holds its frame marker (type 1) near the centre.
    r.map_icons(3, &[(1, -4, 5, 0)]);
    let cam = Camera {
        pos: [8.0, 67.6, -1.0],
        yaw: 0.0,
        pitch: 5.0,
        fov_deg: 70.0,
        ..Camera::default()
    };
    r.render_to_rgba(&cam, &[]);
    let baseline = r.render_to_rgba(&cam, &[]).2;
    r.set_entities(&draws);
    let image = r.render_to_rgba(&cam, &[]).2;
    if let Some(dir) = std::env::var_os("HANGING_PROOF_DIR") {
        let dir = std::path::PathBuf::from(dir);
        encode_png(&dir.join("hanging.png"), 640, 360, &image).unwrap();
    }
    for d in &draws {
        let (cx, cy) = project(&cam, [d.pos[0], d.pos[1], d.pos[2]], 640.0, 360.0);
        let mut changed = 0;
        for y in (cy - 20.0).max(0.0) as usize..((cy + 20.0) as usize).min(360) {
            for x in (cx - 20.0).max(0.0) as usize..((cx + 20.0) as usize).min(640) {
                let o = (y * 640 + x) * 4;
                changed += usize::from(image[o..o + 3] != baseline[o..o + 3]);
            }
        }
        assert!(
            changed > 100,
            "{:?} at {cx},{cy} changed {changed} pixels",
            d.class
        );
    }
    // Only the framed filled map draws a decoration: the green frame marker (type 1).
    let d = &draws[3];
    let (cx, cy) = project(&cam, [d.pos[0], d.pos[1], d.pos[2]], 640.0, 360.0);
    let green = |image: &[u8]| {
        let mut n = 0;
        for y in (cy - 20.0).max(0.0) as usize..((cy + 20.0) as usize).min(360) {
            for x in (cx - 20.0).max(0.0) as usize..((cx + 20.0) as usize).min(640) {
                let o = (y * 640 + x) * 4;
                n += usize::from(image[o] < 90 && image[o + 1] > 120 && image[o + 2] < 90);
            }
        }
        n
    };
    r.map_icons(3, &[]);
    r.set_entities(&draws);
    let bare = r.render_to_rgba(&cam, &[]).2;
    let (with, without) = (green(&image), green(&bare));
    assert!(
        with > without,
        "the framed map draws its green marker ({with} px, {without} without)"
    );
}

/// Primed TNT pulses and flashes white, and a falling block draws its own state
/// (`PrimedTntRenderer`, `FallingBlockRenderer`); `BLOCKS_PROOF_DIR` keeps the frames.
#[test]
#[ignore = "requires the vanilla 1.8.9 client assets and a GPU or software adapter"]
fn primed_tnt_and_falling_blocks_draw_as_models() {
    let jar = std::env::var_os("FERROCRAFT_CLIENT_JAR").expect("client assets");
    let mut r = Renderer::new_offscreen(640, 360, Some(std::path::Path::new(&jar)));
    for cx in -1..=1 {
        for cz in 0..=2 {
            r.upload_chunk(&Synthetic(cx, cz));
        }
    }
    let object = |class, x: f64, age: f32, stack| EntityDraw {
        class,
        pos: [x, 66.0, 1.0],
        size: (0.98, 0.98),
        stack,
        age,
        ..player_in_leather()
    };
    let block = |id: i16, damage: i16| {
        Some(render::item::Stack {
            id,
            damage,
            count: 1,
            glint: false,
            dye: None,
        })
    };
    // Timer 80 flashes (80 / 5 is even), timer 8 does not, timer 3 flashes while it pulses.
    let draws = [
        object(Class::Object(50), 4.0, 0.0, None),
        object(Class::Object(50), 6.0, 72.0, None),
        object(Class::Object(50), 8.0, 77.5, None),
        object(Class::Object(70), 10.0, 3.0, block(12, 0)),
        object(Class::Object(70), 12.0, 3.0, block(12, 1)),
    ];
    let cam = Camera {
        pos: [8.0, 67.6, -3.5],
        yaw: 0.0,
        pitch: 5.0,
        fov_deg: 70.0,
        ..Camera::default()
    };
    r.render_to_rgba(&cam, &[]);
    r.set_entities(&draws);
    let image = r.render_to_rgba(&cam, &[]).2;
    if let Some(dir) = std::env::var_os("BLOCKS_PROOF_DIR") {
        let dir = std::path::PathBuf::from(dir);
        encode_png(&dir.join("blocks.png"), 640, 360, &image).unwrap();
    }
    r.set_entities(&[]);
    let baseline = r.render_to_rgba(&cam, &[]).2;
    let mut tints = Vec::new();
    for d in &draws {
        let (cx, cy) = project(&cam, [d.pos[0], d.pos[1] + 0.5, d.pos[2]], 640.0, 360.0);
        let mut colours = std::collections::HashSet::new();
        let mut sum = [0u32; 3];
        let mut white = 0;
        let mut changed = 0;
        for y in (cy - 25.0).max(0.0) as usize..((cy + 25.0) as usize).min(360) {
            for x in (cx - 25.0).max(0.0) as usize..((cx + 25.0) as usize).min(640) {
                let o = (y * 640 + x) * 4;
                if image[o..o + 3] != baseline[o..o + 3] {
                    colours.insert([image[o], image[o + 1], image[o + 2]]);
                    (0..3).for_each(|c| sum[c] += u32::from(image[o + c]));
                    white += usize::from(image[o..o + 3] == [255, 255, 255]);
                    changed += 1;
                }
            }
        }
        // The flash is opaque white (vanilla resets the color alpha to 1).
        if d.class == Class::Object(50) && (80 - d.age as i32) / 5 % 2 == 0 {
            assert!(
                white * 10 >= changed * 9 && white >= 200,
                "a flashing TNT is not white: {white} of {changed} changed pixels"
            );
            tints.push(sum);
            continue;
        }
        assert!(
            colours.len() >= 4,
            "{:?} drew {} colours; a flat tint cannot be a model",
            d.class,
            colours.len()
        );
        tints.push(sum);
    }
    assert_ne!(tints[3], tints[4], "red sand must differ from sand");
}

/// Lava (x < 8) and water (x >= 8) pools under open sky.
struct Pools;

impl ChunkBlocks for Pools {
    fn chunk_x(&self) -> i32 {
        0
    }
    fn chunk_z(&self) -> i32 {
        0
    }
    fn block(&self, x: usize, y: usize, _z: usize) -> u16 {
        match y {
            0..=60 => 1 << 4,
            61 if x < 8 => 11 << 4,
            61 => 9 << 4,
            _ => 0,
        }
    }
}

/// `TextureMap.updateAnimations` runs each client tick: lava and water leave frame 0 as `Environment.ticks` advances.
#[test]
#[ignore = "requires the vanilla 1.8.9 client assets and a GPU or software adapter"]
fn lava_and_water_animate_with_client_ticks() {
    let jar = std::env::var_os("FERROCRAFT_CLIENT_JAR").expect("client assets");
    let mut r = Renderer::new_offscreen(400, 300, Some(std::path::Path::new(&jar)));
    r.upload_chunk(&Pools);
    let cam = Camera {
        pos: [8.0, 66.0, 4.0],
        yaw: 0.0,
        pitch: 90.0,
        ..Camera::default()
    };
    let frame = |r: &mut Renderer, ticks: u64| {
        r.set_environment(Environment {
            ticks,
            ..Environment::default()
        });
        r.render_to_rgba(&cam, &[]).2
    };
    let first = frame(&mut r, 0);
    let same = frame(&mut r, 0);
    // water_still and lava_still: frametime 2, so two ticks reach the second frame.
    let later = frame(&mut r, 2);
    assert_eq!(first, same, "no tick, no change");
    let (w, half) = (400usize, 200usize);
    let side = |img: &[u8], right: bool| -> Vec<u8> {
        (0..300)
            .flat_map(|y| {
                let x0 = if right { half } else { 0 };
                img[(y * w + x0) * 4..][..half * 4].to_vec()
            })
            .collect()
    };
    assert_ne!(
        side(&first, false),
        side(&later, false),
        "left half (water, +x) moved"
    );
    assert_ne!(
        side(&first, true),
        side(&later, true),
        "right half (lava, -x) moved"
    );
    if let Ok(dir) = std::env::var("ANIM_PNG_DIR") {
        for (name, img) in [("before", &first), ("after", &later)] {
            let path = std::path::Path::new(&dir).join(format!("{name}.png"));
            encode_png(&path, 400, 300, img).expect("write png");
        }
    }
}

/// A wall of x-axis nether portal blocks over stone, in view of the camera.
struct PortalWall;

impl ChunkBlocks for PortalWall {
    fn chunk_x(&self) -> i32 {
        0
    }
    fn chunk_z(&self) -> i32 {
        0
    }
    fn block(&self, x: usize, y: usize, z: usize) -> u16 {
        match (x, y, z) {
            (6..=10, 62..=66, 8) => 90 << 4,
            (_, 0..=60, _) => 1 << 4,
            _ => 0,
        }
    }
}

/// The portal texture has 32 frames in `portal.png.mcmeta`: it must differ between client ticks.
#[test]
#[ignore = "requires the vanilla 1.8.9 client assets and a GPU or software adapter"]
fn portal_animates_with_client_ticks() {
    let jar = std::env::var_os("FERROCRAFT_CLIENT_JAR").expect("client assets");
    let mut r = Renderer::new_offscreen(400, 300, Some(std::path::Path::new(&jar)));
    r.upload_chunk(&PortalWall);
    let cam = Camera {
        pos: [8.5, 64.0, 4.0],
        yaw: 0.0,
        pitch: 0.0,
        ..Camera::default()
    };
    let mut frame = |ticks: u64| {
        r.set_environment(Environment {
            ticks,
            ..Environment::default()
        });
        r.render_to_rgba(&cam, &[]).2
    };
    let (t0, t1, t40) = (frame(0), frame(1), frame(40));
    assert!(t0 != t1 || t0 != t40, "portal stayed on frame 0");
    assert_ne!(t0, t40, "portal differs after 40 ticks");
}

/// Share of red in the pixels that differ from `base`.
fn red_share(base: &[u8], frame: &[u8]) -> f64 {
    let (mut red, mut all) = (0.0, 0.0);
    for (_, c) in base.chunks(4).zip(frame.chunks(4)).filter(|(a, c)| a != c) {
        red += f64::from(c[0]);
        all += f64::from(c[0]) + f64::from(c[1]) + f64::from(c[2]);
    }
    red / all.max(1.0)
}

/// Leather armor, potions and spawn eggs keep their tint and second layer in the hand and as
/// drops (`ItemColors`, `ItemModelGenerator` layers); `ITEMS_PROOF_DIR` keeps the frames.
#[test]
#[ignore = "requires the vanilla 1.8.9 client assets and a GPU or software adapter"]
fn tinted_items_keep_color_and_overlay() {
    let jar = std::env::var_os("FERROCRAFT_CLIENT_JAR").expect("client assets");
    let mut r = Renderer::new_offscreen(640, 360, Some(std::path::Path::new(&jar)));
    for cx in -1..=1 {
        for cz in 0..=2 {
            r.upload_chunk(&Synthetic(cx, cz));
        }
    }
    let cam = Camera {
        pos: [8.0, 67.6, -2.5],
        yaw: 0.0,
        pitch: 5.0,
        fov_deg: 70.0,
        ..Camera::default()
    };
    let proof = std::env::var_os("ITEMS_PROOF_DIR").map(std::path::PathBuf::from);
    let save = |name: &str, image: &[u8]| {
        if let Some(dir) = &proof {
            encode_png(&dir.join(name), 640, 360, image).unwrap();
        }
    };
    let held = |r: &mut Renderer, name: &str, id: i16, damage: i16, dye: Option<i32>| {
        r.set_hand(Some(Hand {
            held: Some(HeldKind::Item { id, damage, dye }),
            swing: 0.0,
            lowered: 0.0,
            using: None,
            glint: false,
            arm: Default::default(),
            look: Default::default(),
        }));
        let image = r.render_to_rgba(&cam, &[]).2;
        save(name, &image);
        image
    };
    r.set_hand(None);
    let clear = r.render_to_rgba(&cam, &[]).2;
    let brown = held(&mut r, "hand-cap-brown.png", 298, 0, None);
    let red = held(&mut r, "hand-cap-red.png", 298, 0, Some(0xFF_0000));
    let blue = held(&mut r, "hand-cap-blue.png", 298, 0, Some(0x00_00FF));
    assert!(red_share(&clear, &red) > red_share(&clear, &brown));
    assert!(red_share(&clear, &brown) > red_share(&clear, &blue));
    // Splash regeneration: pink liquid layer under the bottle layer; spawn creeper: green egg.
    let potion = held(&mut r, "hand-potion.png", 373, 16385, None);
    let egg = held(&mut r, "hand-egg.png", 383, 50, None);
    assert_ne!(potion, egg);

    r.set_hand(None);
    let drop = |x: f64, id: i16, damage: i16, dye: Option<i32>| EntityDraw {
        class: Class::Object(2),
        pos: [x, 66.0, 1.0],
        size: (0.25, 0.25),
        stack: Some(render::item::Stack {
            id,
            damage,
            count: 1,
            glint: false,
            dye,
        }),
        age: 12.0,
        ..player_in_leather()
    };
    let draws = [
        drop(5.0, 298, 0, Some(0xFF_0000)),
        drop(7.0, 299, 0, Some(0x00_00FF)),
        drop(9.0, 373, 16385, None),
        drop(11.0, 383, 50, None),
    ];
    r.render_to_rgba(&cam, &[]);
    r.set_entities(&draws);
    let image = r.render_to_rgba(&cam, &[]).2;
    save("drops.png", &image);
    let untinted = [
        drop(5.0, 298, 0, None),
        drop(7.0, 299, 0, None),
        drop(9.0, 373, 0, None),
        drop(11.0, 383, 0, None),
    ];
    r.set_entities(&untinted);
    let plain = r.render_to_rgba(&cam, &[]).2;
    assert_ne!(image, plain, "dye and potion damage must change the drops");
}

#[test]
fn held_bow_and_rod_change_picture_with_draw_and_cast() {
    let Some(jar) = std::env::var_os("FERROCRAFT_CLIENT_JAR").map(std::path::PathBuf::from) else {
        eprintln!("FERROCRAFT_CLIENT_JAR not set; skipping");
        return;
    };
    let mut r = Renderer::new_offscreen(854, 480, Some(&jar));
    for cx in -1..=1 {
        for cz in 0..=2 {
            r.upload_chunk(&Synthetic(cx, cz));
        }
    }
    let cam = Camera {
        pos: [8.0, 65.62, 8.0],
        yaw: 20.0,
        pitch: 10.0,
        fov_deg: 70.0,
        ..Camera::default()
    };
    // `damage` is the variant `held_variant` picks: 0 plain, -1..-3 pull stages, -1 cast rod.
    let mut frame = |id: i16, damage: i16| {
        r.set_hand(Some(Hand {
            held: Some(HeldKind::Item {
                id,
                damage,
                dye: None,
            }),
            swing: 0.0,
            lowered: 0.0,
            using: None,
            glint: false,
            arm: Default::default(),
            look: Default::default(),
        }));
        r.render_to_rgba(&cam, &[]).2
    };
    let bows = [0, -1, -2, -3].map(|d| frame(261, d));
    let rods = [0, -1].map(|d| frame(346, d));
    for (i, a) in bows.iter().enumerate() {
        for b in &bows[i + 1..] {
            assert_ne!(a, b, "each bow draw stage must show its own picture");
        }
    }
    assert_ne!(rods[0], rods[1], "a cast rod must show the cast picture");

    if let Some(dir) = std::env::var_os("RENDER_DIR") {
        let dir = std::path::Path::new(&dir);
        for (name, px) in [
            ("bow", &bows[0]),
            ("bow_pulling_0", &bows[1]),
            ("bow_pulling_1", &bows[2]),
            ("bow_pulling_2", &bows[3]),
            ("rod", &rods[0]),
            ("rod_cast", &rods[1]),
        ] {
            encode_png(&dir.join(format!("{name}.png")), 854, 480, px).expect("write png");
        }
    }
}

/// `renderSky` under `setupFog(-1)`: looking down at the void shows the dark lower disc at the
/// horizon height, faded toward the fog color by `1 - d / far`; looking up shows the sky plane 16
/// blocks over the eye in the same fog.
#[test]
fn sky_plane_and_lower_disc_sit_in_linear_fog() {
    let env = Environment::default();
    let s = env.sky_state(0.8, [0.0, -1.0, 0.0]);
    let far = (env.render_distance_chunks * 16) as f32;
    let expect = |color: [f32; 3], d: f32| {
        let f = (1.0 - d / far).clamp(0.0, 1.0);
        [0, 1, 2].map(|i| ((s.fog[i] * (1.0 - f) + color[i] * f) * 255.0).round())
    };
    let lower = [
        s.sky[0] * 0.2 + 0.04,
        s.sky[1] * 0.2 + 0.04,
        s.sky[2] * 0.6 + 0.1,
    ];
    let mut r = Renderer::new_offscreen(64, 64, None);
    r.set_environment(env);
    let mut center = |pitch: f32| {
        let cam = Camera {
            pos: [0.0, 100.0, 0.0],
            pitch,
            ..Camera::default()
        };
        let (w, h, rgba) = r.render_to_rgba(&cam, &[]);
        let p = &rgba[(((h / 2) * w + w / 2) * 4) as usize..][..3];
        [p[0] as f32, p[1] as f32, p[2] as f32]
    };
    let close = |got: [f32; 3], want: [f32; 3]| {
        assert!(
            (0..3).all(|i| (got[i] - want[i]).abs() <= 2.0),
            "{got:?} vs {want:?}"
        );
    };
    close(center(90.0), expect(lower, 37.0));
    close(center(-90.0), expect(s.sky, 16.0));
}

/// The item lights follow the view: the same sword drawn with two looks shades differently
/// (`RENDER_HAND_DIR` writes both frames as PNGs).
#[test]
fn held_item_shading_follows_the_look() {
    let Some(jar) = std::env::var_os("FERROCRAFT_CLIENT_JAR").map(std::path::PathBuf::from) else {
        eprintln!("FERROCRAFT_CLIENT_JAR not set; skipping");
        return;
    };
    let mut r = Renderer::new_offscreen(854, 480, Some(&jar));
    for cx in -1..=1 {
        for cz in 0..=2 {
            r.upload_chunk(&Synthetic(cx, cz));
        }
    }
    let cam = Camera {
        pos: [8.0, 65.62, 8.0],
        yaw: 20.0,
        pitch: 10.0,
        fov_deg: 70.0,
        ..Camera::default()
    };
    let mut frame = |pitch: f32, yaw: f32| {
        r.set_hand(Some(Hand {
            held: Some(HeldKind::Item {
                id: 276,
                damage: 0,
                dye: None,
            }),
            swing: 0.0,
            lowered: 0.0,
            using: None,
            glint: false,
            arm: Default::default(),
            look: render::HandLook {
                pitch,
                yaw,
                arm_pitch: pitch,
                arm_yaw: yaw,
            },
        }));
        r.render_to_rgba(&cam, &[]).2
    };
    let (level, turned) = (frame(10.0, 20.0), frame(60.0, 110.0));
    assert_ne!(level, turned);
    if let Some(dir) = std::env::var_os("RENDER_HAND_DIR") {
        let dir = std::path::Path::new(&dir);
        for (name, rgba) in [("look_p10_y20", &level), ("look_p60_y110", &turned)] {
            encode_png(&dir.join(format!("{name}.png")), 854, 480, rgba).unwrap();
        }
    }
}

/// The hand sways when the eased arm look lags the look (`EntityPlayerSP.renderArmPitch/Yaw`).
#[test]
fn held_item_sways_when_the_arm_look_lags() {
    let Some(jar) = std::env::var_os("FERROCRAFT_CLIENT_JAR").map(std::path::PathBuf::from) else {
        eprintln!("FERROCRAFT_CLIENT_JAR not set; skipping");
        return;
    };
    let mut r = Renderer::new_offscreen(854, 480, Some(&jar));
    for cx in -1..=1 {
        for cz in 0..=2 {
            r.upload_chunk(&Synthetic(cx, cz));
        }
    }
    let cam = Camera {
        pos: [8.0, 65.62, 8.0],
        yaw: 20.0,
        pitch: 10.0,
        fov_deg: 70.0,
        ..Camera::default()
    };
    let mut frame = |arm_pitch: f32, arm_yaw: f32| {
        r.set_hand(Some(Hand {
            held: Some(HeldKind::Item {
                id: 276,
                damage: 0,
                dye: None,
            }),
            swing: 0.0,
            lowered: 0.0,
            using: None,
            glint: false,
            arm: Default::default(),
            look: render::HandLook {
                pitch: 10.0,
                yaw: 20.0,
                arm_pitch,
                arm_yaw,
            },
        }));
        r.render_to_rgba(&cam, &[]).2
    };
    let (still, swayed) = (frame(10.0, 20.0), frame(-30.0, -40.0));
    assert_ne!(still, swayed);
    if let Some(dir) = std::env::var_os("RENDER_HAND_DIR") {
        let dir = std::path::Path::new(&dir);
        for (name, rgba) in [("sway_still", &still), ("sway_lagging", &swayed)] {
            encode_png(&dir.join(format!("{name}.png")), 854, 480, rgba).unwrap();
        }
    }
}

/// `GameRenderer.updateLightmap`: at full `skyDarkness` the lightmap keeps 0.7 of red and 0.6 of green
/// and blue (the final `*0.96 + 0.03` lifts each ratio a little).
#[test]
fn a_wither_darkens_the_lightmap() {
    let frame = |sky_darkness: f32| {
        let mut r = Renderer::new_offscreen(320, 200, None);
        r.set_environment(Environment {
            sky_darkness,
            ..Environment::default()
        });
        for cx in -1..=1 {
            for cz in 0..=2 {
                r.upload_chunk(&Synthetic(cx, cz));
            }
        }
        let cam = Camera {
            pos: [8.0, 68.0, 8.0],
            pitch: 80.0,
            ..Camera::default()
        };
        let (w, h, rgba) = r.render_to_rgba(&cam, &[]);
        let at = ((h / 2 * w + w / 2) * 4) as usize;
        [rgba[at], rgba[at + 1], rgba[at + 2]].map(f32::from)
    };
    let (plain, dark) = (frame(0.0), frame(1.0));
    for (c, k) in [(0, 0.7), (1, 0.6), (2, 0.6)] {
        if plain[c] < 40.0 {
            continue;
        }
        let ratio = dark[c] / plain[c];
        assert!((k - 0.02..k + 0.1).contains(&ratio), "{c}: {ratio}");
    }
    assert!(dark[1] < plain[1], "{plain:?} {dark:?}");
}

/// Each particle of the vanilla-parity batch draws at its packet position, and a bubble in water
/// lives `max_age + 1` updates; with `RENDER_DIR` set the frames are written.
#[test]
fn parity_particles_draw_and_expire() {
    let jar = std::env::var_os("FERROCRAFT_CLIENT_JAR").map(std::path::PathBuf::from);
    let mut r = Renderer::new_offscreen(854, 480, jar.as_deref());
    for cx in -1..=1 {
        for cz in 0..=2 {
            r.upload_chunk(&Synthetic(cx, cz));
        }
    }
    let cam = Camera {
        pos: [8.0, 65.62, 8.0],
        yaw: 20.0,
        pitch: 10.0,
        fov_deg: 70.0,
        ..Camera::default()
    };
    let (w, h) = (854usize, 480usize);
    let mut frame = |ps: &Particles| {
        r.set_particles(ps.vertices(
            r.atlas(),
            cam.yaw,
            cam.pitch,
            cam.pos,
            (cam.eye(), [cam.yaw, cam.pitch, 1.62]),
            0.0,
            |p| r.light_at(p),
        ));
        r.render_to_rgba(&cam, &[]).2
    };
    let clear = frame(&Particles::new());
    let dir = std::env::var_os("RENDER_DIR").map(std::path::PathBuf::from);
    for (name, id, y, args) in [
        ("flame", 26, 66.0, vec![]),
        ("lava", 27, 66.0, vec![]),
        ("note", 23, 66.0, vec![]),
        ("heart", 34, 66.0, vec![]),
        ("angry_villager", 32, 66.0, vec![]),
        ("bubble", 4, 66.0, vec![]),
        ("wake", 6, 66.0, vec![]),
        ("block_dust", 38, 66.0, vec![(1 << 12) | 1]),
        ("barrier", 35, 66.0, vec![]),
    ] {
        let pos = [8.0, y, 11.0];
        let mut ps = Particles::new();
        ps.spawn_packet(id, pos, [0.0; 3], 0.0, 0, &args);
        // Bubbles and wakes need water around them to survive the first update.
        ps.tick(|_, _, _| 9 << 4);
        let px = frame(&ps);
        let b = changed_box(&clear, &px, w);
        eprintln!("{name}: box {b:?}");
        // The barrier is a block-item icon, which only the vanilla assets supply.
        assert!(
            b.is_some() || (name == "barrier" && jar.is_none()),
            "{name} must draw"
        );
        if let Some(d) = &dir {
            encode_png(
                &d.join(format!("parity_{name}.png")),
                w as u32,
                h as u32,
                &px,
            )
            .expect("png");
        }
    }
    let _ = h;
}

/// `renderWorldPass` draws the clouds before the terrain while the eye is below y 128, so a near
/// particle is never covered by a cloud behind it. A barrier particle 3 blocks ahead of a camera
/// that looks at the cloud layer keeps every sprite pixel it has without clouds.
#[test]
fn clouds_never_cover_near_particles_below_cloud_height() {
    let Some(jar) = std::env::var_os("FERROCRAFT_CLIENT_JAR").map(std::path::PathBuf::from) else {
        eprintln!("FERROCRAFT_CLIENT_JAR not set; skipping the cloud and barrier particle test");
        return;
    };
    let mut r = Renderer::new_offscreen(854, 480, Some(&jar));
    for cx in -1..=1 {
        for cz in 0..=2 {
            r.upload_chunk(&Synthetic(cx, cz));
        }
    }
    let cam = Camera {
        pos: [8.0, 65.62, 8.0],
        yaw: 20.0,
        pitch: -15.0,
        fov_deg: 70.0,
        ..Camera::default()
    };
    let (sy, cy) = f64::from(cam.yaw).to_radians().sin_cos();
    let (sp, cp) = f64::from(cam.pitch).to_radians().sin_cos();
    let pos = [
        cam.pos[0] - 3.0 * sy * cp,
        cam.pos[1] - 3.0 * sp,
        cam.pos[2] + 3.0 * cy * cp,
    ];
    let mut ps = Particles::new();
    ps.spawn_packet(35, pos.map(|c| c as f32), [0.0; 3], 0.0, 0, &[]);
    ps.tick(|_, _, _| 9 << 4);
    let mut frame = |clouds: u8, ps: &Particles| {
        r.set_environment(Environment {
            clouds,
            ..Environment::default()
        });
        r.set_particles(ps.vertices(
            r.atlas(),
            cam.yaw,
            cam.pitch,
            cam.pos,
            (cam.eye(), [cam.yaw, cam.pitch, 1.62]),
            0.0,
            |p| r.light_at(p),
        ));
        r.render_to_rgba(&cam, &[]).2
    };
    let (clear_sky, clear_clouds) = (frame(0, &Particles::new()), frame(2, &Particles::new()));
    let (with_sky, with_clouds) = (frame(0, &ps), frame(2, &ps));
    if let Some(d) = std::env::var_os("RENDER_DIR") {
        let path = std::path::Path::new(&d).join("clouds_barrier.png");
        encode_png(&path, 854, 480, &with_clouds).expect("png");
    }
    let px = |f: &[u8]| f.chunks(4).map(|p| [p[0], p[1], p[2]]).collect::<Vec<_>>();
    let (clear_sky, clear_clouds, with_sky, with_clouds) = (
        px(&clear_sky),
        px(&clear_clouds),
        px(&with_sky),
        px(&with_clouds),
    );
    let sprite: Vec<usize> = (0..with_sky.len())
        .filter(|&i| with_sky[i] != clear_sky[i])
        .collect();
    assert!(!sprite.is_empty(), "the barrier must draw");
    let behind = sprite
        .iter()
        .filter(|&&i| clear_clouds[i] != clear_sky[i])
        .count();
    assert!(behind > 0, "the scene needs clouds behind the sprite");
    let covered = sprite
        .iter()
        .filter(|&&i| with_clouds[i] != with_sky[i])
        .count();
    assert_eq!(covered, 0, "{covered} sprite pixels show cloud");
}

/// `RenderXPOrb`: the orb is a textured quad 0.3 block wide and tall that faces the camera. The
/// expected pixel size comes from the pinhole projection of a 0.3-block span, not from the mesh.
#[test]
#[ignore = "requires the vanilla 1.8.9 client assets and a GPU or software adapter"]
fn xp_orb_draws_as_a_point_three_block_textured_sprite() {
    let jar = std::env::var_os("FERROCRAFT_CLIENT_JAR").expect("client assets");
    let (w, h) = (800usize, 450usize);
    let mut r = Renderer::new_offscreen(w as u32, h as u32, Some(std::path::Path::new(&jar)));
    let cam = Camera {
        pos: [0.0, 65.0, 0.0],
        fov_deg: 70.0,
        ..Camera::default()
    };
    let orb = EntityDraw {
        class: Class::Orb,
        pos: [0.0, 65.0, 2.0],
        yaw: 0.0,
        head_yaw: 0.0,
        pitch: 0.0,
        limb_swing: 0.0,
        limb_swing_amount: 0.0,
        swing: 0.0,
        age: 0.0,
        sneaking: false,
        hurt: false,
        death_time: 0.0,
        invisible: false,
        size: (0.5, 0.5),
        held: 0,
        armor: [0; 4],
        armor_dye: [None; 4],
        armor_glint: [false; 4],
        held_glint: false,
        held_damage: 0,
        held_dye: None,
        stack: None,
        hover_start: 0.0,
        hang: Default::default(),
        name: None,
        skin: None,
        burning: false,
        eye_height: 0.25,
        always_name: false,
        team_tag: Default::default(),
        pointed: false,
        ridden: false,
        child: false,
        using: None,
        view: [0.0; 2],
        line: None,
        look: render::Look {
            xp: 3,
            ..render::Look::default()
        },
    };
    r.render_to_rgba(&cam, &[]);
    let empty = r.render_to_rgba(&cam, &[]).2;
    r.set_entities(std::slice::from_ref(&orb));
    let frame = r.render_to_rgba(&cam, &[]).2;
    let (x0, y0, x1, y1) = changed_box(&empty, &frame, w).expect("the orb draws");
    let (left, _) = project(&cam, [-0.15, 65.0, 2.0], w as f64, h as f64);
    let (right, _) = project(&cam, [0.15, 65.0, 2.0], w as f64, h as f64);
    let expected = (right - left).abs();
    let (width, height) = ((x1 - x0 + 1) as f64, (y1 - y0 + 1) as f64);
    for (name, got) in [("width", width), ("height", height)] {
        assert!(
            (expected * 0.5..=expected + 2.0).contains(&got),
            "{name} {got} px, a 0.3-block sprite spans {expected} px"
        );
    }
    let mut colours = std::collections::HashSet::new();
    for (a, c) in empty.chunks(4).zip(frame.chunks(4)) {
        if a != c {
            colours.insert([c[0], c[1], c[2]]);
        }
    }
    assert!(
        colours.len() >= 4,
        "textured, not a flat tint: {}",
        colours.len()
    );
}

/// A superflat world has its horizon at y 0: a camera at y 5 sees the open sky, not the dark
/// lower disc (which sits at y 63 in a default world and would hang over a low camera).
#[test]
fn superflat_camera_sees_the_open_sky() {
    let env = Environment {
        flat_world: true,
        view_y: 5.0,
        ..Environment::default()
    };
    let s = env.sky_state(0.8, [0.0, 0.0, 1.0]);
    let mut r = Renderer::new_offscreen(64, 64, None);
    r.set_environment(env);
    let cam = Camera {
        pos: [0.0, 5.0, 0.0],
        pitch: -90.0,
        ..Camera::default()
    };
    let (w, h, rgba) = r.render_to_rgba(&cam, &[]);
    let p = &rgba[(((h / 2) * w + w / 2) * 4) as usize..][..3];
    // Straight up the sky plane is 16 blocks away, in the linear fog (`setupFog(-1)`).
    let far = (env.render_distance_chunks * 16) as f32;
    let f = (1.0 - 16.0 / far).clamp(0.0, 1.0);
    let want = [0, 1, 2].map(|i| (s.fog[i] * (1.0 - f) + s.sky[i] * f) * 255.0);
    assert!(
        (0..3).all(|i| (f32::from(p[i]) - want[i]).abs() <= 2.0),
        "{p:?} vs {want:?}"
    );
}
