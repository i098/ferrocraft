//! What the menus need from the network: the status ping (`ServerPinger`), the `servers.dat`
//! list (`ServerList`) and the death-screen respawn (`C16PacketClientStatus`).

use crate::link::{Reader, Writer};
use crate::{invalid, send, Session};
use ferrocraft_protocol::codec::{Reader as WireReader, VarInt, Wire};
use ferrocraft_protocol::nbt::{Nbt, Tag};
use ferrocraft_protocol::play::serverbound as sb;
use ferrocraft_protocol::{handshake, status, PROTOCOL_VERSION};
use serde_json::Value;
use std::io;
use std::net::{TcpStream, ToSocketAddrs};
use std::path::Path;
use std::time::{Duration, Instant};

/// Netty's `ReadTimeoutHandler(30)` in vanilla `NetworkManager`.
const TIMEOUT: Duration = Duration::from_secs(30);
pub(crate) const DEFAULT_PORT: u16 = 25565;

/// One server-list ping answer (`ServerData` fields the multiplayer screen draws).
#[derive(Debug, Clone, PartialEq)]
pub struct ServerStatus {
    pub version_name: String,
    pub protocol: i32,
    pub online: i32,
    pub max: i32,
    /// Description with `§` formatting codes, like `IChatComponent.getFormattedText`.
    pub motd: String,
    /// Base64 of the 64x64 PNG server icon, as `servers.dat` stores it.
    pub favicon: Option<String>,
    pub ping_ms: i64,
    /// `players.sample` names, the tooltip over the player count.
    pub sample: Vec<String>,
}

#[derive(Debug)]
pub enum PingError {
    /// `UnknownHostException`: "Can't resolve hostname".
    UnknownHost,
    /// Anything else: "Can't connect to server".
    Failed(io::Error),
}

/// Vanilla `ServerAddress.func_78860_a`: `host[:port]`, `[v6]:port`, default port 25565.
/// No SRV lookup here: `Session::connect` adds it (`resolve_target`), a status ping stays on the typed host.
pub fn split_address(addr: &str) -> (String, u16) {
    let addr = addr.trim();
    if let Some(rest) = addr.strip_prefix('[') {
        if let Some((host, tail)) = rest.split_once(']') {
            let port = tail.strip_prefix(':').and_then(|p| p.parse().ok());
            return (host.to_owned(), port.unwrap_or(DEFAULT_PORT));
        }
    }
    match addr.split_once(':') {
        Some((host, port)) if !port.contains(':') => {
            (host.to_owned(), port.parse().unwrap_or(DEFAULT_PORT))
        }
        _ => (addr.to_owned(), DEFAULT_PORT),
    }
}

/// Status ping: handshake (next state 1), request, response, then ping/pong for the latency.
/// Blocks; the multiplayer screen runs one per entry on its own thread like vanilla's executor.
pub fn ping(addr: &str) -> Result<ServerStatus, PingError> {
    let (host, port) = split_address(addr);
    let sock = (host.as_str(), port)
        .to_socket_addrs()
        .ok()
        .and_then(|mut a| a.next())
        .ok_or(PingError::UnknownHost)?;
    let run = || -> io::Result<ServerStatus> {
        let stream = TcpStream::connect_timeout(&sock, TIMEOUT)?;
        stream.set_read_timeout(Some(TIMEOUT))?;
        let mut reader = Reader::new(stream.try_clone()?);
        let mut writer = Writer::new(stream);
        writer.send(&handshake::Serverbound::from(handshake::Handshake {
            protocol_version: VarInt(PROTOCOL_VERSION),
            server_address: host.clone(),
            server_port: port,
            next_state: VarInt(1),
        }))?;
        writer.send(&status::serverbound::Packet::from(
            status::serverbound::Request {},
        ))?;
        let status::clientbound::Packet::Response(r) = reader.recv()? else {
            return Err(invalid("expected status response"));
        };
        let mut out = parse_status(&r.json).ok_or_else(|| invalid("bad status json"))?;
        let sent = Instant::now();
        let time = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64);
        writer.send(&status::serverbound::Packet::from(
            status::serverbound::Ping { time },
        ))?;
        if let status::clientbound::Packet::Pong(_) = reader.recv()? {
            out.ping_ms = sent.elapsed().as_millis() as i64;
        }
        Ok(out)
    };
    run().map_err(PingError::Failed)
}

