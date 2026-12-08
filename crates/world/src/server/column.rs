//! Anvil chunk columns of the integrated server: reading `AnvilChunkLoader.readChunkFromNBT` data
//! and writing the `S21PacketChunkData` payload.

use std::{
    cell::{OnceCell, RefCell},
    collections::HashMap,
    io,
};

use ferrocraft_protocol::{
    nbt::{Compound, Nbt, Tag},
    Reader, Wire,
};

use super::{
    bad,
    gen::{
        decorate::{
            self,
            area::{Area, Raw},
        },
        noise::{simplex::Perlin, Generator},
        structure::Structures,
        WorldType,
    },
    JavaRandom, LevelInfo, World,
};
use crate::region::{Chunk, Region};

pub(super) fn get<'a>(c: &'a Compound, key: &str) -> Option<&'a Tag> {
    c.iter().find(|(k, _)| k == key).map(|(_, t)| t)
}

fn get_mut<'a>(c: &'a mut Compound, key: &str) -> Option<&'a mut Tag> {
    c.iter_mut().find(|(k, _)| k == key).map(|(_, t)| t)
}

/// One section of an Anvil chunk, as `ExtendedBlockStorage` holds it.
#[derive(Clone)]
struct Section {
    y: u8,
    /// `id << 4 | meta`, indexed `y << 8 | z << 4 | x`.
    blocks: Vec<u16>,
    block_light: Vec<u8>,
    sky_light: Vec<u8>,
}

/// The block part of an Anvil chunk (`AnvilChunkLoader.readChunkFromNBT`).
#[derive(Clone)]
pub(super) struct Column {
    sections: Vec<Section>,
    biomes: Vec<u8>,
    /// The tile entities of a generated chunk (chests and spawners of dungeons).
    tiles: Vec<Tag>,
    /// The entities of a generated chunk (structure villagers, witches and guardians).
    entities: Vec<Tag>,
}

/// The noise generator, the seed, `BiomeGenBase.temperatureNoise` and the structures (`None`
/// with `MapFeatures` off).
type Gen = (Generator, i64, Perlin, Option<RefCell<Structures>>);

/// The generator of the world, made on first use, the raw chunks that population reads and
/// writes, and the finished chunks.
/// shortcut: generated chunks stay in memory until a block breaks in them; add unloading with
/// on-demand chunk loading.
#[derive(Default)]
pub(super) struct Generated {
    generator: OnceCell<Option<Gen>>,
    raw: RefCell<HashMap<(i32, i32), Raw>>,
    chunks: RefCell<HashMap<(i32, i32), Column>>,
}

fn bytes(c: &Compound, key: &str, len: usize) -> io::Result<Vec<u8>> {
    match get(c, key) {
        Some(Tag::ByteArray(b)) if b.len() == len => Ok(b.iter().map(|&v| v as u8).collect()),
        _ => Err(bad(format!("chunk section: bad {key}"))),
    }
}

fn nibble(a: &[u8], i: usize) -> u16 {
    u16::from(a[i >> 1] >> ((i & 1) * 4) & 0xf)
}

impl Column {
    pub(super) fn parse(nbt: &[u8]) -> io::Result<Self> {
        let nbt = Nbt::read(&mut Reader::new(nbt)).map_err(|e| bad(format!("chunk: {e:?}")))?;
        let Some(Tag::Compound(level)) = get(&nbt.root, "Level") else {
            return Err(bad("chunk: no Level compound".into()));
        };
        let mut sections = Vec::new();
        if let Some(Tag::List(list)) = get(level, "Sections") {
            for s in list {
                let Tag::Compound(s) = s else { continue };
                let Some(Tag::Byte(y)) = get(s, "Y") else {
                    return Err(bad("chunk section: no Y".into()));
                };
                let ids = bytes(s, "Blocks", 4096)?;
                let data = bytes(s, "Data", 2048)?;
                let add = bytes(s, "Add", 2048).ok();
                let blocks = (0..4096)
                    .map(|i| {
                        let high = add.as_deref().map_or(0, |a| nibble(a, i));
                        (u16::from(ids[i]) | high << 8) << 4 | nibble(&data, i)
                    })
                    .collect();
                sections.push(Section {
                    y: *y as u8,
                    blocks,
                    block_light: bytes(s, "BlockLight", 2048)?,
                    sky_light: bytes(s, "SkyLight", 2048)?,
                });
            }
        }
        sections.retain(|s| s.y < 16);
        sections.sort_by_key(|s| s.y);
        let biomes = bytes(level, "Biomes", 256).unwrap_or_else(|_| vec![0; 256]);
        Ok(Self {
            sections,
            biomes,
            tiles: Vec::new(),
            entities: Vec::new(),
        })
    }

