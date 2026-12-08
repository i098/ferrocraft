//! Entity packets as [`EntityEvent`] values, and the combat packets a client sends.

use crate::{send, Session};
use ferrocraft_protocol::codec::{MetaEntry, MetaValue, Metadata, Slot, VarInt};
use ferrocraft_protocol::nbt::{Compound, Nbt, Tag};
use ferrocraft_protocol::play::clientbound as cb;
use ferrocraft_protocol::play::{serverbound as sb, PlayerListAction, UseAction};
use std::io;
use world::entities::{EntityEvent, FireworkExplosion, ItemRef, SizeMeta};
use world::vehicle::VehicleMeta;

/// `SkullOwner.Id` of a skull item, the dashed UUID of its profile.
fn skull_owner(nbt: &Nbt) -> Option<u128> {
    let Some((_, Tag::Compound(owner))) = nbt.root.iter().find(|(k, _)| k == "SkullOwner") else {
        return None;
    };
    let Some((_, Tag::String(id))) = owner.iter().find(|(k, _)| k == "Id") else {
        return None;
    };
    u128::from_str_radix(&id.replace('-', ""), 16).ok()
}

fn item(slot: &Slot) -> Option<ItemRef> {
    slot.as_ref().map(|s| ItemRef {
        id: s.id,
        damage: s.damage,
        count: s.count.max(0) as u8,
        dye: s.nbt.as_ref().and_then(|n| n.dye()),
        glint: world::inventory::glint(s),
        owner: s.nbt.as_ref().and_then(skull_owner),
    })
}

fn find(meta: &Metadata, index: u8) -> Option<&MetaValue> {
    meta.0
        .iter()
        .find(|e: &&MetaEntry| e.index == index)
        .map(|e| &e.value)
}

fn flags(meta: &Metadata) -> Option<u8> {
    match find(meta, 0) {
        Some(MetaValue::Byte(b)) => Some(*b as u8),
        _ => None,
    }
}

fn name(meta: &Metadata) -> Option<String> {
    match find(meta, 2) {
        Some(MetaValue::String(s)) => Some(s.clone()),
        _ => None,
    }
}

fn health(meta: &Metadata) -> Option<f32> {
    match find(meta, 6) {
        Some(MetaValue::Float(h)) => Some(*h),
        _ => None,
    }
}

fn potion(id: i32, meta: &Metadata) -> Option<EntityEvent> {
    let color = match find(meta, 7) {
        Some(MetaValue::Int(c)) => Some(*c),
        _ => None,
    };
    let ambient = match find(meta, 8) {
        Some(MetaValue::Byte(b)) => Some(*b > 0),
        _ => None,
    };
    (color.is_some() || ambient.is_some()).then_some(EntityEvent::Potion { id, color, ambient })
}

fn stack(meta: &Metadata) -> Option<ItemRef> {
    // An item entity keeps its stack at index 10, an item frame at index 8.
    match find(meta, 10).or_else(|| find(meta, 8)) {
        Some(MetaValue::Slot(s)) => item(s),
        _ => None,
    }
}

/// `Items.fireworks`.
const FIREWORKS: i16 = 401;

/// The `Fireworks.Explosions` of the rocket item at metadata index 8.
fn firework(id: i32, meta: &Metadata) -> Option<EntityEvent> {
    let Some(MetaValue::Slot(Some(s))) = find(meta, 8) else {
        return None;
    };
    if s.id != FIREWORKS {
        return None;
    }
    let explosions = s.nbt.as_ref().map(explosions).unwrap_or_default();
    Some(EntityEvent::Firework { id, explosions })
}

fn get(c: &Compound, key: &str) -> Option<Tag> {
    c.iter().find(|(k, _)| k == key).map(|(_, t)| t.clone())
}

