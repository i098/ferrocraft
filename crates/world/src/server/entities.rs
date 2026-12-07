//! The entities of the integrated server: the mobs of the stored chunks
//! (`AnvilChunkLoader.readChunkEntity`) and the items that broken blocks drop
//! (`Block.dropBlockAsItem`). `EntityTracker` sends each one to the clients in its range.
//!
//! shortcut: mobs do not tick (no AI), items only fall and are not saved, and only
//! mobs with a 1.8.9 network type id load; port `WorldServer.updateEntities` next.

use ferrocraft_protocol::{
    codec::{ItemStack, MetaEntry, MetaValue, Metadata, VarInt},
    nbt::{Compound, Nbt, Tag},
    play::clientbound as cb,
    Reader, Wire,
};

use super::column::get;
use super::players::{angle, fixed};
use super::World;
use crate::entities::mob_id;
use crate::inventory::{items::id_by_key, Inventory};

pub(super) struct Entity {
    pub(super) eid: i32,
    kind: Kind,
    pub(super) pos: [f64; 3],
    motion: [f64; 3],
    /// Yaw and pitch.
    look: (f32, f32),
    /// `EntityItem.delayBeforeCanPickup`: ticks until a player can take the item; 32767 never.
    pickup_delay: i16,
}

enum Kind {
    Mob(u8, Vec<MetaEntry>),
    Item(ItemStack),
}

impl Entity {
    /// The chunk that holds the entity; a client sees it only while it has that chunk.
    pub(super) fn chunk(&self) -> (i32, i32) {
        (
            (self.pos[0].floor() as i32) >> 4,
            (self.pos[2].floor() as i32) >> 4,
        )
    }

    /// `EntityTrackerEntry.isVisibleTo`: the tracking range of `EntityTracker.trackEntity`
    /// (80 for mobs, 64 for items), capped at `view * 16 - 16`, on x and z.
    pub(super) fn visible_to(&self, pos: [f64; 3], view: i32) -> bool {
        let range = match self.kind {
            Kind::Mob(..) => 80.0,
            Kind::Item(_) => 64.0,
        };
        let range = f64::min(range, f64::from(view * 16 - 16));
        (pos[0] - self.pos[0]).abs() <= range && (pos[2] - self.pos[2]).abs() <= range
    }

    /// `S18PacketEntityTeleport` to the current place.
    fn teleport(&self) -> cb::Packet {
        let [x, y, z] = fixed(self.pos);
        cb::Packet::from(cb::EntityTeleport {
            entity_id: VarInt(self.eid),
            x,
            y,
            z,
            yaw: angle(self.look.0),
            pitch: angle(self.look.1),
            on_ground: self.motion[1] == 0.0,
        })
    }

    /// `EntityList.createEntityFromNBT` for a mob or an item; `None` for other entities.
    fn from_nbt(eid: i32, c: &Compound) -> Option<Self> {
        let Some(Tag::String(name)) = get(c, "id") else {
            return None;
        };
        let kind = match name.as_str() {
            "Item" => Kind::Item(stack(c)?),
            _ => Kind::Mob(mob_id(name)?, mob_meta(c, name)),
        };
        let doubles = |key| match get(c, key) {
            Some(Tag::List(l)) => l
                .iter()
                .map(|t| match t {
                    Tag::Double(v) => Some(*v),
                    Tag::Float(v) => Some(f64::from(*v)),
                    _ => None,
                })
                .collect::<Option<Vec<_>>>(),
            _ => None,
        };
        let pos = doubles("Pos")?;
        let look = doubles("Rotation").unwrap_or_default();
        Some(Self {
            eid,
            kind,
            pos: [pos[0], pos[1], pos[2]],
            motion: [0.0; 3],
            look: (
                look.first().copied().unwrap_or(0.0) as f32,
                look.get(1).copied().unwrap_or(0.0) as f32,
            ),
            pickup_delay: match get(c, "PickupDelay") {
                Some(Tag::Short(d)) => *d,
                _ => 0,
            },
        })
    }