    /// `S21PacketChunkData.func_179756_a` for a full overworld chunk: the bitmask of the sections
    /// that hold a block, then their blocks, block light, sky light and the biomes.
    pub(super) fn packet_data(&self) -> (u16, Vec<u8>) {
        let used: Vec<&Section> = self
            .sections
            .iter()
            .filter(|s| s.blocks.iter().any(|&b| b >> 4 != 0))
            .collect();
        let mask = used.iter().fold(0u16, |m, s| m | 1 << s.y);
        let mut out = Vec::with_capacity(used.len() * (8192 + 4096) + 256);
        for s in &used {
            out.extend(s.blocks.iter().flat_map(|b| b.to_le_bytes()));
        }
        for s in &used {
            out.extend_from_slice(&s.block_light);
        }
        for s in &used {
            out.extend_from_slice(&s.sky_light);
        }
        out.extend_from_slice(&self.biomes);
        (mask, out)
    }

    /// The highest non-air block in column `x`, `z` (chunk-local).
    pub(super) fn top_block(&self, x: usize, z: usize) -> Option<i32> {
        self.sections.iter().rev().find_map(|s| {
            (0..16)
                .rev()
                .find(|y| s.blocks[y << 8 | z << 4 | x] >> 4 != 0)
                .map(|y| i32::from(s.y) * 16 + y as i32)
        })
    }

    /// `ChunkProviderFlat.provideChunk` for the default `FlatGeneratorInfo`
    /// (`3;7,2*3,2;1;village`): bedrock, two dirt, grass, plains biome, sky light above.
    /// shortcut: ignores `generatorOptions` and the village; parse them with Customize (#1064).
    fn flat() -> Self {
        let mut blocks = vec![0u16; 4096];
        for (y, id) in [7u16, 3, 3, 2].into_iter().enumerate() {
            blocks[y << 8..(y + 1) << 8].fill(id << 4);
        }
        let mut sky_light = vec![0xffu8; 2048];
        sky_light[..4 << 7].fill(0);
        Self {
            sections: vec![Section {
                y: 0,
                blocks,
                block_light: vec![0; 2048],
                sky_light,
            }],
            biomes: vec![1; 256],
            tiles: Vec::new(),
            entities: Vec::new(),
        }
    }

    /// The `Chunk` of a `ChunkProviderGenerate` primer after population, with the sky light
    /// `sky` (primer order). shortcut: no block light (lava); add it with the server lighting
    /// engine.
    fn generated(raw: &Raw, sky: &[u8]) -> Self {
        let (blocks, biomes) = (&raw.blocks, &raw.biomes);
        let state = |x: usize, y: usize, z: usize| blocks[x << 12 | z << 8 | y];
        let top = (0..256)
            .rev()
            .find(|&y| (0..256).any(|c| state(c & 15, y, c >> 4) != 0))
            .map_or(0, |y| y >> 4);
        let mut sections: Vec<Section> = (0..=top)
            .map(|sy| Section {
                y: sy as u8,
                blocks: (0..4096)
                    .map(|i| state(i & 15, sy << 4 | i >> 8, i >> 4 & 15))
                    .collect(),
                block_light: vec![0; 2048],
                sky_light: vec![0; 2048],
            })
            .collect();
        for c in 0..256 {
            for y in 0..(top + 1) << 4 {
                let s = &mut sections[y >> 4];
                let i = (y & 15) << 8 | c;
                s.sky_light[i >> 1] |= sky[(c & 15) << 12 | (c >> 4) << 8 | y] << ((i & 1) * 4);
            }
        }
        Self {
            sections,
            biomes: biomes.to_vec(),
            tiles: raw.tiles.iter().cloned().map(Tag::Compound).collect(),
            entities: raw.entities.iter().cloned().map(Tag::Compound).collect(),
        }
    }

    /// `AnvilChunkLoader.writeChunkToNBT` for chunk `x`, `z` with no entities, so a vanilla
    /// client can open the saved world.
    fn to_nbt(&self, x: i32, z: i32) -> Vec<u8> {
        let half = |n: &[u16], f: fn(u16) -> u8| {
            (0..2048)
                .map(|i| (f(n[2 * i]) | f(n[2 * i + 1]) << 4) as i8)
                .collect()
        };
        let bytes = |b: &[u8]| Tag::ByteArray(b.iter().map(|&v| v as i8).collect());
        let sections = self
            .sections
            .iter()
            .map(|s| {
                let mut c = vec![
                    ("Y".into(), Tag::Byte(s.y as i8)),
                    (
                        "Blocks".into(),
                        Tag::ByteArray(s.blocks.iter().map(|b| (b >> 4) as u8 as i8).collect()),
                    ),
                    (
                        "Data".into(),
                        Tag::ByteArray(half(&s.blocks, |b| (b & 15) as u8)),
                    ),
                    ("BlockLight".into(), bytes(&s.block_light)),
                    ("SkyLight".into(), bytes(&s.sky_light)),
                ];
                if s.blocks.iter().any(|b| b >> 12 != 0) {
                    c.push((
                        "Add".into(),
                        Tag::ByteArray(half(&s.blocks, |b| (b >> 12) as u8)),
                    ));
                }
                Tag::Compound(c)
            })
            .collect();
        let height = (0..256)
            .map(|i| self.top_block(i & 15, i >> 4).map_or(0, |y| y + 1))
            .collect();
        let level = vec![
            ("xPos".into(), Tag::Int(x)),
            ("zPos".into(), Tag::Int(z)),
            ("LastUpdate".into(), Tag::Long(0)),
            ("V".into(), Tag::Byte(1)),
            ("LightPopulated".into(), Tag::Byte(1)),
            ("TerrainPopulated".into(), Tag::Byte(1)),
            ("InhabitedTime".into(), Tag::Long(0)),
            ("Sections".into(), Tag::List(sections)),
            ("Biomes".into(), bytes(&self.biomes)),
            ("HeightMap".into(), Tag::IntArray(height)),
            ("Entities".into(), Tag::List(self.entities.clone())),
            ("TileEntities".into(), Tag::List(self.tiles.clone())),
        ];
        let mut raw = Vec::new();
        Nbt {
            name: String::new(),
            root: vec![("Level".into(), Tag::Compound(level))],
        }
        .write(&mut raw);
        raw
    }
}

