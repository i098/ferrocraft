//! The login of an integrated-server player: `NetHandlerLoginServer.tryAcceptPlayer`, then
//! `ServerConfigurationManager.initializeConnectionToPlayer`.

use std::io;

use ferrocraft_protocol::{
    codec::Position,
    login,
    nbt::{Compound, Tag},
    play::clientbound as cb,
};

use super::{Player, State};
use crate::server::{column::get, World};

impl Player {
    /// `NetHandlerLoginServer.tryAcceptPlayer`, then `initializeConnectionToPlayer` and
    /// `updateTimeAndWeatherForPlayer`.
    pub(super) fn join(&mut self, name: &str, world: &World) -> io::Result<()> {
        self.uuid = offline_uuid(name);
        self.name = name.to_owned();
        self.send(&login::clientbound::Packet::from(
            login::clientbound::LoginSuccess {
                uuid: uuid_string(self.uuid),
                username: name.to_owned(),
            },
        ))?;
        self.state = State::Play;
        let info = &world.info;
        let saved = match self.guest {
            Some(_) => self.read_guest(world),
            None => match info.get("Player") {
                Some(Tag::Compound(p)) => Some(p.clone()),
                _ => None,
            },
        };
        let player = saved.as_ref();
        let (join, game_type) = join_game(world, player, self.guest, self.eid);
        self.game_type = game_type;
        let difficulty = join.difficulty;
        self.send(&cb::Packet::from(join))?;
        self.send(&cb::Packet::from(cb::ServerDifficulty { difficulty }))?;
        let spawn = [info.int("SpawnX"), info.int("SpawnY"), info.int("SpawnZ")];
        self.send(&cb::Packet::from(cb::SpawnPosition {
            location: Position {
                x: spawn[0],
                y: spawn[1],
                z: spawn[2],
            },
        }))?;
        // `PlayerCapabilities` of `WorldSettings.GameType.configurePlayerCapabilities`.
        let flags = match game_type {
            1 => 0b1101,
            3 => 0b0111,
            _ => 0,
        };
        self.send(&cb::Packet::from(cb::PlayerAbilities {
            flags,
            flying_speed: 0.05,
            walking_speed: 0.1,
        }))?;
        self.send(&time_update(world))?;
        if world.raining {
            for (reason, value) in [
                (1, 0.0),
                (7, 1.0),
                (8, f32::from(u8::from(world.thundering))),
            ] {
                self.send(&cb::Packet::from(cb::ChangeGameState { reason, value }))?;
            }
        }
        let (pos, look) = start_position(world, player, spawn);
        (self.pos, self.look) = (pos, look);
        self.send_chunks(world)?;
        let [x, y, z] = self.pos;
        self.send(&cb::Packet::from(cb::PlayerPositionAndLook {
            x,
            y,
            z,
            yaw: look.0,
            pitch: look.1,
            flags: 0,
        }))
    }
}

/// `ServerConfigurationManager.setPlayerGameTypeBasedOnOther`: the saved game type, else the one
/// of `shareToLAN` for a guest, else the level's `GameType`.
fn join_game(
    world: &World,
    player: Option<&Compound>,
    guest: Option<i32>,
    entity_id: i32,
) -> (cb::JoinGame, i32) {
    let info = &world.info;
    let game_type = match player.and_then(|p| get(p, "playerGameType")) {
        Some(Tag::Int(g)) => *g,
        _ => guest.unwrap_or_else(|| info.int("GameType")),
    };
    let mut gamemode = game_type.clamp(0, 3) as u8;
    if info.flag("hardcore") {
        gamemode |= 8;
    }
    let difficulty = match info.get("Difficulty") {
        Some(Tag::Byte(d)) => *d as u8,
        _ => 2,
    };
    let level_type = match info.get("generatorName") {
        Some(Tag::String(s)) => s.clone(),
        _ => "default".into(),
    };
    let join = cb::JoinGame {
        entity_id,
        gamemode,
        dimension: 0,
        difficulty,
        // `IntegratedServer` allows 8 players.
        max_players: 8,
        level_type,
        reduced_debug_info: info.game_rule("reducedDebugInfo") == Some("true"),
    };
    (join, game_type)
}

/// Where the player stands and looks: `Data.Player` `Pos` and `Rotation`.
fn start_position(
    world: &World,
    player: Option<&Compound>,
    spawn: [i32; 3],
) -> ([f64; 3], (f32, f32)) {
    let pos = player.and_then(|p| list3(p, "Pos"));
    let look = player
        .and_then(|p| match get(p, "Rotation") {
            Some(Tag::List(l)) => match l.as_slice() {
                [Tag::Float(yaw), Tag::Float(pitch)] => Some((*yaw, *pitch)),
                _ => None,
            },
            _ => None,
        })
        .unwrap_or((0.0, 0.0));
    // shortcut: a player without `Data.Player` stands on the top block of the spawn column;
    // vanilla adds the spawn fuzz and reads `playerdata`, port that when the server runs players.
    let pos = pos.unwrap_or_else(|| {
        let top = world.top_block(spawn[0], spawn[2]).unwrap_or(spawn[1] - 1);
        [
            f64::from(spawn[0]) + 0.5,
            f64::from(top + 1),
            f64::from(spawn[2]) + 0.5,
        ]
    });
    (pos, look)
}

/// `S03PacketTimeUpdate`: a negative day time stops the client's clock (`doDaylightCycle` false).
pub(super) fn time_update(world: &World) -> cb::Packet {
    let time_of_day = if world.daylight_cycle {
        world.day_time
    } else if world.day_time == 0 {
        -1
    } else {
        -world.day_time
    };
    cb::Packet::from(cb::TimeUpdate {
        world_age: world.total_time,
        time_of_day,
    })
}

/// `EntityPlayer.getOfflineUUID`: `UUID.nameUUIDFromBytes("OfflinePlayer:" + name)`.
fn offline_uuid(name: &str) -> u128 {
    let mut b = md5::compute(format!("OfflinePlayer:{name}")).0;
    b[6] = b[6] & 0x0f | 0x30;
    b[8] = b[8] & 0x3f | 0x80;
    u128::from_be_bytes(b)
}

/// `UUID.toString`.
pub(super) fn uuid_string(uuid: u128) -> String {
    let h = format!("{uuid:032x}");
    format!(
        "{}-{}-{}-{}-{}",
        &h[..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..]
    )
}

fn list3(c: &Compound, key: &str) -> Option<[f64; 3]> {
    match get(c, key)? {
        Tag::List(l) => match l.as_slice() {
            [Tag::Double(x), Tag::Double(y), Tag::Double(z)] => Some([*x, *y, *z]),
            _ => None,
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offline_uuid_matches_java() {
        // `UUID.nameUUIDFromBytes("OfflinePlayer:Notch".getBytes(UTF_8))` on a real JVM.
        assert_eq!(
            uuid_string(offline_uuid("Notch")),
            "b50ad385-829d-3141-a216-7e7d7539ba7f"
        );
    }
}