    /// `EntityPlayer.collideWithPlayer` reach: the player box (0.6 by 1.8 at `p`) grown by
    /// 1.0, 0.5 and 1.0 meets the 0.25 item box (`AxisAlignedBB.intersectsWith` is strict).
    pub(super) fn ready_near(&self, [px, py, pz]: [f64; 3]) -> bool {
        let [x, y, z] = self.pos;
        matches!(&self.kind, Kind::Item(s) if s.count > 0)
            && self.pickup_delay == 0
            && (x - px).abs() < 1.425
            && (z - pz).abs() < 1.425
            && y + 0.25 > py - 0.5
            && y < py + 2.3
    }

    /// `EntityItem.onCollideWithPlayer`: moves what fits of the stack into `inv`. True when the
    /// player took some; an emptied item goes at the next entity tick.
    pub(super) fn give(&mut self, inv: &mut Inventory) -> bool {
        let Kind::Item(stack) = &mut self.kind else {
            return false;
        };
        let left = inv.add_to_inventory(stack.clone());
        let took = left < stack.count;
        stack.count = left;
        took
    }
}

/// `EntityItem.readEntityFromNBT`: the `Item` stack, with an id key or a number id.
fn stack(c: &Compound) -> Option<ItemStack> {
    let Some(Tag::Compound(item)) = get(c, "Item") else {
        return None;
    };
    let id = match get(item, "id")? {
        Tag::String(key) => id_by_key(key.strip_prefix("minecraft:").unwrap_or(key))?,
        Tag::Short(id) => *id,
        _ => return None,
    };
    let count = match get(item, "Count") {
        Some(Tag::Byte(n)) => *n,
        _ => 1,
    };
    let damage = match get(item, "Damage") {
        Some(Tag::Short(d)) => *d,
        _ => 0,
    };
    Some(ItemStack {
        id,
        count,
        damage,
        nbt: None,
    })
}

/// The `DataWatcher` values of a saved mob that change how it looks.
fn mob_meta(c: &Compound, name: &str) -> Vec<MetaEntry> {
    let byte = |key| match get(c, key) {
        Some(Tag::Byte(b)) => *b,
        _ => 0,
    };
    let health = match (get(c, "HealF"), get(c, "Health")) {
        (Some(Tag::Float(h)), _) => *h,
        (_, Some(Tag::Short(h))) => f32::from(*h),
        _ => 10.0,
    };
    let mut meta = vec![
        MetaEntry {
            index: 0,
            value: MetaValue::Byte(0),
        },
        MetaEntry {
            index: 1,
            value: MetaValue::Short(300),
        },
        MetaEntry {
            index: 6,
            value: MetaValue::Float(health),
        },
    ];
    // `EntityAgeable`: a child has a negative age.
    if matches!(get(c, "Age"), Some(Tag::Int(a)) if *a < 0) {
        meta.push(MetaEntry {
            index: 12,
            value: MetaValue::Byte(-1),
        });
    }
    // `EntityPig` saddle, `EntitySheep` fleece colour and sheared flag, `EntityBat` hanging.
    let flag = match name {
        "Pig" => Some(byte("Saddle")),
        "Sheep" => Some(byte("Color") & 15 | (byte("Sheared") & 1) << 4),
        "Bat" => Some(byte("BatFlags")),
        _ => None,
    };
    if let Some(b) = flag {
        meta.push(MetaEntry {
            index: 16,
            value: MetaValue::Byte(b),
        });
    }
    meta
}

impl Entity {
    /// `EntityTrackerEntry.createSpawnPacket`, then its metadata.
    pub(super) fn spawn(&self) -> Vec<cb::Packet> {
        let [x, y, z] = fixed(self.pos);
        let (yaw, pitch) = (angle(self.look.0), angle(self.look.1));
        match &self.kind {
            Kind::Mob(kind, meta) => vec![cb::Packet::from(cb::SpawnMob {
                entity_id: VarInt(self.eid),
                kind: *kind,
                x,
                y,
                z,
                yaw,
                pitch,
                head_pitch: yaw,
                velocity_x: 0,
                velocity_y: 0,
                velocity_z: 0,
                metadata: Metadata(meta.clone()),
            })],
            Kind::Item(stack) => vec![
                cb::Packet::from(cb::SpawnObject {
                    entity_id: VarInt(self.eid),
                    kind: 2,
                    x,
                    y,
                    z,
                    pitch,
                    yaw,
                    data: 1,
                    // `S0EPacketSpawnObject` clamps the motion to 3.9 and sends it in 1/8000.
                    velocity: Some(self.motion.map(|m| (m.clamp(-3.9, 3.9) * 8000.0) as i16)),
                }),
                cb::Packet::from(cb::EntityMetadata {
                    entity_id: VarInt(self.eid),
                    metadata: Metadata(vec![MetaEntry {
                        index: 10,
                        value: MetaValue::Slot(Some(stack.clone())),
                    }]),
                }),
            ],
        }
    }
}

