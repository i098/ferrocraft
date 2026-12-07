//! The client logs in to the integrated server through its local channel and gets the world on disk.

use ferrocraft_net_client::{NetEvent, Session};
use ferrocraft_protocol::nbt::{Nbt, Tag};
use ferrocraft_protocol::{Reader, Wire};
use flate2::{read::GzDecoder, write::GzEncoder, Compression};
use std::io::{Read, Write};
use std::time::{Duration, Instant};
use world::region::{Chunk, Region};
use world::server::Server;

fn chunk_nbt(cx: i32, cz: i32) -> Vec<u8> {
    let mut blocks = vec![0i8; 4096];
    blocks[..256].fill(1); // stone at section-local y 0
    let section = Tag::Compound(vec![
        ("Y".into(), Tag::Byte(4)),
        ("Blocks".into(), Tag::ByteArray(blocks)),
        ("Data".into(), Tag::ByteArray(vec![0; 2048])),
        ("BlockLight".into(), Tag::ByteArray(vec![0; 2048])),
        ("SkyLight".into(), Tag::ByteArray(vec![-1; 2048])),
    ]);
    let level = vec![
        ("xPos".into(), Tag::Int(cx)),
        ("zPos".into(), Tag::Int(cz)),
        ("Sections".into(), Tag::List(vec![section])),
    ];
    let mut raw = Vec::new();
    Nbt {
        name: String::new(),
        root: vec![("Level".into(), Tag::Compound(level))],
    }
    .write(&mut raw);
    raw
}

fn make_world(dir: &std::path::Path, extra: Vec<(String, Tag)>) {
    std::fs::create_dir_all(dir.join("region")).unwrap();
    let mut data = vec![
        ("SpawnX".into(), Tag::Int(8)),
        ("SpawnY".into(), Tag::Int(64)),
        ("SpawnZ".into(), Tag::Int(8)),
        ("GameType".into(), Tag::Int(1)),
        ("DayTime".into(), Tag::Long(6000)),
    ];
    data.extend(extra);
    let mut raw = Vec::new();
    Nbt {
        name: String::new(),
        root: vec![("Data".into(), Tag::Compound(data))],
    }
    .write(&mut raw);
    let mut gz = GzEncoder::new(Vec::new(), Compression::default());
    gz.write_all(&raw).unwrap();
    std::fs::write(dir.join("level.dat"), gz.finish().unwrap()).unwrap();
    let mut region = Region::default();
    for (x, z) in [(0, 0), (1, 0), (5, 5)] {
        let nbt = chunk_nbt(x, z);
        region.set_chunk(x as usize, z as usize, Some(Chunk { timestamp: 0, nbt }));
    }
    std::fs::write(dir.join("region/r.0.0.mca"), region.write().unwrap()).unwrap();
}