fn parse_status(json: &str) -> Option<ServerStatus> {
    let v: Value = serde_json::from_str(json).ok()?;
    let int = |p: &str| v.pointer(p).and_then(Value::as_i64).unwrap_or(0) as i32;
    let favicon = v
        .get("favicon")
        .and_then(Value::as_str)
        .and_then(|s| s.strip_prefix("data:image/png;base64,"))
        .map(str::to_owned);
    let sample = v
        .pointer("/players/sample")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|p| p.get("name")?.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    let motd = v.get("description").map_or_else(String::new, |d| {
        crate::chat::formatted_text(&crate::chat::styled(&d.to_string()))
    });
    Some(ServerStatus {
        version_name: v
            .pointer("/version/name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned(),
        protocol: int("/version/protocol"),
        online: int("/players/online"),
        // `-1` draws vanilla's `???` when the server sends no `players` block.
        max: v
            .pointer("/players/max")
            .and_then(Value::as_i64)
            .map_or(-1, |n| n as i32),
        motd,
        favicon,
        ping_ms: 0,
        sample,
    })
}

/// Standard base64 (with padding or without); `None` on any other byte.
pub fn base64(s: &str) -> Option<Vec<u8>> {
    let val = |c: u8| -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        } as u32)
    };
    let bytes: Vec<u8> = s
        .bytes()
        .filter(|b| !b.is_ascii_whitespace() && *b != b'=')
        .collect();
    let mut out = Vec::with_capacity(bytes.len() * 3 / 4);
    for chunk in bytes.chunks(4) {
        let mut n = 0u32;
        for (i, &c) in chunk.iter().enumerate() {
            n |= val(c)? << (18 - 6 * i);
        }
        out.extend_from_slice(&n.to_be_bytes()[1..chunk.len()]);
    }
    Some(out)
}

/// One `servers.dat` entry (`ServerData` as `ServerList` stores it).
#[derive(Debug, Clone, PartialEq)]
pub struct ServerEntry {
    pub name: String,
    pub ip: String,
    /// Base64 PNG icon as saved by vanilla.
    pub icon: Option<String>,
    /// `None` = prompt, the 1.8.9 default.
    pub accept_textures: Option<bool>,
}

/// Read `servers.dat` (uncompressed NBT). A missing or broken file gives an empty list, like vanilla.
pub fn load_servers(path: &Path) -> Vec<ServerEntry> {
    let Ok(bytes) = std::fs::read(path) else {
        return Vec::new();
    };
    let Ok(nbt) = Nbt::read(&mut WireReader::new(&bytes)) else {
        return Vec::new();
    };
    let list = nbt.root.iter().find_map(|(k, t)| match (k.as_str(), t) {
        ("servers", Tag::List(l)) => Some(l),
        _ => None,
    });
    list.into_iter()
        .flatten()
        .filter_map(|t| match t {
            Tag::Compound(c) => {
                let s = |key: &str| {
                    c.iter().find_map(|(k, t)| match t {
                        Tag::String(v) if k == key => Some(v.clone()),
                        _ => None,
                    })
                };
                let accept = c.iter().find_map(|(k, t)| match t {
                    Tag::Byte(b) if k == "acceptTextures" => Some(*b != 0),
                    _ => None,
                });
                Some(ServerEntry {
                    name: s("name").unwrap_or_default(),
                    ip: s("ip").unwrap_or_default(),
                    icon: s("icon"),
                    accept_textures: accept,
                })
            }
            _ => None,
        })
        .collect()
}

/// Write `servers.dat` in vanilla's layout, through a temporary file as `CompressedStreamTools.safeWrite` does.
pub fn save_servers(path: &Path, servers: &[ServerEntry]) -> io::Result<()> {
    let list = servers
        .iter()
        .map(|s| {
            let mut c = vec![
                ("name".to_owned(), Tag::String(s.name.clone())),
                ("ip".to_owned(), Tag::String(s.ip.clone())),
            ];
            if let Some(icon) = &s.icon {
                c.push(("icon".to_owned(), Tag::String(icon.clone())));
            }
            if let Some(a) = s.accept_textures {
                c.push(("acceptTextures".to_owned(), Tag::Byte(a as i8)));
            }
            Tag::Compound(c)
        })
        .collect();
    let nbt = Nbt {
        name: String::new(),
        root: vec![("servers".to_owned(), Tag::List(list))],
    };
    let mut out = Vec::new();
    nbt.write(&mut out);
    let tmp = path.with_extension("dat_tmp");
    std::fs::write(&tmp, out)?;
    std::fs::rename(tmp, path)
}

