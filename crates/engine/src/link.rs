//! The server connection: a login on a worker thread (`GuiConnecting`), then the live session.

use ferrocraft_net_client::{Auth, Session};
use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use world::server::Server;

/// A finished login: the session and, for a world, the integrated server.
type Login = io::Result<(Session, Option<Server>)>;

#[derive(Default)]
pub enum Link {
    #[default]
    Offline,
    /// A login in progress; dropping the link abandons it.
    Connecting(Receiver<Login>),
    Live(Session),
}

impl Link {
    /// Log in to `addr` (`host:port`) as `username` (with `auth` for online-mode servers, sending `brand` as `MC|Brand`) without blocking the render loop.
    pub fn connect(addr: String, username: String, auth: Option<Auth>, brand: String) -> Link {
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let _ = tx.send(
                Session::connect_with_brand(&addr, &username, auth.as_ref(), &brand)
                    .map(|s| (s, None)),
            );
        });
        Link::Connecting(rx)
    }

    /// `Minecraft.launchIntegratedServer`: load the world in `dir` (spawn area included) and
    /// log in through a local channel with `view` as the view distance, like [`Link::connect`],
    /// so the window keeps drawing while the spawn area generates.
    pub fn start_world(dir: PathBuf, view: i32, username: String, brand: String) -> Link {
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let login = Server::start(dir).and_then(|server| {
                let session = server
                    .connect(view)
                    .and_then(|local| Session::connect_local(local, &username, &brand));
                match session {
                    Ok(s) => Ok((s, Some(server))),
                    Err(e) => {
                        stop(server);
                        Err(e)
                    }
                }
            });
            // A cancelled login dropped the receiver: save and stop the server it started.
            if let Err(std::sync::mpsc::SendError(Ok((_, Some(server))))) = tx.send(login) {
                stop(server);
            }
        });
        Link::Connecting(rx)
    }

    /// Moves a finished login to `Live`. Returns, once, the integrated server of the login
    /// (`Ok(None)` for a remote server) or the login error.
    pub fn poll_login(&mut self) -> Option<io::Result<Option<Server>>> {
        let Link::Connecting(rx) = self else {
            return None;
        };
        match rx.try_recv() {
            Ok(Ok((s, server))) => {
                *self = Link::Live(s);
                Some(Ok(server))
            }
            Ok(Err(e)) => {
                *self = Link::Offline;
                Some(Err(e))
            }
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                *self = Link::Offline;
                Some(Err(io::Error::other("login thread ended")))
            }
        }
    }

    pub fn session(&mut self) -> Option<&mut Session> {
        match self {
            Link::Live(s) => Some(s),
            _ => None,
        }
    }
}

/// `IntegratedServer.initiateShutdown` for a server no one plays on.
fn stop(server: Server) {
    if let Err(e) = server.stop() {
        crate::log::line(&format!("Couldn't save the world: {e}"));
    }
}
