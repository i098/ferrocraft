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
    frame::{FrameDecoder, FrameEncoder},
    handshake, login,
    nbt::Tag,
    play::serverbound as sb,
    Error, PacketSet,
};

mod chunks;
mod join;

use super::{bad, set, World};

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
    /// Yaw and pitch.
    look: (f32, f32),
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
            look: (0.0, 0.0),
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
                self.send(&join::time_update(world))?;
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
            State::Play => self.handle_play(frame)?,
        }
        Ok(())
    }

    fn handle_play(&mut self, frame: &[u8]) -> io::Result<()> {
        match sb::Packet::decode(frame) {
            Ok(sb::Packet::PlayerPosition(p)) => self.pos = [p.x, p.y, p.z],
            Ok(sb::Packet::PlayerLook(p)) => self.look = (p.yaw, p.pitch),
            Ok(sb::Packet::PlayerPositionAndLook(p)) => {
                self.pos = [p.x, p.y, p.z];
                self.look = (p.yaw, p.pitch);
            }
            // shortcut: other play packets do nothing until the server runs players
            // (dig, place, inventory, chat); add their handlers with those features.
            Ok(_) | Err(Error::UnknownPacket(_)) => {}
            Err(e) => return Err(to_io(e)),
        }
        Ok(())
    }

    /// `ServerConfigurationManager.writePlayerData` of the host: `Pos` and `Rotation` into
    /// `Data.Player` of level.dat (until Open to LAN, the host is the only player). A world without
    /// one gets a new compound; vanilla reads its missing tags as defaults (full health, empty
    /// inventory, the world's game type).
    pub(super) fn save(&self, world: &mut World) {
        if !matches!(self.state, State::Play) {
            return;
        }
        if world.info.get("Player").is_none() {
            world.info.set("Player", Tag::Compound(Vec::new()));
        }
        let Some(Tag::Compound(p)) = world.info.get_mut("Player") else {
            return;
        };
        set(p, "Pos", Tag::List(self.pos.map(Tag::Double).to_vec()));
        let (yaw, pitch) = self.look;
        set(
            p,
            "Rotation",
            Tag::List(vec![Tag::Float(yaw), Tag::Float(pitch)]),
        );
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