/// One world of the saves folder (`SaveFormatComparator`).
#[derive(Debug, Clone, PartialEq)]
pub struct WorldSave {
    /// The folder name under `saves`.
    pub folder: String,
    /// `LevelName`, or the folder name when it is empty.
    pub name: String,
    /// `LastPlayed`, in milliseconds since the Unix epoch.
    pub last_played: i64,
    /// `GameType`: 0 survival, 1 creative, 2 adventure, 3 spectator.
    pub game_mode: i32,
    pub hardcore: bool,
    pub cheats: bool,
    /// `version` 19132 (McRegion): vanilla must convert the world before it opens it.
    pub needs_conversion: bool,
    /// `RandomSeed`, `generatorName` and `MapFeatures`, for Re-Create.
    pub seed: i64,
    pub generator: String,
    pub structures: bool,
}

/// `AnvilSaveConverter.getSaveList`, sorted as `SaveFormatComparator` sorts: newest first, then by folder.
/// Folders with no readable `level.dat` (or `level.dat_old`) of version 19132 or 19133 are skipped.
pub fn load_saves(saves: &Path) -> Vec<WorldSave> {
    let Ok(dirs) = std::fs::read_dir(saves) else {
        return Vec::new();
    };
    let mut list: Vec<WorldSave> = dirs
        .flatten()
        .filter(|d| d.path().is_dir())
        .filter_map(|d| {
            let dir = d.path();
            let data = ["level.dat", "level.dat_old"]
                .iter()
                .find_map(|f| level_data(&dir.join(f)))?;
            world_save(d.file_name().to_string_lossy().into_owned(), &data)
        })
        .collect();
    list.sort_by(|a, b| {
        b.last_played
            .cmp(&a.last_played)
            .then_with(|| a.folder.cmp(&b.folder))
    });
    list
}

/// A gzip NBT `level.dat`.
fn read_level(path: &Path) -> Option<Nbt> {
    use std::io::Read;
    let mut bytes = Vec::new();
    flate2::read::GzDecoder::new(std::fs::File::open(path).ok()?)
        .read_to_end(&mut bytes)
        .ok()?;
    Nbt::read(&mut WireReader::new(&bytes)).ok()
}

/// `CompressedStreamTools.writeCompressed`.
fn write_level(path: &Path, nbt: &Nbt) -> io::Result<()> {
    use std::io::Write;
    let mut raw = Vec::new();
    nbt.write(&mut raw);
    let mut gz =
        flate2::write::GzEncoder::new(std::fs::File::create(path)?, flate2::Compression::default());
    gz.write_all(&raw)?;
    gz.finish().map(drop)
}

/// The `Data` compound of a gzip NBT `level.dat`.
fn level_data(path: &Path) -> Option<Vec<(String, Tag)>> {
    read_level(path)?
        .root
        .into_iter()
        .find_map(|(k, t)| match t {
            Tag::Compound(c) if k == "Data" => Some(c),
            _ => None,
        })
}

/// `SaveFormatOld.getWorldInfo(folder) != null`: the folder holds a readable world.
pub fn world_exists(saves: &Path, folder: &str) -> bool {
    let dir = saves.join(folder);
    ["level.dat", "level.dat_old"]
        .iter()
        .any(|f| level_data(&dir.join(f)).is_some())
}

/// `SaveFormatOld.renameWorld`: set `Data.LevelName` in `level.dat`.
pub fn rename_world(saves: &Path, folder: &str, name: &str) -> io::Result<()> {
    let path = saves.join(folder).join("level.dat");
    let mut nbt = read_level(&path).ok_or_else(|| invalid("unreadable level.dat"))?;
    let Some(Tag::Compound(data)) = nbt
        .root
        .iter_mut()
        .find_map(|(k, t)| (k == "Data").then_some(t))
    else {
        return Err(invalid("level.dat has no Data"));
    };
    match data.iter_mut().find(|(k, _)| k == "LevelName") {
        Some((_, t)) => *t = Tag::String(name.to_owned()),
        None => data.push(("LevelName".into(), Tag::String(name.to_owned()))),
    }
    write_level(&path, &nbt)
}

/// `SaveFormatOld.deleteWorldDirectory`.
pub fn delete_world(saves: &Path, folder: &str) -> io::Result<()> {
    std::fs::remove_dir_all(saves.join(folder))
}

