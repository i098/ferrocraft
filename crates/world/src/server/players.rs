//! Players of the integrated server: one in-process channel per client (vanilla `LocalChannel`),
//! carrying the same framed 1.8.9 login and play packets as a network connection. Ported from
//! `NetHandlerLoginServer`, `ServerConfigurationManager.initializeConnectionToPlayer` and the chunk
//! send and unload of `PlayerManager`.

use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{self, Read, Write},
    sync::mpsc::{Receiver, Sender, TryRecvError},
};

use ferrocraft_protocol::{
    frame::{FrameDecoder, FrameEncoder},
    handshake, login,
    nbt::{Compound, Nbt, Tag},
    play::serverbound as sb,
    status, Error, PacketSet, Reader, Wire,
};
use flate2::{read::GzDecoder, write::GzEncoder, Compression};

mod chunks;
mod dig;
mod join;
mod others;
mod pickup;

pub(super) use others::{angle, fixed, Seen};

use super::{bad, set, World};
use crate::inventory::Inventory;

/// The client ends of a local connection. Each message is one encoded frame; an empty message
/// closes the connection.
pub struct LocalChannel {
    pub to_server: Sender<Vec<u8>>,
    pub from_server: Receiver<Vec<u8>>,
}

/// `IntegratedServer` allows 8 players.
pub(super) const MAX_PLAYERS: u8 = 8;

