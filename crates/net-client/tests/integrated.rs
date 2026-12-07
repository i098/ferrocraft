//! The client logs in to the integrated server through its local channel and gets the world on disk.

use ferrocraft_net_client::{NetEvent, Session};
use ferrocraft_protocol::nbt::{Nbt, Tag};
use ferrocraft_protocol::Wire;
use flate2::{write::GzEncoder, Compression};
use std::io::Write;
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

fn make_world(dir: &std::path::Path) {
    std::fs::create_dir_all(dir.join("region")).unwrap();
    let data = vec![
        ("SpawnX".into(), Tag::Int(8)),
        ("SpawnY".into(), Tag::Int(64)),
        ("SpawnZ".into(), Tag::Int(8)),
        ("GameType".into(), Tag::Int(1)),
        ("DayTime".into(), Tag::Long(6000)),
    ];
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
    make_world(&dir);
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