#[test]
fn local_login_gets_join_chunks_and_spawn_position() {
    let dir = std::env::temp_dir().join(format!("fc-integrated-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    make_world(&dir, Vec::new());
    let server = Server::start(&dir).expect("load");
    let mut s =
        Session::connect_local(server.connect(1).unwrap(), "Ferro", "vanilla").expect("login");
    let (mut log, end) = (Vec::new(), Instant::now() + Duration::from_secs(10));
    while !log
        .iter()
        .any(|e| matches!(e, NetEvent::PlayerPosLook { .. }))
    {
        assert!(Instant::now() < end, "no position; got {log:?}");
        log.extend(s.poll());
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        matches!(log[0], NetEvent::JoinGame { gamemode: 1, .. }),
        "{:?}",
        log[0]
    );
    let chunks: Vec<_> = log
        .iter()
        .filter_map(|e| match e {
            NetEvent::Chunk(c) => Some((c.x, c.z, c.block(0, 64, 0))),
            _ => None,
        })
        .collect();
    // View 1 around chunk (0, 0): the two chunks on disk in that square, not (5, 5).
    assert_eq!(chunks.len(), 2, "{chunks:?}");
    assert!(chunks.iter().all(|&(_, _, b)| b == 1 << 4));
    assert!(log.iter().any(|e| matches!(
        e,
        NetEvent::PlayerPosLook { x, y, z, .. } if (*x, *y, *z) == (8.5, 65.0, 8.5)
    )));
    drop(s);
    server.stop().expect("save");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// `level.dat`'s `Data`, or `None` while the server is still writing it.
fn level_data(dir: &std::path::Path) -> Option<Vec<(String, Tag)>> {
    let mut raw = Vec::new();
    GzDecoder::new(&std::fs::read(dir.join("level.dat")).ok()?[..])
        .read_to_end(&mut raw)
        .ok()?;
    let nbt = Nbt::read(&mut Reader::new(&raw)).ok()?;
    match nbt.root.into_iter().find(|(k, _)| k == "Data") {
        Some((_, Tag::Compound(d))) => Some(d),
        _ => None,
    }
}

fn get<'a>(c: &'a [(String, Tag)], key: &str) -> Option<&'a Tag> {
    c.iter().find(|(k, _)| k == key).map(|(_, t)| t)
}

#[test]
fn pause_stops_the_clock_and_saves_the_player_position() {
    let dir = std::env::temp_dir().join(format!("fc-integrated-pause-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let player = Tag::Compound(vec![
        ("Health".into(), Tag::Short(20)),
        (
            "Pos".into(),
            Tag::List(vec![Tag::Double(8.5), Tag::Double(65.0), Tag::Double(8.5)]),
        ),
        (
            "Rotation".into(),
            Tag::List(vec![Tag::Float(0.0), Tag::Float(0.0)]),
        ),
    ]);
    make_world(&dir, vec![("Player".into(), player)]);
    let server = Server::start(&dir).expect("load");
    let mut s =
        Session::connect_local(server.connect(1).unwrap(), "Ferro", "vanilla").expect("login");
    let end = Instant::now() + Duration::from_secs(10);
    while !s
        .poll()
        .iter()
        .any(|e| matches!(e, NetEvent::PlayerPosLook { .. }))
    {
        assert!(Instant::now() < end, "no position");
        std::thread::sleep(Duration::from_millis(20));
    }
    s.send_position_look(20.5, 70.0, -3.25, 90.0, 15.0, false)
        .unwrap();
    // The first paused tick saves; a loaded runner can apply the move after that save, so
    // resume and pause again until the save holds it.
    let moved = |d: &[(String, Tag)]| {
        matches!(get(d, "Player"), Some(Tag::Compound(p)) if matches!(get(p, "Pos"),
            Some(Tag::List(l)) if matches!(l.as_slice(), [Tag::Double(x), ..] if *x == 20.5)))
    };
    let end = Instant::now() + Duration::from_secs(10);
    let first = loop {
        server.set_paused(true);
        std::thread::sleep(Duration::from_millis(300));
        match level_data(&dir) {
            Some(d) if moved(&d) => break d,
            _ => assert!(Instant::now() < end, "the pause save has no move"),
        }
        server.set_paused(false);
        std::thread::sleep(Duration::from_millis(100));
    };
    // Later paused ticks leave the clock alone.
    std::thread::sleep(Duration::from_millis(500));
    let later = level_data(&dir).expect("level.dat");
    let player = match get(&first, "Player") {
        Some(Tag::Compound(p)) => p,
        other => panic!("no Player: {other:?}"),
    };
    assert!(
        matches!(get(player, "Pos"), Some(Tag::List(l)) if matches!(l.as_slice(),
        [Tag::Double(x), Tag::Double(y), Tag::Double(z)] if (*x, *y, *z) == (20.5, 70.0, -3.25)))
    );
    assert!(
        matches!(get(player, "Rotation"), Some(Tag::List(l)) if matches!(l.as_slice(),
        [Tag::Float(yaw), Tag::Float(pitch)] if (*yaw, *pitch) == (90.0, 15.0)))
    );
    assert!(matches!(get(player, "Health"), Some(Tag::Short(20))));
    let day = |d: &[(String, Tag)]| match get(d, "DayTime") {
        Some(Tag::Long(t)) => *t,
        other => panic!("{other:?}"),
    };
    assert!(day(&first) > 6000, "the clock ran before the pause");
    drop(s);
    let stats = server.stop().expect("save");
    assert_eq!(stats.end_time, day(&first), "no tick while paused");
    assert_eq!(day(&later), day(&first));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Polls until `done` holds for the events so far, for at most 10 s.
fn poll_until(s: &mut Session, done: impl Fn(&[NetEvent]) -> bool) -> Vec<NetEvent> {
    let (mut log, end) = (Vec::new(), Instant::now() + Duration::from_secs(10));
    while !done(&log) {
        assert!(Instant::now() < end, "timed out; got {log:?}");
        log.extend(s.poll());
        std::thread::sleep(Duration::from_millis(20));
    }
    log
}

fn spawned(log: &[NetEvent]) -> Option<i32> {
    log.iter().find_map(|e| match e {
        NetEvent::Entity(world::entities::EntityEvent::SpawnPlayer { id, .. }) => Some(*id),
        _ => None,
    })
}

#[test]
fn lan_guest_joins_over_tcp_and_the_players_see_each_other() {
    let dir = std::env::temp_dir().join(format!("fc-integrated-lan-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    make_world(&dir, vec![("LevelName".into(), Tag::String("Lan".into()))]);
    let mut server = Server::start(&dir).expect("load");
    let mut host =
        Session::connect_local(server.connect(1).unwrap(), "Host", "vanilla").expect("login");
    poll_until(&mut host, |l| {
        l.iter()
            .any(|e| matches!(e, NetEvent::PlayerPosLook { .. }))
    });
    assert!(!server.is_public());
    let port = server.open_to_lan("Host", 3, 1).expect("open to LAN");
    assert!(server.is_public());
    let mut guest = Session::connect(&format!("127.0.0.1:{port}"), "Guest", None).expect("join");
    let log = poll_until(&mut guest, |l| spawned(l).is_some());
    assert!(
        matches!(
            log[0],
            NetEvent::JoinGame {
                gamemode: 3,
                entity_id: 2,
                ..
            }
        ),
        "the guest gets the LAN game type: {:?}",
        log[0]
    );
    assert_eq!(spawned(&log), Some(1), "the guest sees the host");
    let log = poll_until(&mut host, |l| spawned(l).is_some());
    assert_eq!(spawned(&log), Some(2), "the host sees the guest");
    // `NetHandlerStatusServer` answers the server list ping on the LAN port too.
    let status = ferrocraft_net_client::ping(&format!("127.0.0.1:{port}")).expect("ping");
    assert_eq!(
        (
            status.motd.as_str(),
            status.online,
            status.max,
            status.protocol
        ),
        ("Host - Lan§r", 2, 8, 47)
    );
    guest
        .send_position_look(3.5, 66.0, 4.5, 0.0, 0.0, false)
        .unwrap();
    std::thread::sleep(Duration::from_millis(300));
    drop((host, guest));
    server.stop().expect("save");
    let uuid = "playerdata/404198aa-cc64-3021-9fdf-8766c0d0096c.dat";
    let mut raw = Vec::new();
    GzDecoder::new(&std::fs::read(dir.join(uuid)).expect("guest saved")[..])
        .read_to_end(&mut raw)
        .unwrap();
    let guest = Nbt::read(&mut Reader::new(&raw)).unwrap().root;
    assert!(
        matches!(get(&guest, "Pos"), Some(Tag::List(l)) if l.first() == Some(&Tag::Double(3.5)))
    );
    assert!(matches!(get(&guest, "playerGameType"), Some(Tag::Int(3))));
    std::fs::remove_dir_all(&dir).unwrap();
}