/// `ChunkProviderServer.loadChunk` then `Chunk.populateChunk`: the chunk and its -x, -z and -xz
/// neighbours, in that order, are populated when the chunk and its +x, +z and +xz neighbours
/// exist. Population writes into those 2x2 chunks, so the order in which chunks load decides
/// how features of neighbour chunks meet (springs that flow into a mineshaft, for example).
/// shortcut: a chunk that a population write makes runs no `populateChunk` until it is loaded.
fn load(area: &mut Area, gen: &Gen, x: i32, z: i32) {
    let (_, seed, _, structures) = gen;
    area.chunk(x, z);
    let ready: Vec<_> = [(x, z), (x - 1, z), (x, z - 1), (x - 1, z - 1)]
        .into_iter()
        .filter(|&(px, pz)| {
            [(0, 0), (1, 0), (0, 1), (1, 1)]
                .iter()
                .all(|(dx, dz)| area.chunks.contains_key(&(px + dx, pz + dz)))
        })
        .collect();
    for (px, pz) in ready {
        if !std::mem::replace(&mut area.chunk(px, pz).populated, true) {
            area.populate_light(px, pz);
            let mut s = structures.as_ref().map(RefCell::borrow_mut);
            decorate::populate(area, s.as_deref_mut(), *seed, px, pz);
        }
    }
}

/// `MinecraftServer.initialWorldChunkLoad`: the chunks every 16 blocks to 192 around the spawn,
/// x then z, before any player loads a chunk.
fn spawn_area(area: &mut Area, gen: &Gen, [sx, sz]: [i32; 2]) {
    for i in (-192..=192).step_by(16) {
        for j in (-192..=192).step_by(16) {
            load(area, gen, (sx + i) >> 4, (sz + j) >> 4);
        }
    }
    // Two world ticks run before a new server stops, 1000 scheduled ticks each.
    area.tick_falls(2000);
}

/// `WorldServer.createSpawnPosition`: `findBiomePosition(0, 0, 256)` over the 1:4 biomes,
/// then a random walk until the ground above sea level is grass; each probe loads its chunk.
fn spawn(area: &mut Area, gen: &Gen) -> (i32, i32) {
    let seed = gen.1;
    let mut r = JavaRandom::new(seed as u64);
    let ids = super::gen::layer::biomes_for_area(seed, gen.0.world_type(), -64, -64, 129, 129);
    let (mut i, mut k, mut found) = (0, 0, 0);
    for (n, id) in ids.iter().enumerate() {
        if [4, 1, 5, 19, 18, 21, 22].contains(id) && (found == 0 || r.next_int(found + 1) == 0) {
            (i, k) = ((-64 + n as i32 % 129) << 2, (-64 + n as i32 / 129) << 2);
            found += 1;
        }
    }
    for _ in 0..1000 {
        load(area, gen, i >> 4, k >> 4);
        let mut y = 63;
        while !area.air([i, y + 1, k]) {
            y += 1;
        }
        if area.block([i, y, k]) >> 4 == 2 {
            break;
        }
        i += r.next_int(64) - r.next_int(64);
        k += r.next_int(64) - r.next_int(64);
    }
    (i, k)
}

/// The finished chunk `x`, `z`: its 3x3 chunks load in vanilla's `PlayerManager` order (x, then
/// z), which runs the four populations that write into it, then the chunk is lit.
fn finish(raw: &mut HashMap<(i32, i32), Raw>, gen: &Gen, x: i32, z: i32) -> Column {
    let (generator, _, temperature, _) = gen;
    let mut area = Area {
        chunks: raw,
        generator,
        temperature,
        immediate: false,
    };
    for dx in -1..=1 {
        for dz in -1..=1 {
            load(&mut area, gen, x + dx, z + dz);
        }
    }
    area.tick_falls(usize::MAX);
    let sky = sky_light(&area, x, z);
    Column::generated(area.chunk(x, z), &sky)
}