fn explosions(nbt: &Nbt) -> Vec<FireworkExplosion> {
    let Some(Tag::Compound(fireworks)) = get(&nbt.root, "Fireworks") else {
        return Vec::new();
    };
    let Some(Tag::List(list)) = get(&fireworks, "Explosions") else {
        return Vec::new();
    };
    let ints = |c: &Compound, key| match get(c, key) {
        Some(Tag::IntArray(v)) => v,
        _ => Vec::new(),
    };
    let flag = |c: &Compound, key| matches!(get(c, key), Some(Tag::Byte(b)) if b != 0);
    list.iter()
        .filter_map(|t| match t {
            Tag::Compound(c) => Some(FireworkExplosion {
                shape: match get(c, "Type") {
                    Some(Tag::Byte(b)) => b,
                    _ => 0,
                },
                trail: flag(c, "Trail"),
                flicker: flag(c, "Flicker"),
                colors: ints(c, "Colors"),
                fade: ints(c, "FadeColors"),
            }),
            _ => None,
        })
        .collect()
}

fn short(meta: &Metadata, index: u8) -> Option<i16> {
    match find(meta, index) {
        Some(MetaValue::Short(s)) => Some(*s),
        _ => None,
    }
}

fn size_meta(meta: &Metadata) -> SizeMeta {
    let byte = |index| match find(meta, index) {
        Some(MetaValue::Byte(b)) => Some(*b as u8),
        _ => None,
    };
    let int = |index| match find(meta, index) {
        Some(MetaValue::Int(i)) => Some(*i),
        _ => None,
    };
    SizeMeta {
        stand: byte(10),
        pose: [11, 12, 13, 14, 15, 16].map(|index| match find(meta, index) {
            Some(MetaValue::Rotation(x, y, z)) => Some([*x, *y, *z]),
            _ => None,
        }),
        age: byte(12),
        slime: byte(16),
        guardian: match find(meta, 16) {
            Some(MetaValue::Int(i)) => Some(*i),
            _ => None,
        },
        horse: byte(19),
        horse_variant: int(20),
        horse_armor: int(22),
        horse_flags: match find(meta, 16) {
            Some(MetaValue::Int(i)) => Some(*i),
            _ => None,
        },
        always_name: byte(3),
        skeleton: byte(13),
        arrow: byte(16),
        rotation: byte(9),
        arrows: byte(9),
        collar: byte(20),
        health: match find(meta, 18) {
            Some(MetaValue::Float(f)) => Some(*f),
            _ => None,
        },
        cat: byte(18),
        vehicle: vehicle_meta(meta),
        begging: byte(19),
        carried: short(meta, 16),
        screaming: byte(18),
        no_ai: byte(15),
        wither_invul: match find(meta, 20) {
            Some(MetaValue::Int(i)) => Some(*i),
            _ => None,
        },
        powered: byte(17),
        creeper_state: byte(16),
        ignited: byte(18),
    }
}

/// Metadata 17 to 22 of a boat or minecart, and the furnace cart's fuel flag (16).
fn vehicle_meta(meta: &Metadata) -> VehicleMeta {
    let int = |index| match find(meta, index) {
        Some(MetaValue::Int(i)) => Some(*i),
        _ => None,
    };
    let byte = |index| match find(meta, index) {
        Some(MetaValue::Byte(b)) => Some(*b as u8),
        _ => None,
    };
    VehicleMeta {
        hit_timer: int(17),
        hit_direction: int(18),
        damage: match find(meta, 19) {
            Some(MetaValue::Float(f)) => Some(*f),
            _ => None,
        },
        tile: int(20),
        tile_offset: int(21),
        custom_tile: byte(22),
        powered: byte(16),
        cart: None,
    }
}

/// The events of an entity packet; empty for every other packet.
pub(crate) fn events(packet: &cb::Packet) -> Vec<EntityEvent> {
    if let cb::Packet::PlayerListItem(p) = packet {
        return player_list(&p.action);
    }
    let (id, meta) = match packet {
        cb::Packet::SpawnPlayer(p) => (p.entity_id.0, Some(&p.metadata)),
        cb::Packet::SpawnMob(p) => (p.entity_id.0, Some(&p.metadata)),
        cb::Packet::EntityMetadata(p) => (p.entity_id.0, Some(&p.metadata)),
        _ => (0, None),
    };
    spawn_event(packet)
        .or_else(|| motion_event(packet))
        .or_else(|| state_event(packet))
        .into_iter()
        .chain(meta.and_then(|m| potion(id, m)))
        .chain(meta.and_then(|m| firework(id, m)))
        .chain(meta.and_then(|m| banner(id, m)))
        .collect()
}

