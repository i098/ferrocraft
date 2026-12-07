//! Test world shared by the structure tests. It matches `FakeWorld` of the Java harness that
//! printed the vanilla 1.8.9 values: the same terrain, block hash and tile dump.

use std::collections::{BTreeMap, HashMap};

use ferrocraft_protocol::nbt::{Compound, Tag};

use super::Blocks;

/// Fixed terrain: stone with a grass (or sand under water) top at 60..=67, water up to 66 on
/// every 7th 8x8 diagonal band, bedrock at 0.
pub(super) fn terrain(x: i32, y: i32, z: i32) -> u16 {
    let h = 60 + ((x * 3 + z * 5) & 7);
    let wet = ((x >> 3) + (z >> 3)).rem_euclid(7) == 0;
    if y <= 0 {
        7 << 4
    } else if y < h {
        1 << 4
    } else if y == h {
        if wet {
            12 << 4
        } else {
            2 << 4
        }
    } else if wet && y <= 66 {
        9 << 4
    } else {
        0
    }
}

#[derive(Default)]
pub(super) struct FakeWorld {
    pub set: HashMap<[i32; 3], u16>,
    pub tiles: HashMap<[i32; 3], Compound>,
    pub spawned: Vec<Compound>,
}

impl Blocks for FakeWorld {
    fn get(&self, p: [i32; 3]) -> u16 {
        if !(0..256).contains(&p[1]) {
            return 0;
        }
        self.set
            .get(&p)
            .copied()
            .unwrap_or_else(|| terrain(p[0], p[1], p[2]))
    }

    fn set(&mut self, p: [i32; 3], state: u16) {
        if (0..256).contains(&p[1]) {
            self.set.insert(p, state);
            self.tiles.remove(&p);
        }
    }

    fn set_tile(&mut self, p: [i32; 3], tile: Compound) {
        self.tiles.insert(p, tile);
    }

    fn spawn(&mut self, entity: Compound) {
        self.spawned.push(entity);
    }
}

fn get<'a>(c: &'a Compound, k: &str) -> Option<&'a Tag> {
    c.iter().find(|(n, _)| n == k).map(|(_, t)| t)
}

fn int(t: Option<&Tag>) -> i64 {
    match t {
        Some(Tag::Byte(v)) => i64::from(*v),
        Some(Tag::Short(v)) => i64::from(*v),
        Some(Tag::Int(v)) => i64::from(*v),
        _ => 0,
    }
}

impl FakeWorld {
    /// `FakeWorld.blockHash`: FNV-1a 64 over (x, y, z, state) of every set block by position.
    pub fn block_hash(&self) -> u64 {
        let sorted: BTreeMap<_, _> = self.set.iter().collect();
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        for (p, &s) in sorted {
            for v in [p[0], p[1], p[2], i32::from(s)] {
                h = (h ^ u64::from(v as u32)).wrapping_mul(0x100_0000_01b3);
            }
        }
        h
    }

    /// `FakeWorld.tileDump`, without the Java class name: `x,y,z: slot=id:meta*count[ench:lvl];`.
    pub fn tile_dump(&self) -> String {
        let sorted: BTreeMap<_, _> = self.tiles.iter().collect();
        let mut s = String::new();
        for (p, t) in sorted {
            s += &format!("{},{},{}:", p[0], p[1], p[2]);
            if let Some(Tag::List(items)) = get(t, "Items") {
                let mut items: Vec<&Compound> = items
                    .iter()
                    .filter_map(|i| match i {
                        Tag::Compound(c) => Some(c),
                        _ => None,
                    })
                    .collect();
                items.sort_by_key(|c| int(get(c, "Slot")));
                for c in items {
                    s += &format!(
                        " {}={}:{}*{}",
                        int(get(c, "Slot")),
                        int(get(c, "id")),
                        int(get(c, "Damage")),
                        int(get(c, "Count"))
                    );
                    if let Some(Tag::Compound(tag)) = get(c, "tag") {
                        for k in ["ench", "StoredEnchantments"] {
                            if let Some(Tag::List(l)) = get(tag, k) {
                                for e in l {
                                    if let Tag::Compound(e) = e {
                                        s += &format!(
                                            "[{}:{}]",
                                            int(get(e, "id")),
                                            int(get(e, "lvl"))
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
            }
            s += ";";
        }
        s
    }
}