/// Sky light of chunk `x`, `z` after population, in primer order (`x << 12 | z << 8 | y`):
/// `Chunk.generateSkylightMap` down each column of the 3x3 chunks around it, then
/// `World.checkLight` spreads it sideways and down, each step less the block's opacity (at
/// least 1), so light under a canopy comes in from the open columns around it (#1107).
fn sky_light(area: &Area, x: i32, z: i32) -> Vec<u8> {
    const W: usize = 48;
    let idx = |bx: usize, bz: usize, y: usize| (bx * W + bz) << 8 | y;
    let mut op = vec![0u8; W * W * 256];
    for (dx, dz) in (0..3).flat_map(|a| (0..3).map(move |b| (a, b))) {
        let Some(c) = area.chunks.get(&(x - 1 + dx as i32, z - 1 + dz as i32)) else {
            continue;
        };
        for (i, &b) in c.blocks.iter().enumerate() {
            op[idx(dx << 4 | i >> 12, dz << 4 | (i >> 8 & 15), i & 255)] =
                decorate::opacity(b) as u8;
        }
    }
    let mut light = vec![0u8; W * W * 256];
    let mut queue: [Vec<usize>; 16] = Default::default();
    for col in 0..W * W {
        let mut l = 15u8;
        for y in (1..256).rev() {
            let i = col << 8 | y;
            let k = if op[i] == 0 && l != 15 { 1 } else { op[i] };
            l = l.saturating_sub(k);
            if l == 0 {
                break;
            }
            light[i] = l;
            queue[l as usize].push(i);
        }
    }
    for l in (2..16).rev() {
        while let Some(i) = queue[l].pop() {
            if light[i] as usize != l {
                continue;
            }
            let (col, y) = (i >> 8, i & 255);
            let (bx, bz) = (col / W, col % W);
            let near = [
                (bx > 0).then(|| i - (W << 8)),
                (bx + 1 < W).then(|| i + (W << 8)),
                (bz > 0).then(|| i - 256),
                (bz + 1 < W).then(|| i + 256),
                (y > 0).then(|| i - 1),
                (y < 255).then(|| i + 1),
            ];
            for n in near.into_iter().flatten() {
                let v = (l as u8).saturating_sub(op[n].max(1));
                if v > light[n] {
                    light[n] = v;
                    queue[v as usize].push(n);
                }
            }
        }
    }
    (0..65536)
        .map(|i| light[idx(16 | i >> 12, 16 | (i >> 8 & 15), i & 255)])
        .collect()
}

impl LevelInfo {
    pub(super) fn game_rule(&self, rule: &str) -> Option<&str> {
        match self.get("GameRules") {
            Some(Tag::Compound(rules)) => match get(rules, rule) {
                Some(Tag::String(v)) => Some(v),
                _ => None,
            },
            _ => None,
        }
    }

    /// `ChunkProviderGenerate` for a `default`, `largeBiomes` or `amplified` world, else `None`.
    fn generator(&self) -> Option<Gen> {
        let Some(Tag::String(name)) = self.get("generatorName") else {
            return None;
        };
        let world_type = [
            ("default", WorldType::Default),
            ("largeBiomes", WorldType::LargeBiomes),
            ("amplified", WorldType::Amplified),
        ]
        .into_iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name))?
        .1;
        let seed = self.long("RandomSeed");
        let temperature = Perlin::new(&mut JavaRandom::new(1234), 1);
        let features = !matches!(self.get("MapFeatures"), Some(Tag::Byte(0)));
        let structures = features.then(|| RefCell::new(Structures::new(seed, world_type)));
        Some((
            Generator::new(seed, world_type),
            seed,
            temperature,
            structures,
        ))
    }
}

impl World {
    /// The index in `regions` of the region that holds chunk `x`, `z`.
    fn region(&self, x: i32, z: i32) -> Option<usize> {
        let name = format!("r.{}.{}.mca", x >> 5, z >> 5);
        self.regions
            .iter()
            .position(|(p, _)| p.file_name().is_some_and(|n| n == name.as_str()))
    }

    /// The chunk at chunk coordinates `x`, `z`: from its region, else generated.
    /// Generated chunks are not saved (deterministic).
    pub(super) fn column(&self, x: i32, z: i32) -> io::Result<Option<Column>> {
        self.with_column(x, z, Column::clone)
    }

    /// `f` of the chunk at `x`, `z`, without a copy of a cached generated chunk.
    fn with_column<R>(
        &self,
        x: i32,
        z: i32,
        f: impl FnOnce(&Column) -> R,
    ) -> io::Result<Option<R>> {
        let stored = self
            .region(x, z)
            .and_then(|r| {
                self.regions[r]
                    .1
                    .chunk((x & 31) as usize, (z & 31) as usize)
            })
            .map(|c| Column::parse(&c.nbt))
            .transpose()?;
        if let Some(c) = stored {
            return Ok(Some(f(&c)));
        }
        if matches!(self.info.get("generatorName"), Some(Tag::String(s)) if s == "flat") {
            return Ok(Some(f(&Column::flat())));
        }
        let Some(gen) = self.gen() else {
            return Ok(None);
        };
        let g = &self.generated;
        let mut chunks = g.chunks.borrow_mut();
        let column = chunks
            .entry((x, z))
            .or_insert_with(|| finish(&mut g.raw.borrow_mut(), gen, x, z));
        Ok(Some(f(column)))
    }