/// `Items.banner`.
const BANNER: i16 = 425;

/// The banner item an item entity carries at metadata index 10: `BlockEntityTag.Base` (else the
/// damage, as `ItemBanner.getBaseColor`) and `BlockEntityTag.Patterns`.
fn banner(id: i32, meta: &Metadata) -> Option<EntityEvent> {
    let Some(MetaValue::Slot(Some(s))) = find(meta, 10) else {
        return None;
    };
    if s.id != BANNER {
        return None;
    }
    let tag = s
        .nbt
        .as_ref()
        .and_then(|n| match crate::tile::tag(&n.root, "BlockEntityTag") {
            Some(Tag::Compound(c)) => Some(c),
            _ => None,
        });
    let base = tag
        .and_then(|c| crate::tile::int(c, "Base"))
        .unwrap_or(s.damage as i32);
    Some(EntityEvent::Banner {
        id,
        base: (base & 15) as u8,
        layers: tag.map(crate::tile::patterns).unwrap_or_default(),
    })
}

fn spawn_event(packet: &cb::Packet) -> Option<EntityEvent> {
    use cb::Packet as P;
    Some(match packet {
        P::SpawnPlayer(p) => EntityEvent::SpawnPlayer {
            id: p.entity_id.0,
            uuid: p.uuid.0,
            pos: [p.x, p.y, p.z],
            yaw: p.yaw,
            pitch: p.pitch,
            held: p.current_item,
            flags: flags(&p.metadata),
        },
        P::SpawnMob(p) => EntityEvent::SpawnMob {
            id: p.entity_id.0,
            kind: p.kind,
            pos: [p.x, p.y, p.z],
            yaw: p.yaw,
            pitch: p.pitch,
            head_yaw: p.head_pitch,
            vel: [p.velocity_x, p.velocity_y, p.velocity_z],
            flags: flags(&p.metadata),
            name: name(&p.metadata),
            health: health(&p.metadata),
            size: size_meta(&p.metadata),
        },
        P::SpawnObject(p) => EntityEvent::SpawnObject {
            id: p.entity_id.0,
            kind: p.kind,
            pos: [p.x, p.y, p.z],
            yaw: p.yaw,
            pitch: p.pitch,
            vel: p.velocity.unwrap_or([0; 3]),
            data: p.data,
        },
        P::SpawnPainting(p) => EntityEvent::SpawnPainting {
            id: p.entity_id.0,
            title: p.title.clone(),
            pos: [p.location.x, p.location.y, p.location.z],
            facing: p.direction,
        },
        P::SpawnExperienceOrb(p) => EntityEvent::SpawnExperienceOrb {
            id: p.entity_id.0,
            pos: [p.x, p.y, p.z],
            count: p.count,
        },
        _ => return None,
    })
}

fn motion_event(packet: &cb::Packet) -> Option<EntityEvent> {
    use cb::Packet as P;
    Some(match packet {
        P::EntityRelativeMove(p) => EntityEvent::Move {
            id: p.entity_id.0,
            delta: [p.dx, p.dy, p.dz],
            look: None,
            on_ground: p.on_ground,
        },
        P::EntityLookAndRelativeMove(p) => EntityEvent::Move {
            id: p.entity_id.0,
            delta: [p.dx, p.dy, p.dz],
            look: Some((p.yaw, p.pitch)),
            on_ground: p.on_ground,
        },
        P::EntityLook(p) => EntityEvent::Look {
            id: p.entity_id.0,
            yaw: p.yaw,
            pitch: p.pitch,
            on_ground: p.on_ground,
        },
        P::EntityTeleport(p) => EntityEvent::Teleport {
            id: p.entity_id.0,
            pos: [p.x, p.y, p.z],
            yaw: p.yaw,
            pitch: p.pitch,
            on_ground: p.on_ground,
        },
        P::EntityHeadLook(p) => EntityEvent::HeadLook {
            id: p.entity_id.0,
            head_yaw: p.head_yaw,
        },
        P::EntityVelocity(p) => EntityEvent::Velocity {
            id: p.entity_id.0,
            vel: [p.x, p.y, p.z],
        },
        P::DestroyEntities(p) => EntityEvent::Destroy(p.entity_ids.iter().map(|v| v.0).collect()),
        _ => return None,
    })
}

