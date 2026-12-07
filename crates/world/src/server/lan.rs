//! `IntegratedServer.shareToLAN`: a TCP port for LAN clients and the `ThreadLanServerPing`
//! announcement, both driven by the server thread each tick.

use std::{
    io::{self, Read, Write},
    net::{Shutdown, TcpListener, TcpStream, UdpSocket},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use super::players::Player;

/// `ThreadLanServerPing` sends to this group, where `LanServerDetector` listens.
const GROUP: &str = "224.0.2.60:4445";
const PING_EVERY: Duration = Duration::from_millis(1500);

pub(super) struct Lan {
    listener: TcpListener,
    ping: UdpSocket,
    /// `[MOTD]<motd>[/MOTD][AD]<port>[/AD]`.
    ad: Vec<u8>,
    motd: String,
    last_ping: Option<Instant>,
    game_type: i32,
    view: i32,
}

impl Lan {
    /// Binds a free port (`HttpUtil.getSuitableLanPort`) on every interface.
    pub(super) fn open(motd: &str, game_type: i32, view: i32) -> io::Result<Self> {
        let listener = TcpListener::bind(("0.0.0.0", 0))?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        Ok(Self {
            listener,
            ping: UdpSocket::bind(("0.0.0.0", 0))?,
            ad: format!("[MOTD]{motd}[/MOTD][AD]{port}[/AD]").into_bytes(),
            motd: motd.into(),
            last_ping: None,
            game_type,
            view,
        })
    }

    pub(super) fn port(&self) -> io::Result<u16> {
        Ok(self.listener.local_addr()?.port())
    }

    /// Announces the world every 1.5 s and takes in the new connections.
    pub(super) fn tick(&mut self, fresh: &mut Vec<Player>) {
        if self.last_ping.is_none_or(|t| t.elapsed() >= PING_EVERY) {
            self.last_ping = Some(Instant::now());
            if let Err(e) = self.ping.send_to(&self.ad, GROUP) {
                eprintln!("LanServerPing: {e}");
            }
        }
        loop {
            match self.listener.accept() {
                Ok((stream, _)) => {
                    match bridge(stream, self.view, self.game_type, self.motd.clone()) {
                        Ok(p) => fresh.push(p),
                        Err(e) => eprintln!("Couldn't take a LAN connection: {e}"),
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) => {
                    eprintln!("LAN accept failed: {e}");
                    break;
                }
            }
        }
    }
}

/// A LAN guest over a socket: a reader thread feeds the bytes in,
/// a writer thread sends the frames out. Each thread ends when its side closes.
fn bridge(stream: TcpStream, view: i32, game_type: i32, motd: String) -> io::Result<Player> {
    stream.set_nonblocking(false)?;
    stream.set_nodelay(true)?;
    let mut reader = stream.try_clone()?;
    let mut writer = stream;
    let (to_server, from_client) = mpsc::channel();
    let (to_client, from_server) = mpsc::channel::<Vec<u8>>();
    thread::Builder::new()
        .name("LAN reader".into())
        .spawn(move || {
            let mut buf = [0u8; 8192];
            while let Ok(n @ 1..) = reader.read(&mut buf) {
                if to_server.send(buf[..n].to_vec()).is_err() {
                    break;
                }
            }
        })?;
    thread::Builder::new()
        .name("LAN writer".into())
        .spawn(move || {
            for frame in from_server {
                if writer.write_all(&frame).is_err() {
                    break;
                }
            }
            // The server dropped the player: close the socket, which also ends the reader.
            if let Err(e) = writer.shutdown(Shutdown::Both) {
                eprintln!("LAN socket shutdown: {e}");
            }
        })?;
    Ok(Player::guest(to_client, from_client, view, game_type, motd))
}