/// `readChunkEntity` for one stored chunk: its mobs and items, with entity ids from `next_id`.
pub(super) fn load(nbt: &[u8], next_id: &mut i32) -> Vec<Entity> {
    let Ok(nbt) = Nbt::read(&mut Reader::new(nbt)) else {
        return Vec::new();
    };
    let Some(Tag::Compound(level)) = get(&nbt.root, "Level") else {
        return Vec::new();
    };
    let Some(Tag::List(list)) = get(level, "Entities") else {
        return Vec::new();
    };
    list.iter()
        .filter_map(|t| match t {
            Tag::Compound(c) => {
                let e = Entity::from_nbt(*next_id, c)?;
                *next_id += 1;
                Some(e)
            }
            _ => None,
        })
        .collect()
}

/// `Block.getItemDropped` and `damageDropped` for a block state (`id << 4 | meta`).
/// shortcut: one item, no Fortune or random counts, and a block that needs a tool drops nothing
/// (the server does not know the held item yet).
fn dropped(state: u16) -> Option<(i16, i16)> {
    let (id, meta) = (state >> 4, (state & 15) as i16);
    if crate::dig::requires_tool(id) {
        return None;
    }
    Some(match id {
        0 | 18 | 20 | 30 | 31 | 32 | 51 | 59 | 78 | 79 | 90 | 95 | 102 | 106 | 160 | 161 => {
            return None
        }
        2 | 60 | 110 => (3, 0),
        3 if meta == 2 => (3, 0),
        5 | 6 | 3 | 35 | 159 | 171 | 38 | 175 => (id as i16, meta),
        17 | 162 => (id as i16, meta & 3),
        _ => (id as i16, 0),
    })
}

impl World {
    /// `Block.dropBlockAsItem` for the block state that a player broke at `p`:
    /// `Block.spawnAsEntity` with the random offset and `EntityItem` motion of vanilla.
    pub(super) fn drop_block(&mut self, state: u16, [x, y, z]: [i32; 3]) {
        let Some((id, damage)) = dropped(state) else {
            return;
        };
        let r = &mut self.rand;
        let mut offset = |c: i32| f64::from(c) + f64::from(r.next_float()) * 0.7 + 0.15;
        let pos = [offset(x), offset(y), offset(z)];
        let mut motion = || f64::from(r.next_float()) * 0.2 - 0.1;
        let motion = [motion(), 0.2, motion()];
        let look = (r.next_float() * 360.0, 0.0);
        let eid = self.next_id;
        self.next_id += 1;
        let stack = ItemStack {
            id,
            count: 1,
            damage,
            nbt: None,
        };
        self.entities.push(Entity {
            eid,
            kind: Kind::Item(stack),
            pos,
            motion,
            look,
            // `Block.spawnAsEntity`: `setDefaultPickupDelay`.
            pickup_delay: 10,
        });
    }

    /// The start of `EntityItem.onUpdate`: items that players emptied go, and the pickup delay
    /// counts down.
    fn age_items(&mut self) {
        self.entities
            .retain(|e| !matches!(&e.kind, Kind::Item(s) if s.count <= 0));
        for e in &mut self.entities {
            if e.pickup_delay > 0 && e.pickup_delay != 32767 {
                e.pickup_delay -= 1;
            }
        }
    }