fn state_event(packet: &cb::Packet) -> Option<EntityEvent> {
    use cb::Packet as P;
    Some(match packet {
        P::EntityMetadata(p) => EntityEvent::Metadata {
            id: p.entity_id.0,
            flags: flags(&p.metadata),
            name: name(&p.metadata),
            stack: stack(&p.metadata),
            health: health(&p.metadata),
            size: size_meta(&p.metadata),
        },
        P::EntityEquipment(p) => EntityEvent::Equipment {
            id: p.entity_id.0,
            slot: p.slot,
            item: item(&p.item),
        },
        P::Animation(p) => EntityEvent::Animation {
            id: p.entity_id.0,
            animation: p.animation,
        },
        P::CollectItem(p) => EntityEvent::Pickup {
            id: p.collected.0,
            collector: p.collector.0,
        },
        P::EntityStatus(p) => EntityEvent::Status {
            id: p.entity_id,
            status: p.status,
        },
        P::AttachEntity(p) if !p.leash => EntityEvent::Attach {
            id: p.entity_id,
            vehicle: p.vehicle_id,
        },
        P::AttachEntity(p) => EntityEvent::Leash {
            id: p.entity_id,
            holder: p.vehicle_id,
        },
        _ => return None,
    })
}

fn player_list(action: &PlayerListAction) -> Vec<EntityEvent> {
    match action {
        PlayerListAction::Add(v) => v
            .iter()
            .map(|(u, a)| EntityEvent::PlayerName {
                uuid: u.0,
                name: a.name.clone(),
                textures: a
                    .properties
                    .iter()
                    .find(|p| p.name == "textures")
                    .map(|p| p.value.clone()),
            })
            .collect(),
        PlayerListAction::Remove(v) => v
            .iter()
            .map(|u| EntityEvent::PlayerRemove { uuid: u.0 })
            .collect(),
        _ => vec![],
    }
}

impl Session {
    /// C03 `Player`: only the ground flag; sent on a tick without a move or a turn.
    pub fn send_player(&mut self, on_ground: bool) -> io::Result<()> {
        send(&self.writer, sb::Packet::from(sb::Player { on_ground }))
    }

    /// C04 `PlayerPosition`.
    pub fn send_player_position(
        &mut self,
        x: f64,
        y: f64,
        z: f64,
        on_ground: bool,
    ) -> io::Result<()> {
        let p = sb::PlayerPosition { x, y, z, on_ground };
        send(&self.writer, sb::Packet::from(p))
    }

    /// C05 `PlayerLook`: sent on a turn without a move, and instead of a position while riding.
    pub fn send_look(&mut self, yaw: f32, pitch: f32, on_ground: bool) -> io::Result<()> {
        let p = sb::PlayerLook {
            yaw,
            pitch,
            on_ground,
        };
        send(&self.writer, sb::Packet::from(p))
    }

    /// C0C `SteerVehicle` (`PacketInput`): flag 1 is jump, flag 2 is the dismount (sneak).
    pub fn send_steer(
        &mut self,
        sideways: f32,
        forward: f32,
        jump: bool,
        dismount: bool,
    ) -> io::Result<()> {
        let p = sb::SteerVehicle {
            sideways,
            forward,
            flags: u8::from(jump) | u8::from(dismount) << 1,
        };
        send(&self.writer, sb::Packet::from(p))
    }

    /// Left click on an entity: `UseEntity` attack. The caller sends the arm swing first.
    pub fn attack_entity(&mut self, target: i32) -> io::Result<()> {
        send(
            &self.writer,
            sb::Packet::from(sb::UseEntity {
                target: VarInt(target),
                action: UseAction::Attack,
            }),
        )
    }