/// The choices of `GuiCreateWorld`, as `WorldSettings`.
#[derive(Debug, Clone, PartialEq)]
pub struct NewWorld {
    pub name: String,
    pub seed: i64,
    /// `GameType` id: 0 survival, 1 creative, 3 spectator.
    pub game_mode: i32,
    pub structures: bool,
    pub hardcore: bool,
    pub cheats: bool,
    /// `WorldType.getWorldTypeName`, such as `default` or `flat`.
    pub generator: String,
    pub generator_version: i32,
    /// `generatorOptions`, such as the superflat layers.
    pub generator_options: String,
}

/// Writes `saves/<folder>/level.dat` as `WorldInfo.updateTagCompound` does for a new world.
/// `initialized` 0: the server picks the spawn on the first load.
/// shortcut: no chunks and no bonus chest; world generation is step 3 of #1027.
pub fn create_world(saves: &Path, folder: &str, w: &NewWorld) -> io::Result<()> {
    let dir = saves.join(folder);
    std::fs::create_dir_all(&dir)?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64);
    let b = |v: bool| Tag::Byte(i8::from(v));
    let data = vec![
        ("RandomSeed".into(), Tag::Long(w.seed)),
        ("generatorName".into(), Tag::String(w.generator.clone())),
        ("generatorVersion".into(), Tag::Int(w.generator_version)),
        (
            "generatorOptions".into(),
            Tag::String(w.generator_options.clone()),
        ),
        ("GameType".into(), Tag::Int(w.game_mode)),
        ("MapFeatures".into(), b(w.structures)),
        ("SpawnX".into(), Tag::Int(0)),
        ("SpawnY".into(), Tag::Int(0)),
        ("SpawnZ".into(), Tag::Int(0)),
        ("Time".into(), Tag::Long(0)),
        ("DayTime".into(), Tag::Long(0)),
        ("SizeOnDisk".into(), Tag::Long(0)),
        ("LastPlayed".into(), Tag::Long(now)),
        ("LevelName".into(), Tag::String(w.name.clone())),
        ("version".into(), Tag::Int(19133)),
        ("clearWeatherTime".into(), Tag::Int(0)),
        ("rainTime".into(), Tag::Int(0)),
        ("raining".into(), b(false)),
        ("thunderTime".into(), Tag::Int(0)),
        ("thundering".into(), b(false)),
        ("hardcore".into(), b(w.hardcore)),
        ("initialized".into(), b(false)),
        ("allowCommands".into(), b(w.cheats)),
    ];
    let nbt = Nbt {
        name: String::new(),
        root: vec![("Data".into(), Tag::Compound(data))],
    };
    write_level(&dir.join("level.dat"), &nbt)
}

fn world_save(folder: String, data: &[(String, Tag)]) -> Option<WorldSave> {
    let get = |key: &str| data.iter().find(|(k, _)| k == key).map(|(_, t)| t);
    let int = |key: &str| match get(key) {
        Some(Tag::Int(v)) => *v,
        _ => 0,
    };
    let flag = |key: &str| match get(key) {
        Some(Tag::Byte(v)) => Some(*v != 0),
        _ => None,
    };
    let version = int("version");
    if version != 19132 && version != 19133 {
        return None;
    }
    // `WorldSettings.GameType.getByID`: an unknown id is survival.
    let game_mode = Some(int("GameType"))
        .filter(|m| (0..=3).contains(m))
        .unwrap_or(0);
    let name = match get("LevelName") {
        Some(Tag::String(s)) if !s.is_empty() => s.clone(),
        _ => folder.clone(),
    };
    Some(WorldSave {
        name,
        last_played: match get("LastPlayed") {
            Some(Tag::Long(v)) => *v,
            _ => 0,
        },
        game_mode,
        hardcore: flag("hardcore").unwrap_or(false),
        // `WorldInfo`: with no `allowCommands` tag, creative worlds allow cheats.
        cheats: flag("allowCommands").unwrap_or(game_mode == 1),
        needs_conversion: version != 19133,
        seed: match get("RandomSeed") {
            Some(Tag::Long(v)) => *v,
            _ => 0,
        },
        generator: match get("generatorName") {
            Some(Tag::String(s)) => s.clone(),
            _ => String::new(),
        },
        structures: flag("MapFeatures").unwrap_or(false),
        folder,
    })
}