enum State {
    Handshake,
    Status,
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
    /// The entity id, unique on the server; set when the server takes the player in.
    pub(super) eid: i32,
    name: String,
    uuid: u128,
    /// `None` for the host; for a LAN guest, the game type that `shareToLAN` chose.
    guest: Option<i32>,
    /// The LAN MOTD that a status request gets.
    motd: String,
    game_type: i32,
    pos: [f64; 3],
    /// Yaw and pitch.
    look: (f32, f32),
    center: Option<(i32, i32)>,
    sent: HashSet<(i32, i32)>,
    /// The entity ids this client has spawned (`EntityTrackerEntry.trackingPlayers`).
    tracked: HashSet<i32>,
    /// The players this client knows, by entity id (itself too, for the player list).
    others: HashMap<i32, Seen>,
    /// Window 0 of `InventoryPlayer`, for the items the player picks up.
    /// shortcut: starts empty and ignores the client's clicks, and is not saved; read and
    /// write the `Inventory` tag when the server handles window clicks.
    inventory: Inventory,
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
            eid: 0,
            name: String::new(),
            uuid: 0,
            guest: None,
            motd: String::new(),
            game_type: 0,
            pos: [0.0; 3],
            look: (0.0, 0.0),
            center: None,
            sent: HashSet::new(),
            tracked: HashSet::new(),
            others: HashMap::new(),
            inventory: Inventory::default(),
        }
    }

    /// A LAN client, which joins with the game type of `shareToLAN`.
    pub(super) fn guest(
        tx: Sender<Vec<u8>>,
        rx: Receiver<Vec<u8>>,
        view: i32,
        game_type: i32,
        motd: String,
    ) -> Self {
        Self {
            guest: Some(game_type),
            motd,
            ..Self::new(tx, rx, view)
        }
    }

    /// Reads what the client sent, then sends what changed. `Err` ends the connection.
    /// `online` is the players in the game, for a status request.
    pub(super) fn tick(&mut self, world: &mut World, online: &[Seen]) -> io::Result<()> {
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
            self.handle(&frame, world, online)?;
        }
        if matches!(self.state, State::Play) {
            self.send_chunks(world)?;
            // `MinecraftServer.updateTimeLightAndEntities` sends the time every 20 ticks.
            if world.total_time % 20 == 0 {
                self.send(&join::time_update(world))?;
            }
        }
        Ok(())
    }

    fn handle(&mut self, frame: &[u8], world: &mut World, online: &[Seen]) -> io::Result<()> {
        match self.state {
            State::Handshake => {
                let handshake::Serverbound::Handshake(h) =
                    handshake::Serverbound::decode(frame).map_err(to_io)?;
                self.state = match h.next_state.0 {
                    1 => State::Status,
                    2 => State::Login,
                    n => return Err(bad(format!("handshake state {n}"))),
                };
            }
            State::Status => self.handle_status(frame, online)?,
            State::Login => match login::serverbound::Packet::decode(frame).map_err(to_io)? {
                login::serverbound::Packet::LoginStart(l) => self.join(&l.name, world)?,
                login::serverbound::Packet::EncryptionResponse(_) => {
                    return Err(bad("encryption on a local channel".into()))
                }
            },
            State::Play => self.handle_play(frame, world)?,
        }
        Ok(())
    }

    /// `NetHandlerStatusServer`: one response, then the pong closes the connection.
    fn handle_status(&mut self, frame: &[u8], online: &[Seen]) -> io::Result<()> {
        match status::serverbound::Packet::decode(frame).map_err(to_io)? {
            status::serverbound::Packet::Request(_) => {
                let json = serde_json::json!({
                    "description": self.motd,
                    "players": {
                        "max": MAX_PLAYERS,
                        "online": online.len(),
                        "sample": others::sample(online),
                    },
                    "version": {"name": "1.8.9", "protocol": 47},
                })
                .to_string();
                self.send(&status::clientbound::Packet::Response(
                    status::clientbound::Response { json },
                ))
            }
            status::serverbound::Packet::Ping(p) => {
                self.send(&status::clientbound::Packet::Pong(
                    status::clientbound::Pong { time: p.time },
                ))?;
                Err(bad("Status request has been handled.".into()))
            }
        }
    }

    fn handle_play(&mut self, frame: &[u8], world: &mut World) -> io::Result<()> {
        match sb::Packet::decode(frame) {
            Ok(sb::Packet::PlayerPosition(p)) => self.pos = [p.x, p.y, p.z],
            Ok(sb::Packet::PlayerLook(p)) => self.look = (p.yaw, p.pitch),
            Ok(sb::Packet::PlayerPositionAndLook(p)) => {
                self.pos = [p.x, p.y, p.z];
                self.look = (p.yaw, p.pitch);
            }
            Ok(sb::Packet::PlayerDigging(d)) => self.dig(&d, world)?,
            // shortcut: other play packets do nothing until the server runs players
            // (place, inventory, chat); add their handlers with those features.
            Ok(_) | Err(Error::UnknownPacket(_)) => {}
            Err(e) => return Err(to_io(e)),
        }
        Ok(())
    }

    /// `ServerConfigurationManager.writePlayerData`: the host goes to `Data.Player` of level.dat,
    /// a LAN guest to `playerdata/<uuid>.dat`. A world without them gets new compounds; vanilla
    /// reads the missing tags as defaults (full health, empty inventory).
    pub(super) fn save(&self, world: &mut World) {
        if !matches!(self.state, State::Play) {
            return;
        }
        if self.guest.is_some() {
            let mut p = Vec::new();
            self.write_pose(&mut p);
            if let Err(e) = self.write_guest(world, p) {
                eprintln!("Couldn't save the player {}: {e}", self.name);
            }
            return;
        }
        if world.info.get("Player").is_none() {
            world.info.set("Player", Tag::Compound(Vec::new()));
        }
        if let Some(Tag::Compound(p)) = world.info.get_mut("Player") {
            self.write_pose(p);
        }
    }

    fn write_pose(&self, p: &mut Compound) {
        set(p, "Pos", Tag::List(self.pos.map(Tag::Double).to_vec()));
        let (yaw, pitch) = self.look;
        set(
            p,
            "Rotation",
            Tag::List(vec![Tag::Float(yaw), Tag::Float(pitch)]),
        );
        set(p, "playerGameType", Tag::Int(self.game_type));
    }

    fn guest_file(&self, world: &World) -> std::path::PathBuf {
        world
            .dir
            .join("playerdata")
            .join(format!("{}.dat", join::uuid_string(self.uuid)))
    }

    /// `SaveHandler.writePlayerData`: keeps the tags of an older file and replaces the pose.
    fn write_guest(&self, world: &World, pose: Compound) -> io::Result<()> {
        let mut root = self.read_guest(world).unwrap_or_default();
        for (k, t) in pose {
            set(&mut root, &k, t);
        }
        let mut raw = Vec::new();
        Nbt {
            name: String::new(),
            root,
        }
        .write(&mut raw);
        let mut enc = GzEncoder::new(Vec::new(), Compression::default());
        enc.write_all(&raw)?;
        let dir = world.dir.join("playerdata");
        fs::create_dir_all(&dir)?;
        fs::write(self.guest_file(world), enc.finish()?)
    }

    /// `SaveHandler.readPlayerData` of a LAN guest; `None` for a new player or a bad file.
    fn read_guest(&self, world: &World) -> Option<Compound> {
        let gz = fs::read(self.guest_file(world)).ok()?;
        let mut raw = Vec::new();
        GzDecoder::new(gz.as_slice()).read_to_end(&mut raw).ok()?;
        Nbt::read(&mut Reader::new(&raw)).ok().map(|n| n.root)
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

fn to_io(e: Error) -> io::Error {
    match e {
        Error::Io(e) => e,
        e => bad(e.to_string()),
    }
}