    /// The generator, made on first use; the spawn area loads then, as in vanilla.
    fn gen(&self) -> Option<&Gen> {
        let g = &self.generated;
        g.generator
            .get_or_init(|| {
                let gen = self.info.generator()?;
                let mut area = Area {
                    chunks: &mut g.raw.borrow_mut(),
                    generator: &gen.0,
                    temperature: &gen.2,
                    immediate: false,
                };
                let spawn = [self.info.int("SpawnX"), self.info.int("SpawnZ")];
                spawn_area(&mut area, &gen, spawn);
                Some(gen)
            })
            .as_ref()
    }

    /// `WorldServer.createSpawnPosition` for a new world (`initialized` 0): the spawn search at
    /// `getAverageGroundLevel` 64, then the spawn area loads around it.
    pub(super) fn create_spawn(&mut self) {
        if !matches!(self.info.get("initialized"), Some(Tag::Byte(0))) {
            return;
        }
        let Some(gen) = self.info.generator() else {
            return;
        };
        let mut area = Area {
            chunks: self.generated.raw.get_mut(),
            generator: &gen.0,
            temperature: &gen.2,
            immediate: false,
        };
        let (x, z) = spawn(&mut area, &gen);
        spawn_area(&mut area, &gen, [x, z]);
        for (key, v) in [("SpawnX", x), ("SpawnY", 64), ("SpawnZ", z)] {
            self.info.set(key, Tag::Int(v));
        }
        self.info.set("initialized", Tag::Byte(1));
        self.generated.generator = OnceCell::from(Some(gen));
    }

    /// `PlayerManager.addPlayer` and `updateMountedMovingPlayer`: each new chunk of a player's
    /// view loads at once, in the given order (x, then z), before chunks are sent. The load
    /// order decides how features of neighbour chunks meet.
    pub(super) fn load_chunks(&self, chunks: &[(i32, i32)]) {
        let Some(gen) = self.gen() else {
            return;
        };
        let mut raw = self.generated.raw.borrow_mut();
        let mut area = Area {
            chunks: &mut raw,
            generator: &gen.0,
            temperature: &gen.2,
            immediate: false,
        };
        for &(x, z) in chunks {
            let stored = self.region(x, z).is_some_and(|r| {
                self.regions[r]
                    .1
                    .chunk((x & 31) as usize, (z & 31) as usize)
                    .is_some()
            });
            if !stored {
                load(&mut area, gen, x, z);
            }
        }
    }

    /// The block state (`id << 4 | meta`) at `p`; 0 in a chunk that is not stored.
    pub(super) fn block_state(&self, [x, y, z]: [i32; 3]) -> io::Result<u16> {
        let state = self.with_column(x >> 4, z >> 4, |column| {
            column
                .sections
                .iter()
                .find(|s| i32::from(s.y) == y >> 4)
                .map_or(0, |s| {
                    s.blocks[((y & 15) << 8 | (z & 15) << 4 | (x & 15)) as usize]
                })
        })?;
        Ok(state.unwrap_or(0))
    }

    /// `World.setBlockToAir` on the stored Anvil NBT: the block id, meta and add nibbles, its
    /// light, and the tile entity at the block. A generated chunk is stored first, so the break
    /// is saved; a block in no chunk stays as it is.
    pub(super) fn set_air(&mut self, [x, y, z]: [i32; 3]) -> io::Result<()> {
        let (cx, cz) = (x >> 4, z >> 4);
        let (rx, rz) = ((cx & 31) as usize, (cz & 31) as usize);
        let stored = self
            .region(cx, cz)
            .filter(|&r| self.regions[r].1.chunk(rx, rz).is_some());
        let r = match stored {
            Some(r) => r,
            None => {
                let Some(column) = self.column(cx, cz)? else {
                    return Ok(());
                };
                let r = self.region(cx, cz).unwrap_or_else(|| {
                    let name = format!("r.{}.{}.mca", cx >> 5, cz >> 5);
                    let path = self.dir.join("region").join(name);
                    self.regions.push((path, Region::default()));
                    self.regions.len() - 1
                });
                let nbt = column.to_nbt(cx, cz);
                let chunk = Chunk { timestamp: 0, nbt };
                self.regions[r].1.set_chunk(rx, rz, Some(chunk));
                self.generated.chunks.get_mut().remove(&(cx, cz));
                r
            }
        };
        let region = &mut self.regions[r].1;
        let Some(chunk) = region.chunk(rx, rz) else {
            return Ok(());
        };
        let timestamp = chunk.timestamp;
        let mut nbt =
            Nbt::read(&mut Reader::new(&chunk.nbt)).map_err(|e| bad(format!("chunk: {e:?}")))?;
        let Some(Tag::Compound(level)) = get_mut(&mut nbt.root, "Level") else {
            return Err(bad("chunk: no Level compound".into()));
        };
        if let Some(Tag::List(sections)) = get_mut(level, "Sections") {
            clear(sections, [x & 15, y, z & 15]);
        }
        if let Some(Tag::List(tiles)) = get_mut(level, "TileEntities") {
            let at = |c: &Compound| {
                [("x", x), ("y", y), ("z", z)]
                    .iter()
                    .all(|&(k, v)| matches!(get(c, k), Some(Tag::Int(n)) if *n == v))
            };
            tiles.retain(|t| !matches!(t, Tag::Compound(c) if at(c)));
        }
        let mut raw = Vec::new();
        nbt.write(&mut raw);
        region.set_chunk(
            rx,
            rz,
            Some(Chunk {
                timestamp,
                nbt: raw,
            }),
        );
        Ok(())
    }

