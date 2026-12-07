//! Players of the integrated server: one in-process channel per client (vanilla `LocalChannel`),
//! carrying the same framed 1.8.9 login and play packets as a network connection. Ported from
//! `NetHandlerLoginServer`, `ServerConfigurationManager.initializeConnectionToPlayer` and the chunk
//! send and unload of `PlayerManager`.

use std::{
    collections::HashSet,
    io,
    sync::mpsc::{Receiver, Sender, TryRecvError},
};

use ferrocraft_protocol::{
    codec::{Bytes, Position},
    frame::{FrameDecoder, FrameEncoder},
    handshake, login,
    nbt::{Compound, Nbt, Tag},
    play::{clientbound as cb, serverbound as sb},
    Error, PacketSet, Reader, Wire,
};

use super::{bad, LevelInfo, World};

/// The client ends of a local connection. Each message is one encoded frame; an empty message
/// closes the connection.
pub struct LocalChannel {
    pub to_server: Sender<Vec<u8>>,
    pub from_server: Receiver<Vec<u8>>,
}

enum State {
    Handshake,
    Login,
    Play,
}

/// One connected client, driven by the server thread once per tick.
pub(super) struct Player {
    tx: Sender<Vec<u8>>,
    rx: Receiver<Vec<u8>>,
    decoder: FrameDecoder,
    encoder: FrameEncoder,
    state: State,
    /// The client's render distance, as `IntegratedServer` uses `renderDistanceChunks`.
    view: i32,
    pos: [f64; 3],
    center: Option<(i32, i32)>,
    sent: HashSet<(i32, i32)>,
}

impl Player {
    pub(super) fn new(tx: Sender<Vec<u8>>, rx: Receiver<Vec<u8>>, view: i32) -> Self {
        Self {
            tx,
            rx,
            decoder: FrameDecoder::default(),
            encoder: FrameEncoder::default(),
            state: State::Handshake,
            // `PlayerManager` clamps the view distance to 3..=32.
            view: view.clamp(3, 32),
            pos: [0.0; 3],
            center: None,
            sent: HashSet::new(),
        }
    }

    /// Reads what the client sent, then sends what changed. `Err` ends the connection.
    pub(super) fn tick(&mut self, world: &World) -> io::Result<()> {
        loop {
            match self.rx.try_recv() {
                Ok(m) if m.is_empty() => return Err(io::ErrorKind::ConnectionAborted.into()),
                Ok(m) => self.decoder.feed(&m),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    return Err(io::ErrorKind::ConnectionAborted.into())
                }
            }
        }
        while let Some(frame) = self.decoder.next_frame().map_err(to_io)? {
            self.handle(&frame, world)?;
        }
        if matches!(self.state, State::Play) {
            self.send_chunks(world)?;
            // `MinecraftServer.updateTimeLightAndEntities` sends the time every 20 ticks.
            if world.total_time % 20 == 0 {
                self.send(&time_update(world))?;
            }
        }
        Ok(())
    }

    fn handle(&mut self, frame: &[u8], world: &World) -> io::Result<()> {
        match self.state {
            State::Handshake => {
                let handshake::Serverbound::Handshake(h) =
                    handshake::Serverbound::decode(frame).map_err(to_io)?;
                if h.next_state.0 != 2 {
                    return Err(bad(format!("handshake state {}", h.next_state.0)));
                }
                self.state = State::Login;
            }
            State::Login => match login::serverbound::Packet::decode(frame).map_err(to_io)? {
                login::serverbound::Packet::LoginStart(l) => self.join(&l.name, world)?,
                login::serverbound::Packet::EncryptionResponse(_) => {
                    return Err(bad("encryption on a local channel".into()))
                }
            },
            State::Play => match sb::Packet::decode(frame) {
                Ok(sb::Packet::PlayerPosition(p)) => self.pos = [p.x, p.y, p.z],
                Ok(sb::Packet::PlayerPositionAndLook(p)) => self.pos = [p.x, p.y, p.z],
                // shortcut: other play packets do nothing until the server runs players
                // (dig, place, inventory, chat); add their handlers with those features.
                Ok(_) | Err(Error::UnknownPacket(_)) => {}
                Err(e) => return Err(to_io(e)),
            },
        }
        Ok(())
    }

    /// `NetHandlerLoginServer.tryAcceptPlayer`, then `initializeConnectionToPlayer` and
    /// `updateTimeAndWeatherForPlayer`.
    fn join(&mut self, name: &str, world: &World) -> io::Result<()> {
        self.send(&login::clientbound::Packet::from(
            login::clientbound::LoginSuccess {
                uuid: offline_uuid(name),
                username: name.to_owned(),
            },
        ))?;
        self.state = State::Play;
        let info = &world.info;
        let player = match info.get("Player") {
            Some(Tag::Compound(p)) => Some(p),
            _ => None,
        };
        let game_type = match player.and_then(|p| get(p, "playerGameType")) {
            Some(Tag::Int(g)) => *g,
            _ => info.int("GameType"),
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
        self.send(&cb::Packet::from(cb::JoinGame {
            entity_id: 1,
            gamemode,
            dimension: 0,
            difficulty,
            // `IntegratedServer` allows 8 players.
            max_players: 8,
            level_type,
            reduced_debug_info: info.game_rule("reducedDebugInfo") == Some("true"),
        }))?;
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
        // vanilla adds the spawn fuzz and reads `playerdata`, port that with player saving (step 5).
        self.pos = pos.unwrap_or_else(|| {
            let top = world.top_block(spawn[0], spawn[2]).unwrap_or(spawn[1] - 1);
            [
                f64::from(spawn[0]) + 0.5,
                f64::from(top + 1),
                f64::from(spawn[2]) + 0.5,
            ]
        });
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

    /// `PlayerManager.updatePlayerPertinentChunks`: the square of `view` chunks around the player,
    /// nearest first; chunks that left the square are unloaded.
    fn send_chunks(&mut self, world: &World) -> io::Result<()> {
        let center = (
            (self.pos[0].floor() as i32) >> 4,
            (self.pos[2].floor() as i32) >> 4,
        );
        if self.center == Some(center) {
            return Ok(());
        }
        self.center = Some(center);
        let view = self.view;
        let inside =
            |(x, z): (i32, i32)| (x - center.0).abs() <= view && (z - center.1).abs() <= view;
        let gone: Vec<_> = self.sent.iter().copied().filter(|&c| !inside(c)).collect();
        for (x, z) in gone {
            self.sent.remove(&(x, z));
            self.send(&cb::Packet::from(cb::ChunkData {
                x,
                z,
                continuous: true,
                bitmask: 0,
                data: Bytes(Vec::new()),
            }))?;
        }
        let mut new: Vec<_> = (-view..=view)
            .flat_map(|dz| (-view..=view).map(move |dx| (center.0 + dx, center.1 + dz)))
            .filter(|c| !self.sent.contains(c))
            .collect();
        new.sort_by_key(|&(x, z)| (x - center.0).pow(2) + (z - center.1).pow(2));
        for (x, z) in new {
            self.sent.insert((x, z));
            // shortcut: a chunk missing on disk stays empty; vanilla generates it (world
            // generation is a later step of #1027).
            if let Some(column) = world.column(x, z)? {
                let (bitmask, data) = column.packet_data();
                self.send(&cb::Packet::from(cb::ChunkData {
                    x,
                    z,
                    continuous: true,
                    bitmask,
                    data: Bytes(data),
                }))?;
            }
        }
        Ok(())
    }

    fn send(&mut self, packet: &impl PacketSet) -> io::Result<()> {
        let mut frame = Vec::new();
        self.encoder
            .encode(&packet.encode(), &mut frame)
            .map_err(to_io)?;
        self.tx
            .send(frame)
            .map_err(|_| io::ErrorKind::ConnectionAborted.into())
    }
}

/// `S03PacketTimeUpdate`: a negative day time stops the client's clock (`doDaylightCycle` false).
fn time_update(world: &World) -> cb::Packet {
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
fn offline_uuid(name: &str) -> String {
    let mut b = md5::compute(format!("OfflinePlayer:{name}")).0;
    b[6] = b[6] & 0x0f | 0x30;
    b[8] = b[8] & 0x3f | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &h[..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..]
    )
}

fn get<'a>(c: &'a Compound, key: &str) -> Option<&'a Tag> {
    c.iter().find(|(k, _)| k == key).map(|(_, t)| t)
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