    /// `EntityItem.onUpdate`: gravity 0.04, air drag 0.98 and ground friction 0.588; an item
    /// stops on the top of a block and at a wall. Returns the teleport of each item that moved.
    /// shortcut: the item is a point, not a 0.25 box, and a block of hardness 0 (grass plants,
    /// flowers, torches) does not stop it.
    pub(super) fn tick_entities(&mut self) -> Vec<(i32, cb::Packet)> {
        self.age_items();
        let mut moved = Vec::new();
        for i in 0..self.entities.len() {
            let e = &self.entities[i];
            if !matches!(e.kind, Kind::Item(_)) || e.motion == [0.0; 3] {
                continue;
            }
            let [mut x, mut y, mut z] = e.pos;
            let [mut mx, mut my, mut mz] = e.motion;
            my -= 0.04;
            let solid = |w: &World, p: [f64; 3]| {
                let id = w.block_state(p.map(|c| c.floor() as i32)).unwrap_or(0) >> 4;
                id != 0 && crate::dig::hardness(id) != 0.0
            };
            if solid(self, [x + mx, y, z]) {
                mx = 0.0;
            }
            x += mx;
            if solid(self, [x, y, z + mz]) {
                mz = 0.0;
            }
            z += mz;
            let below = [x.floor() as i32, (y + my).floor() as i32, z.floor() as i32];
            let ground = my < 0.0 && solid(self, [x, y + my, z]);
            if ground {
                y = f64::from(below[1] + 1);
                my = 0.0;
            } else {
                y += my;
                my *= 0.98;
            }
            let f = if ground { 0.588 * 0.98 } else { 0.98 };
            (mx, mz) = (mx * f, mz * f);
            if ground && mx.abs() < 0.003 && mz.abs() < 0.003 {
                (mx, mz) = (0.0, 0.0);
            }
            let e = &mut self.entities[i];
            e.pos = [x, y, z];
            e.motion = [mx, my, mz];
            moved.push((e.eid, e.teleport()));
        }
        moved
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_pig_and_item_load_with_their_place() {
        let pig: Compound = vec![
            ("id".into(), Tag::String("Pig".into())),
            (
                "Pos".into(),
                Tag::List(vec![
                    Tag::Double(-3.5),
                    Tag::Double(70.0),
                    Tag::Double(17.25),
                ]),
            ),
            (
                "Rotation".into(),
                Tag::List(vec![Tag::Float(90.0), Tag::Float(0.0)]),
            ),
            ("Saddle".into(), Tag::Byte(1)),
            ("Age".into(), Tag::Int(-200)),
        ];
        let painting: Compound = vec![("id".into(), Tag::String("Painting".into()))];
        let bow: Compound = vec![
            ("id".into(), Tag::String("Item".into())),
            ("Pos".into(), Tag::List(vec![Tag::Double(0.5); 3])),
            (
                "Item".into(),
                Tag::Compound(vec![
                    ("id".into(), Tag::String("minecraft:bow".into())),
                    ("Count".into(), Tag::Byte(1)),
                    ("Damage".into(), Tag::Short(3)),
                ]),
            ),
        ];
        let level = vec![(
            "Entities".into(),
            Tag::List(vec![
                Tag::Compound(painting),
                Tag::Compound(pig),
                Tag::Compound(bow),
            ]),
        )];
        let mut raw = Vec::new();
        Nbt {
            name: String::new(),
            root: vec![("Level".into(), Tag::Compound(level))],
        }
        .write(&mut raw);
        let mut next = 7;
        let e = load(&raw, &mut next);
        assert_eq!(
            (e.len(), next),
            (2, 9),
            "the pig and the item load, and each takes one id"
        );
        let Kind::Item(stack) = &e[1].kind else {
            panic!("not an item")
        };
        assert_eq!((stack.id, stack.damage), (261, 3));
        assert_eq!((e[0].eid, e[0].chunk()), (7, (-1, 1)));
        let Kind::Mob(kind, meta) = &e[0].kind else {
            panic!("not a mob")
        };
        assert_eq!(*kind, 90);
        assert!(meta.contains(&MetaEntry {
            index: 16,
            value: MetaValue::Byte(1)
        }));
        assert!(meta.contains(&MetaEntry {
            index: 12,
            value: MetaValue::Byte(-1)
        }));
    }

    #[test]
    fn drops_follow_get_item_dropped() {
        assert_eq!(dropped(2 << 4), Some((3, 0)), "grass drops dirt");
        assert_eq!(dropped(3 << 4 | 2), Some((3, 0)), "podzol drops dirt");
        assert_eq!(
            dropped(35 << 4 | 14),
            Some((35, 14)),
            "wool keeps its colour"
        );
        assert_eq!(
            dropped(17 << 4 | 5),
            Some((17, 1)),
            "a log drops without its axis"
        );
        assert_eq!(dropped(31 << 4 | 1), None, "tall grass drops nothing");
        assert_eq!(dropped(1 << 4), None, "stone needs a pickaxe");
    }
}
