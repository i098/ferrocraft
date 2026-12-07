//! `WorldGenDungeons`.
mod loot;
#[cfg(test)]
mod tests;

use ferrocraft_protocol::nbt::{Compound, Tag};

use super::{area::Area, block};
use crate::server::JavaRandom;

const COBBLESTONE: u16 = 4 << 4;
const MOSSY_COBBLESTONE: u16 = 48 << 4;
const SPAWNER: u16 = 52 << 4;
const CHEST_ID: u16 = 54;

/// `WorldGenDungeons.SPAWNERTYPES`.
const MOBS: [&str; 4] = ["Skeleton", "Zombie", "Zombie", "Spider"];

/// `WorldGenDungeons.generate`: a cobblestone room with 1 to 5 wall openings, up to two loot
/// chests and a mob spawner at `p`.
pub(super) fn dungeon(a: &mut Area, r: &mut JavaRandom, p: [i32; 3]) -> bool {
    let rx = r.next_int(2) + 2;
    let rz = r.next_int(2) + 2;
    if !openings(a, p, rx, rz).is_some_and(|n| (1..=5).contains(&n)) {
        return false;
    }
    walls(a, r, p, rx, rz);
    for _ in 0..2 {
        chest(a, r, p, rx, rz);
    }
    a.put(p, SPAWNER);
    let mob = MOBS[r.next_int(4) as usize];
    a.tile(p, spawner(p, mob));
    true
}

fn solid(a: &Area, p: [i32; 3]) -> bool {
    block::material(a.block(p)).is_solid()
}

/// The air openings in the walls at floor level, or `None` when the floor or ceiling is not
/// solid.
fn openings(a: &Area, p: [i32; 3], rx: i32, rz: i32) -> Option<i32> {
    let mut n = 0;
    for x in -rx - 1..=rx + 1 {
        for y in -1..=4 {
            for z in -rz - 1..=rz + 1 {
                let q = [p[0] + x, p[1] + y, p[2] + z];
                if (y == -1 || y == 4) && !solid(a, q) {
                    return None;
                }
                let wall = x.abs() == rx + 1 || z.abs() == rz + 1;
                if wall && y == 0 && a.air(q) && a.air([q[0], q[1] + 1, q[2]]) {
                    n += 1;
                }
            }
        }
    }
    Some(n)
}

/// Clears the room and builds its cobblestone shell, the floor mossy at a 3 in 4 chance.
fn walls(a: &mut Area, r: &mut JavaRandom, p: [i32; 3], rx: i32, rz: i32) {
    for x in -rx - 1..=rx + 1 {
        for y in (-1..=3).rev() {
            for z in -rz - 1..=rz + 1 {
                let q = [p[0] + x, p[1] + y, p[2] + z];
                let shell = x.abs() == rx + 1 || y == -1 || z.abs() == rz + 1;
                wall(a, r, q, shell, y == -1);
            }
        }
    }
}

/// One block of `walls`: air inside (a chest stays), air in the shell above an open block,
/// else cobblestone over solid blocks.
fn wall(a: &mut Area, r: &mut JavaRandom, q: [i32; 3], shell: bool, floor: bool) {
    let here = a.block(q);
    if !shell {
        if block::id(here) != CHEST_ID {
            a.put(q, 0);
        }
    } else if q[1] >= 0 && !solid(a, [q[0], q[1] - 1, q[2]]) {
        a.put(q, 0);
    } else if block::material(here).is_solid() && block::id(here) != CHEST_ID {
        let mossy = floor && r.next_int(4) != 0;
        a.put(
            q,
            if mossy {
                MOSSY_COBBLESTONE
            } else {
                COBBLESTONE
            },
        );
    }
}

/// `EnumFacing.HORIZONTALS` order (north, east, south, west) as offsets with the chest meta
/// that faces each way.
const HORIZONTALS: [([i32; 2], u16); 4] = [([0, -1], 2), ([1, 0], 5), ([0, 1], 3), ([-1, 0], 4)];

fn side(p: [i32; 3], d: usize) -> [i32; 3] {
    let [dx, dz] = HORIZONTALS[d].0;
    [p[0] + dx, p[1], p[2] + dz]
}

/// Three tries for a chest on an air cell of the floor with exactly one solid side.
fn chest(a: &mut Area, r: &mut JavaRandom, p: [i32; 3], rx: i32, rz: i32) {
    for _ in 0..3 {
        let x = p[0] + r.next_int(rx * 2 + 1) - rx;
        let z = p[2] + r.next_int(rz * 2 + 1) - rz;
        let q = [x, p[1], z];
        if a.air(q) && (0..4).filter(|&d| solid(a, side(q, d))).count() == 1 {
            a.put(q, CHEST_ID << 4 | facing(a, q));
            let items = loot::fill(r);
            a.tile(q, chest_nbt(q, items));
            return;
        }
    }
}

/// `BlockChest.checkForSurroundingChests` on the default (north) state: the chest meta.
fn facing(a: &Area, q: [i32; 3]) -> u16 {
    let full = |d: usize| block::opaque_cube(a.block(side(q, d)));
    let mut only = None;
    for d in 0..4 {
        if block::id(a.block(side(q, d))) == CHEST_ID {
            return 2;
        }
        if full(d) {
            if only.is_some() {
                only = None;
                break;
            }
            only = Some(d);
        }
    }
    if let Some(d) = only {
        return HORIZONTALS[(d + 2) % 4].1;
    }
    let mut d = 0;
    if full(d) {
        d = (d + 2) % 4;
    }
    if full(d) {
        d = (d + 1) % 4;
    }
    if full(d) {
        d = (d + 2) % 4;
    }
    HORIZONTALS[d].1
}

/// `TileEntity.writeToNBT`: the id and position every tile entity starts with.
fn tile_base(id: &str, p: [i32; 3]) -> Compound {
    vec![
        ("id".into(), Tag::String(id.into())),
        ("x".into(), Tag::Int(p[0])),
        ("y".into(), Tag::Int(p[1])),
        ("z".into(), Tag::Int(p[2])),
    ]
}

/// `TileEntityChest.writeToNBT` with the generated `Items` (already `Slot`-tagged).
fn chest_nbt(p: [i32; 3], items: Vec<Tag>) -> Compound {
    let mut c = tile_base("Chest", p);
    c.push(("Lock".into(), Tag::String(String::new())));
    c.push(("Items".into(), Tag::List(items)));
    c
}

/// `TileEntityMobSpawner.writeToNBT` of a fresh `MobSpawnerBaseLogic` set to `mob`.
fn spawner(p: [i32; 3], mob: &str) -> Compound {
    let mut c = tile_base("MobSpawner", p);
    c.push(("EntityId".into(), Tag::String(mob.into())));
    for (k, v) in [
        ("Delay", 20),
        ("MinSpawnDelay", 200),
        ("MaxSpawnDelay", 800),
        ("SpawnCount", 4),
        ("MaxNearbyEntities", 6),
        ("RequiredPlayerRange", 16),
        ("SpawnRange", 4),
    ] {
        c.push((k.into(), Tag::Short(v)));
    }
    c
}