fn to_io(e: Error) -> io::Error {
    match e {
        Error::Io(e) => e,
        e => bad(e.to_string()),
    }
}

/// One section of an Anvil chunk, as `ExtendedBlockStorage` holds it.
struct Section {
    y: u8,
    /// `id << 4 | meta`, indexed `y << 8 | z << 4 | x`.
    blocks: Vec<u16>,
    block_light: Vec<u8>,
    sky_light: Vec<u8>,
}

/// The block part of an Anvil chunk (`AnvilChunkLoader.readChunkFromNBT`).
pub(super) struct Column {
    sections: Vec<Section>,
    biomes: Vec<u8>,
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
        Ok(Self { sections, biomes })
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
}

impl LevelInfo {
    fn game_rule(&self, rule: &str) -> Option<&str> {
        match self.get("GameRules") {
            Some(Tag::Compound(rules)) => match get(rules, rule) {
                Some(Tag::String(v)) => Some(v),
                _ => None,
            },
            _ => None,
        }
    }
}

impl World {
    /// The chunk at chunk coordinates `x`, `z`, if its region holds it.
    pub(super) fn column(&self, x: i32, z: i32) -> io::Result<Option<Column>> {
        let name = format!("r.{}.{}.mca", x >> 5, z >> 5);
        let Some((_, region)) = self
            .regions
            .iter()
            .find(|(p, _)| p.file_name().is_some_and(|n| n == name.as_str()))
        else {
            return Ok(None);
        };
        region
            .chunk((x & 31) as usize, (z & 31) as usize)
            .map(|c| Column::parse(&c.nbt))
            .transpose()
    }

    fn top_block(&self, x: i32, z: i32) -> Option<i32> {
        self.column(x >> 4, z >> 4)
            .ok()
            .flatten()?
            .top_block((x & 15) as usize, (z & 15) as usize)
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
    fn offline_uuid_matches_java() {
        // `UUID.nameUUIDFromBytes("OfflinePlayer:Notch".getBytes(UTF_8))` on a real JVM.
        assert_eq!(
            offline_uuid("Notch"),
            "b50ad385-829d-3141-a216-7e7d7539ba7f"
        );
    }
}