    pub(super) fn top_block(&self, x: i32, z: i32) -> Option<i32> {
        self.column(x >> 4, z >> 4)
            .ok()
            .flatten()?
            .top_block((x & 15) as usize, (z & 15) as usize)
    }
}

fn is_y(c: &Compound, sy: i32) -> bool {
    matches!(get(c, "Y"), Some(Tag::Byte(v)) if i32::from(*v) == sy)
}

/// The section compound of `Y` = `sy`.
fn section(sections: &[Tag], sy: i32) -> Option<&Compound> {
    sections.iter().find_map(|s| match s {
        Tag::Compound(c) if is_y(c, sy) => Some(c),
        _ => None,
    })
}

/// The `Blocks` byte or a light nibble (`key`) at chunk-local `p`; `None` in a missing section.
fn value(sections: &[Tag], key: &str, [x, y, z]: [i32; 3]) -> Option<u8> {
    let i = (y & 15) << 8 | z << 4 | x;
    match get(section(sections, y >> 4)?, key)? {
        Tag::ByteArray(b) if key == "Blocks" => b.get(i as usize).map(|&v| v as u8),
        Tag::ByteArray(b) => b
            .get(i as usize >> 1)
            .map(|&v| (v as u8) >> ((i & 1) * 4) & 15),
        _ => None,
    }
}