impl Session {
    /// `C16PacketClientStatus(PERFORM_RESPAWN)` from the death screen's Respawn button.
    pub fn respawn(&mut self) -> io::Result<()> {
        send(
            &self.writer,
            sb::Packet::from(sb::ClientStatus {
                action_id: VarInt(0),
            }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn address_forms() {
        assert_eq!(split_address("localhost"), ("localhost".into(), 25565));
        assert_eq!(split_address("a.b:25566"), ("a.b".into(), 25566));
        assert_eq!(split_address("[::1]:7"), ("::1".into(), 7));
        assert_eq!(split_address("x:bad"), ("x".into(), 25565));
    }

    #[test]
    fn status_json_with_component_motd_and_icon() {
        let j = r#"{"version":{"name":"1.8.9","protocol":47},"players":{"max":20,"online":1,"sample":[{"name":"Bob","id":"0"}]},"description":{"text":"Hi ","extra":[{"text":"there","color":"gold","bold":true}]},"favicon":"data:image/png;base64,iVBORw0="}"#;
        let s = parse_status(j).expect("parses");
        assert_eq!((s.protocol, s.online, s.max), (47, 1, 20));
        assert_eq!(s.motd, "Hi §r§6§lthere§r");
        assert_eq!(s.favicon.as_deref(), Some("iVBORw0="));
        assert_eq!(parse_status("{}").unwrap().max, -1);
        assert_eq!(s.sample, ["Bob"]);
        assert_eq!(
            parse_status(r#"{"description":"plain"}"#).unwrap().motd,
            "plain§r"
        );
    }

    #[test]
    fn servers_dat_round_trip() {
        let dir = std::env::temp_dir().join(format!("fc-servers-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("servers.dat");
        let list = vec![ServerEntry {
            name: "Minecraft Server".into(),
            ip: "127.0.0.1".into(),
            icon: None,
            accept_textures: Some(true),
        }];
        save_servers(&path, &list).unwrap();
        assert_eq!(load_servers(&path), list);
        assert!(load_servers(&dir.join("missing.dat")).is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn saves_sort_newest_first_and_skip_bad_folders() {
        use std::io::Write;
        let dir = std::env::temp_dir().join(format!("fc-saves-{}", std::process::id()));
        let level = |folder: &str, data: Vec<(String, Tag)>| {
            std::fs::create_dir_all(dir.join(folder)).unwrap();
            let mut raw = Vec::new();
            Nbt {
                name: String::new(),
                root: vec![("Data".into(), Tag::Compound(data))],
            }
            .write(&mut raw);
            let f = std::fs::File::create(dir.join(folder).join("level.dat")).unwrap();
            let mut gz = flate2::write::GzEncoder::new(f, flate2::Compression::default());
            gz.write_all(&raw).unwrap();
            gz.finish().unwrap();
        };
        let v = |n| ("version".to_owned(), Tag::Int(n));
        level("old", vec![v(19133), ("LastPlayed".into(), Tag::Long(1))]);
        level(
            "new",
            vec![
                v(19133),
                ("LevelName".into(), Tag::String("New World".into())),
                ("LastPlayed".into(), Tag::Long(2)),
                ("GameType".into(), Tag::Int(1)),
            ],
        );
        level("alpha", vec![v(0)]);
        std::fs::create_dir_all(dir.join("empty")).unwrap();
        let s = load_saves(&dir);
        let names: Vec<&str> = s.iter().map(|w| w.name.as_str()).collect();
        assert_eq!(names, ["New World", "old"]);
        assert!(s[0].cheats && s[0].game_mode == 1 && !s[1].cheats);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn create_rename_delete_round_trip() {
        let dir = std::env::temp_dir().join(format!("fc-new-{}", std::process::id()));
        let w = NewWorld {
            name: "Mine".into(),
            seed: 5,
            game_mode: 1,
            structures: true,
            hardcore: false,
            cheats: true,
            generator: "flat".into(),
            generator_version: 0,
            generator_options: "3;minecraft:bedrock;1;".into(),
        };
        assert!(!world_exists(&dir, "a"));
        create_world(&dir, "a", &w).unwrap();
        assert!(world_exists(&dir, "a"));
        rename_world(&dir, "a", "Renamed").unwrap();
        let s = load_saves(&dir);
        assert_eq!(
            (s[0].name.as_str(), s[0].game_mode, s[0].cheats),
            ("Renamed", 1, true)
        );
        let data = level_data(&dir.join("a/level.dat")).unwrap();
        assert!(data.contains(&("RandomSeed".into(), Tag::Long(5))));
        delete_world(&dir, "a").unwrap();
        assert!(load_saves(&dir).is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
