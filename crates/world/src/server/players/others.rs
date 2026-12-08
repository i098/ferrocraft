//! `EntityTracker` for players: each client gets the player list (`S38`), and the other players
//! spawn (`S0C`), move (`S18`, `S19`) and leave (`S13`).

use std::io;

use ferrocraft_protocol::{
    codec::{Metadata, Opt, Uuid, VarInt},
    play::{clientbound as cb, PlayerListAction, PlayerListAdd},
};

use super::{Player, State};

/// `MinecraftServer.tick`: the `players.sample` of a status response, at most 12 profiles.
// shortcut: vanilla shuffles a random window of the list; with `MAX_PLAYERS` at 8 every player
// fits, so only the order differs. Add the shuffle if the order matters.
pub(in crate::server) fn sample(all: &[Seen]) -> Vec<serde_json::Value> {
    all.iter()
        .take(12)
        .map(|s| serde_json::json!({"id": super::join::uuid_string(s.uuid), "name": s.name}))
        .collect()
}

/// What the other clients see of one player.
#[derive(Clone, PartialEq)]
pub(in crate::server) struct Seen {
    eid: i32,
    uuid: u128,
    name: String,
    game_type: i32,
    pos: [f64; 3],
    look: (f32, f32),
}

impl Player {
    /// This player, once it plays.
    pub(in crate::server) fn seen(&self) -> Option<Seen> {
        matches!(self.state, State::Play).then(|| Seen {
            eid: self.eid,
            uuid: self.uuid,
            name: self.name.clone(),
            game_type: self.game_type,
            pos: self.pos,
            look: self.look,
        })
    }

    /// Sends the changes of `all` since the last call.
    // shortcut: every player sees every other one (no tracking range), and moves go as `S18`
    // teleports each tick; port `EntityTrackerEntry` when the server runs other entities.
    pub(in crate::server) fn sync_others(&mut self, all: &[Seen]) -> io::Result<()> {
        if !matches!(self.state, State::Play) {
            return Ok(());
        }
        let gone: Vec<Seen> = self
            .others
            .values()
            .filter(|o| !all.iter().any(|s| s.eid == o.eid))
            .cloned()
            .collect();
        if !gone.is_empty() {
            for o in &gone {
                self.others.remove(&o.eid);
            }
            self.send(&cb::Packet::from(cb::DestroyEntities {
                entity_ids: gone.iter().map(|o| VarInt(o.eid)).collect(),
            }))?;
            self.send(&cb::Packet::from(cb::PlayerListItem {
                action: PlayerListAction::Remove(gone.iter().map(|o| Uuid(o.uuid)).collect()),
            }))?;
        }
        for s in all {
            let old = self.others.insert(s.eid, s.clone());
            match old {
                None => self.show(s)?,
                Some(o) if o != *s && s.eid != self.eid => self.moved(s)?,
                Some(_) => {}
            }
        }
        Ok(())
    }

    /// `S38` add, then `S0C` for another player.
    fn show(&mut self, s: &Seen) -> io::Result<()> {
        self.send(&cb::Packet::from(cb::PlayerListItem {
            action: PlayerListAction::Add(vec![(
                Uuid(s.uuid),
                PlayerListAdd {
                    name: s.name.clone(),
                    properties: Vec::new(),
                    gamemode: VarInt(s.game_type),
                    ping: VarInt(0),
                    display_name: Opt(None),
                },
            )]),
        }))?;
        if s.eid == self.eid {
            return Ok(());
        }
        let [x, y, z] = fixed(s.pos);
        self.send(&cb::Packet::from(cb::SpawnPlayer {
            entity_id: VarInt(s.eid),
            uuid: Uuid(s.uuid),
            x,
            y,
            z,
            yaw: angle(s.look.0),
            pitch: angle(s.look.1),
            current_item: 0,
            metadata: Metadata(Vec::new()),
        }))?;
        self.head(s)
    }

    fn moved(&mut self, s: &Seen) -> io::Result<()> {
        let [x, y, z] = fixed(s.pos);
        self.send(&cb::Packet::from(cb::EntityTeleport {
            entity_id: VarInt(s.eid),
            x,
            y,
            z,
            yaw: angle(s.look.0),
            pitch: angle(s.look.1),
            on_ground: true,
        }))?;
        self.head(s)
    }

    fn head(&mut self, s: &Seen) -> io::Result<()> {
        self.send(&cb::Packet::from(cb::EntityHeadLook {
            entity_id: VarInt(s.eid),
            head_yaw: angle(s.look.0),
        }))
    }
}

/// `MathHelper.floor_double(x * 32.0)`.
pub(in crate::server) fn fixed(pos: [f64; 3]) -> [i32; 3] {
    pos.map(|v| (v * 32.0).floor() as i32)
}

/// `(byte)(int)(angle * 256.0F / 360.0F)`.
pub(in crate::server) fn angle(a: f32) -> i8 {
    (a * 256.0 / 360.0) as i32 as i8
}