/// Air at chunk-local `p`: id, meta and add 0, then `World.checkLight` for its own cell: sky light
/// 15 under open sky, else one less than the brightest neighbour, for both sky and block light.
// shortcut: one cell only, neighbours in other chunks are not read and the light does not spread
// further; port `World.checkLightFor` when the server changes more than single blocks.
fn clear(sections: &mut [Tag], p: [i32; 3]) {
    let [x, y, z] = p;
    let open = (y + 1..256).all(|yy| value(sections, "Blocks", [x, yy, z]).unwrap_or(0) == 0);
    let near = |key: &str, missing: u8| {
        [
            [1, 0, 0],
            [-1, 0, 0],
            [0, 1, 0],
            [0, -1, 0],
            [0, 0, 1],
            [0, 0, -1],
        ]
        .iter()
        .map(|d| [x + d[0], y + d[1], z + d[2]])
        .filter(|q| (0..16).contains(&q[0]) && (0..16).contains(&q[2]) && (0..256).contains(&q[1]))
        .map(|q| value(sections, key, q).unwrap_or(missing))
        .max()
        .unwrap_or(0)
        .saturating_sub(1)
    };
    let sky = if open { 15 } else { near("SkyLight", 15) };
    let block = near("BlockLight", 0);
    let i = ((y & 15) << 8 | z << 4 | x) as usize;
    let shift = (i & 1) * 4;
    for s in sections.iter_mut() {
        let Tag::Compound(s) = s else { continue };
        if !is_y(s, y >> 4) {
            continue;
        }
        for (key, tag) in s.iter_mut() {
            let Tag::ByteArray(b) = tag else { continue };
            let v = match key.as_str() {
                "Blocks" if b.len() == 4096 => {
                    b[i] = 0;
                    continue;
                }
                "Data" | "Add" => 0,
                "SkyLight" => sky,
                "BlockLight" => block,
                _ => continue,
            };
            if let Some(byte) = b.get_mut(i >> 1) {
                *byte = ((*byte as u8) & !(15 << shift) | v << shift) as i8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chunk::Chunk;

    fn section(y: i8) -> Tag {
        let mut blocks = vec![0i8; 4096];
        let mut data = vec![0i8; 2048];
        let mut add = vec![0i8; 2048];
        // (1, 2, 3): id 0x1A5 meta 7 (odd index: high nibbles); (0, 15, 0): stone.
        let i = 2 << 8 | 3 << 4 | 1;
        blocks[i] = 0xA5u8 as i8;
        data[i >> 1] = 0x70;
        add[i >> 1] = 0x10;
        blocks[15 << 8] = 1;
        let light = |v: u8| Tag::ByteArray(vec![v as i8; 2048]);
        Tag::Compound(vec![
            ("Y".into(), Tag::Byte(y)),
            ("Blocks".into(), Tag::ByteArray(blocks)),
            ("Data".into(), Tag::ByteArray(data)),
            ("Add".into(), Tag::ByteArray(add)),
            ("BlockLight".into(), light(0x21)),
            ("SkyLight".into(), light(0xf3)),
        ])
    }

    #[test]
    fn anvil_chunk_decodes_on_the_client_path() {
        let empty = Tag::Compound(vec![
            ("Y".into(), Tag::Byte(0)),
            ("Blocks".into(), Tag::ByteArray(vec![0; 4096])),
            ("Data".into(), Tag::ByteArray(vec![0; 2048])),
            ("BlockLight".into(), Tag::ByteArray(vec![0; 2048])),
            ("SkyLight".into(), Tag::ByteArray(vec![0; 2048])),
        ]);
        let level = vec![
            ("Sections".into(), Tag::List(vec![section(4), empty])),
            ("Biomes".into(), Tag::ByteArray(vec![6; 256])),
        ];
        let nbt = Nbt {
            name: String::new(),
            root: vec![("Level".into(), Tag::Compound(level))],
        };
        let mut raw = Vec::new();
        nbt.write(&mut raw);
        let column = Column::parse(&raw).unwrap();
        let (mask, data) = column.packet_data();
        assert_eq!(mask, 1 << 4, "the all-air section 0 is left out");
        let (chunk, used) = Chunk::decode(0, 0, mask, &data, true, true).unwrap();
        assert_eq!(used, data.len());
        assert_eq!(chunk.block(1, 64 + 2, 3), 0x1A5 << 4 | 7);
        assert_eq!(chunk.block(0, 64 + 15, 0), 1 << 4);
        assert_eq!(chunk.block(1, 2, 3), 0);
        assert_eq!(column.top_block(0, 0), Some(79));
        assert_eq!(column.top_block(5, 5), None);
    }

    #[test]
    fn flat_column_is_bedrock_dirt_grass() {
        let (mask, data) = Column::flat().packet_data();
        let (chunk, _) = Chunk::decode(0, 0, mask, &data, true, true).unwrap();
        let ids: Vec<u16> = (0..5).map(|y| chunk.block(7, y, 9) >> 4).collect();
        assert_eq!(ids, [7, 3, 3, 2, 0]);
        assert_eq!(Column::flat().top_block(15, 15), Some(3));
    }
}

#[cfg(test)]
mod oracle {
    use super::*;

    /// The saved chunks of the vanilla world in `dir`, with their `TerrainPopulated` flag.
    fn vanilla(dir: &str) -> HashMap<(i32, i32), (Column, bool)> {
        let mut out = HashMap::new();
        for e in std::fs::read_dir(format!("{dir}/region")).unwrap() {
            let path = e.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            let p: Vec<i32> = name
                .split('.')
                .skip(1)
                .take(2)
                .map(|v| v.parse().unwrap())
                .collect();
            let region = Region::read(&std::fs::read(&path).unwrap()).unwrap();
            for (rx, rz) in (0..32).flat_map(|a| (0..32).map(move |b| (a, b))) {
                if let Some(c) = region.chunk(rx, rz) {
                    let key = (p[0] * 32 + rx as i32, p[1] * 32 + rz as i32);
                    let nbt = Nbt::read(&mut Reader::new(&c.nbt)).unwrap();
                    let Some(Tag::Compound(level)) = get(&nbt.root, "Level") else {
                        panic!("no Level");
                    };
                    let populated = matches!(get(level, "TerrainPopulated"), Some(Tag::Byte(1)));
                    out.insert(key, (Column::parse(&c.nbt).unwrap(), populated));
                }
            }
        }
        out
    }

    fn state(c: &Column, i: usize) -> u16 {
        c.sections
            .iter()
            .find(|s| usize::from(s.y) == i >> 12)
            .map_or(0, |s| s.blocks[i & 4095])
    }

    fn sky(c: &Column, i: usize) -> u8 {
        c.sections
            .iter()
            .find(|s| usize::from(s.y) == i >> 12)
            .map_or(15, |s| s.sky_light[(i & 4095) >> 1] >> ((i & 1) * 4) & 15)
    }

    fn nbt(path: &std::path::Path) -> Nbt {
        let mut out = Vec::new();
        std::io::Read::read_to_end(
            &mut flate2::read::GzDecoder::new(&std::fs::read(path).unwrap()[..]),
            &mut out,
        )
        .unwrap();
        Nbt::read(&mut Reader::new(&out)).unwrap()
    }

    /// Vanilla's load order: `MinecraftServer.initialWorldChunkLoad` (x, then z, every 16
    /// blocks to 192 around the spawn), then the view square of the player at the position
    /// saved in `playerdata` (`PlayerManager.updatePlayer`, x then z), as after a `/tp`.
    fn replay(dir: &str, gen: &Gen, raw: &mut HashMap<(i32, i32), Raw>) {
        let level = nbt(format!("{dir}/level.dat").as_ref());
        let Some(Tag::Compound(data)) = get(&level.root, "Data") else {
            panic!("level.dat: no Data");
        };
        let int = |k| match get(data, k) {
            Some(Tag::Int(v)) => *v,
            _ => 0,
        };
        let props =
            std::fs::read_to_string(format!("{dir}/../server.properties")).unwrap_or_default();
        let view: i32 = props
            .lines()
            .find_map(|l| l.strip_prefix("view-distance="))
            .map_or(10, |v| v.trim().parse().unwrap());
        let mut area = Area {
            chunks: raw,
            generator: &gen.0,
            temperature: &gen.2,
            immediate: false,
        };
        let (sx, sz) = (int("SpawnX"), int("SpawnZ"));
        assert_eq!(spawn(&mut area, gen), (sx, sz), "spawn search");
        spawn_area(&mut area, gen, [sx, sz]);
        for e in std::fs::read_dir(format!("{dir}/playerdata"))
            .into_iter()
            .flatten()
        {
            let player = nbt(&e.unwrap().path());
            let Some(Tag::List(pos)) = get(&player.root, "Pos") else {
                continue;
            };
            let [Tag::Double(px), _, Tag::Double(pz)] = pos[..] else {
                continue;
            };
            let (cx, cz) = ((px.floor() as i32) >> 4, (pz.floor() as i32) >> 4);
            for x in cx - view..=cx + view {
                for z in cz - view..=cz + view {
                    load(&mut area, gen, x, z);
                }
            }
        }
    }

    /// Compares the finished chunks with a vanilla 1.8.9 world of the same seed and type:
    /// `FC_VANILLA=<world dir> FC_SEED=<seed> FC_TYPE=default|largeBiomes|amplified`
    /// (`FC_STRUCTURES=0` when the world has structures off). Only chunks whose blocks vanilla
    /// finished are compared: the four populations that write into them ran (`TerrainPopulated`
    /// on the chunk and its -x, -z and -xz neighbours), and the eight neighbours are saved.
    /// Run it alone (`server::column::oracle::matches_vanilla -- --exact --ignored`): other
    /// tests of the process populate chunks too and change the biome state that vanilla keeps
    /// from the game start, such as `WorldGenBigTree.heightLimit`.
    #[test]
    #[ignore = "needs a vanilla world"]
    fn matches_vanilla() {
        let (Ok(dir), Ok(seed)) = (std::env::var("FC_VANILLA"), std::env::var("FC_SEED")) else {
            return;
        };
        let world_type = match std::env::var("FC_TYPE").as_deref() {
            Ok("largeBiomes") => WorldType::LargeBiomes,
            Ok("amplified") => WorldType::Amplified,
            _ => WorldType::Default,
        };
        let seed: i64 = seed.parse().unwrap();
        let vanilla = vanilla(&dir);
        let structures = (std::env::var("FC_STRUCTURES").as_deref() != Ok("0"))
            .then(|| RefCell::new(Structures::new(seed, world_type)));
        let temperature = Perlin::new(&mut JavaRandom::new(1234), 1);
        let gen = (
            Generator::new(seed, world_type),
            seed,
            temperature,
            structures,
        );
        let mut raw = HashMap::new();
        replay(&dir, &gen, &mut raw);
        let (mut same, mut all, mut lit) = (0u64, 0u64, 0u64);
        let mut keys: Vec<_> = vanilla.keys().copied().collect();
        keys.sort_unstable();
        for (x, z) in keys {
            let done = |dx: i32, dz: i32| vanilla.get(&(x + dx, z + dz)).is_some_and(|v| v.1);
            let saved =
                (-1..=1).all(|dx| (-1..=1).all(|dz| vanilla.contains_key(&(x + dx, z + dz))));
            if saved && done(0, 0) && done(-1, 0) && done(0, -1) && done(-1, -1) {
                let ours = finish(&mut raw, &gen, x, z);
                let theirs = &vanilla[&(x, z)].0;
                all += 65536;
                let diff: Vec<usize> = (0..65536)
                    .filter(|&i| state(&ours, i) != state(theirs, i))
                    .collect();
                same += 65536 - diff.len() as u64;
                lit += (0..65536)
                    .filter(|&i| sky(&ours, i) == sky(theirs, i))
                    .count() as u64;
                if let Some(&i) = diff.first() {
                    let (y, z0, x0) = (i >> 8, (i >> 4) & 15, i & 15);
                    println!(
                        "chunk ({x},{z}) {} differ; first at ({},{y},{}) ours {:#x} vanilla {:#x}",
                        diff.len(),
                        x * 16 + x0 as i32,
                        z * 16 + z0 as i32,
                        state(&ours, i),
                        state(theirs, i)
                    );
                }
            }
        }
        let rate = same as f64 / all.max(1) as f64;
        let light = lit as f64 / all.max(1) as f64;
        println!("same {same} of {all} ({:.4}%)", rate * 100.0);
        println!("same sky light {lit} of {all} ({:.4}%)", light * 100.0);
        assert!(rate > 0.99999, "{rate}");
        assert!(light > 0.999, "sky light {light}");
    }
}