    /// Right click on an entity: `InteractAt` with the hit point relative to the entity.
    pub fn interact_entity_at(&mut self, target: i32, [x, y, z]: [f32; 3]) -> io::Result<()> {
        send(
            &self.writer,
            sb::Packet::from(sb::UseEntity {
                target: VarInt(target),
                action: UseAction::InteractAt { x, y, z },
            }),
        )
    }

    /// Right click on an entity that `InteractAt` did not handle: `Interact`.
    pub fn interact_entity(&mut self, target: i32) -> io::Result<()> {
        send(
            &self.writer,
            sb::Packet::from(sb::UseEntity {
                target: VarInt(target),
                action: UseAction::Interact,
            }),
        )
    }

    /// `C0B` entity action: 0 sneak, 1 unsneak, 3 start sprint, 4 stop sprint, 5 horse jump
    /// (`jump_boost` is the charge in percent), 6 open the horse inventory.
    pub fn entity_action(
        &mut self,
        entity_id: i32,
        action: i32,
        jump_boost: i32,
    ) -> io::Result<()> {
        send(
            &self.writer,
            sb::Packet::from(sb::EntityAction {
                entity_id: VarInt(entity_id),
                action_id: VarInt(action),
                jump_boost: VarInt(jump_boost),
            }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferrocraft_protocol::PacketSet;

    #[test]
    fn spawn_mob_metadata_gives_flags_and_name() {
        let p = cb::Packet::from(cb::SpawnMob {
            entity_id: VarInt(5),
            kind: 54,
            x: 32,
            y: 64,
            z: 96,
            yaw: 0,
            pitch: 0,
            head_pitch: 0,
            velocity_x: 0,
            velocity_y: 0,
            velocity_z: 0,
            metadata: Metadata(vec![
                MetaEntry {
                    index: 0,
                    value: MetaValue::Byte(0b10),
                },
                MetaEntry {
                    index: 6,
                    value: MetaValue::Float(150.0),
                },
                MetaEntry {
                    index: 2,
                    value: MetaValue::String("Bob".into()),
                },
            ]),
        });
        let frame = p.encode();
        let decoded = cb::Packet::decode(&frame).unwrap();
        let EntityEvent::SpawnMob {
            id,
            flags,
            name,
            health,
            pos,
            ..
        } = events(&decoded).remove(0)
        else {
            panic!("not a spawn")
        };
        assert_eq!(
            (id, flags, name.as_deref(), health, pos),
            (5, Some(2), Some("Bob"), Some(150.0), [32, 64, 96])
        );
    }

    #[test]
    fn collect_item_gives_the_collected_entity() {
        let p = cb::Packet::from(cb::CollectItem {
            collected: VarInt(9),
            collector: VarInt(1),
        });
        let decoded = cb::Packet::decode(&p.encode()).unwrap();
        assert_eq!(
            events(&decoded),
            vec![EntityEvent::Pickup {
                id: 9,
                collector: 1
            }]
        );
    }

    #[test]
    fn dropped_banner_metadata_gives_base_and_patterns() {
        let s = |k: &str, t: Tag| (k.to_string(), t);
        let layer = vec![
            s("Pattern", Tag::String("cre".into())),
            s("Color", Tag::Int(15)),
        ];
        let tag = vec![
            s("Base", Tag::Int(4)),
            s("Patterns", Tag::List(vec![Tag::Compound(layer)])),
        ];
        let p = cb::Packet::from(cb::EntityMetadata {
            entity_id: VarInt(7),
            metadata: Metadata(vec![MetaEntry {
                index: 10,
                value: MetaValue::Slot(Some(ferrocraft_protocol::codec::ItemStack {
                    id: BANNER,
                    count: 1,
                    damage: 1,
                    nbt: Some(Nbt {
                        name: String::new(),
                        root: vec![s("BlockEntityTag", Tag::Compound(tag))],
                    }),
                })),
            }]),
        });
        let decoded = cb::Packet::decode(&p.encode()).unwrap();
        assert!(events(&decoded).contains(&EntityEvent::Banner {
            id: 7,
            base: 4,
            layers: vec![("cre".into(), 15)],
        }));
    }
}
