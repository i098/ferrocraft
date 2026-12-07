//! Integrated server tick loop, ported from vanilla 1.8.9 `MinecraftServer.run` and the
//! world-info part of `WorldServer.tick` (total time, day time, weather timers).
//!
//! `Server::start` loads `level.dat` and every region of an existing world on a new thread, ticks
//! it at 20 TPS and saves it on pause and on `Server::stop`. `Server::connect` adds a client through
//! an in-process channel (see [`players`]). Chunks stay as region NBT bytes; a `flat` world
//! generates its missing chunks. No other world generation, block ticks or entities yet.

mod column;
mod lan;
mod players;

pub use players::LocalChannel;

use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use ferrocraft_protocol::{
    nbt::{Compound, Nbt, Tag},
    Reader, Wire,
};
use flate2::{read::GzDecoder, write::GzEncoder, Compression};

use crate::region::Region;
use players::{Player, Seen};

/// `MinecraftServer.run` ticks once per 50 ms.
const TICK_MS: u64 = 50;
/// `MinecraftServer.run` drops the backlog over 2 s ("Can't keep up!").
const MAX_BEHIND_MS: u64 = 2000;

fn bad(msg: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg)
}

/// `java.util.Random`, as `World.rand` uses it for the weather timers.
struct JavaRandom(u64);

impl JavaRandom {
    const MUL: u64 = 0x5DEE_CE66D;
    const MASK: u64 = (1 << 48) - 1;

    fn new(seed: u64) -> Self {
        Self((seed ^ Self::MUL) & Self::MASK)
    }

    fn next(&mut self, bits: u32) -> i32 {
        self.0 = (self.0.wrapping_mul(Self::MUL).wrapping_add(0xB)) & Self::MASK;
        (self.0 >> (48 - bits)) as i32
    }

    fn next_int(&mut self, bound: i32) -> i32 {
        if (bound as u32).is_power_of_two() {
            return ((i64::from(bound) * i64::from(self.next(31))) >> 31) as i32;
        }
        loop {
            let bits = self.next(31);
            let val = bits % bound;
            if bits - val + (bound - 1) >= 0 {
                return val;
            }
        }
    }
}

/// `level.dat`: the root compound, with its `Data` compound taken out for direct access.
struct LevelInfo {
    nbt: Nbt,
    /// Index of `Data` in `nbt.root`; its slot holds an empty compound until `write`.
    data_at: usize,
    data: Compound,
}

impl LevelInfo {
    fn read(gz: &[u8]) -> io::Result<Self> {
        let mut raw = Vec::new();
        GzDecoder::new(gz).read_to_end(&mut raw)?;
        let mut nbt =
            Nbt::read(&mut Reader::new(&raw)).map_err(|e| bad(format!("level.dat: {e:?}")))?;
        let Some((data_at, Tag::Compound(data))) = nbt
            .root
            .iter_mut()
            .enumerate()
            .find(|(_, (k, _))| k == "Data")
            .map(|(i, (_, t))| (i, std::mem::replace(t, Tag::Compound(Vec::new()))))
        else {
            return Err(bad("level.dat: no Data compound".into()));
        };
        Ok(Self { nbt, data_at, data })
    }

    fn write(&mut self) -> io::Result<Vec<u8>> {
        self.nbt.root[self.data_at].1 = Tag::Compound(std::mem::take(&mut self.data));
        let mut raw = Vec::new();
        self.nbt.write(&mut raw);
        let slot = &mut self.nbt.root[self.data_at].1;
        if let Tag::Compound(data) = std::mem::replace(slot, Tag::Compound(Vec::new())) {
            self.data = data;
        }
        let mut enc = GzEncoder::new(Vec::new(), Compression::default());
        enc.write_all(&raw)?;
        enc.finish()
    }

    fn get(&self, key: &str) -> Option<&Tag> {
        self.data.iter().find(|(k, _)| k == key).map(|(_, t)| t)
    }

    fn long(&self, key: &str) -> i64 {
        match self.get(key) {
            Some(Tag::Long(v)) => *v,
            _ => 0,
        }
    }

    fn int(&self, key: &str) -> i32 {
        match self.get(key) {
            Some(Tag::Int(v)) => *v,
            _ => 0,
        }
    }

    fn flag(&self, key: &str) -> bool {
        matches!(self.get(key), Some(Tag::Byte(v)) if *v != 0)
    }

    /// `GameRules.getBoolean`: a missing rule is true for `doDaylightCycle`.
    fn daylight_cycle(&self) -> bool {
        match self.get("GameRules") {
            Some(Tag::Compound(rules)) => !matches!(
                rules.iter().find(|(k, _)| k == "doDaylightCycle"),
                Some((_, Tag::String(v))) if v != "true"
            ),
            _ => true,
        }
    }

    fn get_mut(&mut self, key: &str) -> Option<&mut Tag> {
        self.data.iter_mut().find(|(k, _)| k == key).map(|(_, t)| t)
    }

    fn set(&mut self, key: &str, tag: Tag) {
        set(&mut self.data, key, tag);
    }
}

/// `NBTTagCompound.setTag`: replace the tag of `key`, else add it.
fn set(c: &mut Compound, key: &str, tag: Tag) {
    match c.iter_mut().find(|(k, _)| k == key) {
        Some(slot) => slot.1 = tag,
        None => c.push((key.to_owned(), tag)),
    }
}

/// The time and weather state that `WorldServer.tick` changes each tick.
struct World {
    dir: PathBuf,
    info: LevelInfo,
    regions: Vec<(PathBuf, Region)>,
    rand: JavaRandom,
    total_time: i64,
    day_time: i64,
    daylight_cycle: bool,
    clear_weather_time: i32,
    rain_time: i32,
    raining: bool,
    thunder_time: i32,
    thundering: bool,
}

impl World {
    fn load(dir: &Path) -> io::Result<Self> {
        let info = LevelInfo::read(&fs::read(dir.join("level.dat"))?)?;
        let mut regions = Vec::new();
        let region_dir = dir.join("region");
        if region_dir.is_dir() {
            for entry in fs::read_dir(&region_dir)? {
                let path = entry?.path();
                if path.extension().is_some_and(|e| e == "mca") {
                    // shortcut: every region stays in memory, upgrade to on-demand chunk loading when
                    // the server loads chunks around players (step 4).
                    let region = Region::read(&fs::read(&path)?).map_err(|e| {
                        io::Error::new(e.kind(), format!("{}: {e}", path.display()))
                    })?;
                    regions.push((path, region));
                }
            }
        }
        let seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos() as u64);
        Ok(Self {
            dir: dir.to_owned(),
            total_time: info.long("Time"),
            day_time: info.long("DayTime"),
            daylight_cycle: info.daylight_cycle(),
            clear_weather_time: info.int("clearWeatherTime"),
            rain_time: info.int("rainTime"),
            raining: info.flag("raining"),
            thunder_time: info.int("thunderTime"),
            thundering: info.flag("thundering"),
            info,
            regions,
            rand: JavaRandom::new(seed),
        })
    }

    /// `World.updateWeather` (overworld timers only), then the time step of `WorldServer.tick`.
    fn tick(&mut self) {
        if self.clear_weather_time > 0 {
            self.clear_weather_time -= 1;
            self.thunder_time = if self.thundering { 1 } else { 2 };
            self.rain_time = if self.raining { 1 } else { 2 };
        }
        let rand = &mut self.rand;
        step_timer(&mut self.thunder_time, &mut self.thundering, |on| {
            if on {
                rand.next_int(12000) + 3600
            } else {
                rand.next_int(168_000) + 12000
            }
        });
        step_timer(&mut self.rain_time, &mut self.raining, |on| {
            if on {
                rand.next_int(12000) + 12000
            } else {
                rand.next_int(168_000) + 12000
            }
        });
        self.total_time += 1;
        if self.daylight_cycle {
            self.day_time += 1;
        }
    }

    /// `SaveHandler.saveWorldInfo` (level.dat_new, level.dat_old, rename) and the region writes.
    fn save(&mut self) -> io::Result<()> {
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64);
        let info = &mut self.info;
        info.set("Time", Tag::Long(self.total_time));
        info.set("DayTime", Tag::Long(self.day_time));
        info.set("clearWeatherTime", Tag::Int(self.clear_weather_time));
        info.set("rainTime", Tag::Int(self.rain_time));
        info.set("raining", Tag::Byte(i8::from(self.raining)));
        info.set("thunderTime", Tag::Int(self.thunder_time));
        info.set("thundering", Tag::Byte(i8::from(self.thundering)));
        info.set("LastPlayed", Tag::Long(now_ms));
        for (path, region) in &self.regions {
            let tmp = path.with_extension("mca.tmp");
            fs::write(&tmp, region.write()?)?;
            fs::rename(&tmp, path)?;
        }
        let (new, cur, old) = (
            self.dir.join("level.dat_new"),
            self.dir.join("level.dat"),
            self.dir.join("level.dat_old"),
        );
        fs::write(&new, info.write()?)?;
        if old.exists() {
            fs::remove_file(&old)?;
        }
        if cur.exists() {
            fs::rename(&cur, &old)?;
        }
        fs::rename(&new, &cur)
    }
}

/// What the tick loop did, returned by `Server::stop`.
#[derive(Clone, Debug)]
pub struct Stats {
    pub ticks: u64,
    pub elapsed: Duration,
    /// The longest single tick.
    pub max_tick: Duration,
    pub chunks: usize,
    pub start_time: i64,
    pub end_time: i64,
}

impl Stats {
    pub fn tps(&self) -> f64 {
        self.ticks as f64 / self.elapsed.as_secs_f64()
    }
}

/// A running integrated server thread.
pub struct Server {
    running: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    thread: thread::JoinHandle<io::Result<Stats>>,
    joins: mpsc::Sender<Player>,
    lans: mpsc::Sender<lan::Lan>,
    /// `level.dat` `LevelName`, for the LAN announcement.
    level_name: String,
    /// `IntegratedServer.getPublic`: open to LAN.
    public: bool,
}

/// The new connections that the server thread takes in each tick.
struct Inbox {
    joins: mpsc::Receiver<Player>,
    lans: mpsc::Receiver<lan::Lan>,
}

impl Server {
    /// Loads the world in `dir` on a new thread and starts ticking. Returns after the load, so a
    /// bad world is an error here and nothing is saved.
    pub fn start(dir: impl Into<PathBuf>) -> io::Result<Self> {
        let dir = dir.into();
        let running = Arc::new(AtomicBool::new(true));
        let paused = Arc::new(AtomicBool::new(false));
        let (loaded, wait) = mpsc::channel();
        let (joins, joined) = mpsc::channel();
        let (lans, lan_rx) = mpsc::channel();
        let inbox = Inbox {
            joins: joined,
            lans: lan_rx,
        };
        let (flag, pause) = (Arc::clone(&running), Arc::clone(&paused));
        let thread = thread::Builder::new()
            .name("Server thread".into())
            .spawn(move || {
                let gone = |_| io::Error::other("Server::start stopped waiting for the load");
                let mut world = match World::load(&dir) {
                    Ok(w) => {
                        let name = match w.info.get("LevelName") {
                            Some(Tag::String(s)) => s.clone(),
                            _ => String::new(),
                        };
                        loaded.send(Ok(name)).map_err(gone)?;
                        w
                    }
                    Err(e) => {
                        loaded.send(Err(e)).map_err(gone)?;
                        return Err(io::Error::other("world load failed"));
                    }
                };
                run(&mut world, &flag, &pause, &inbox)
            })?;
        match wait.recv() {
            Ok(Ok(level_name)) => Ok(Self {
                running,
                paused,
                thread,
                joins,
                lans,
                level_name,
                public: false,
            }),
            Ok(Err(e)) => Err(e),
            Err(_) => Err(io::Error::other("server thread ended during load")),
        }
    }

    /// `NetworkManager.provideLocalClient`: a new client connection, logged in and sent the
    /// chunks within `view` chunks of the player on the next ticks.
    pub fn connect(&self, view: i32) -> io::Result<LocalChannel> {
        let (to_server, from_client) = mpsc::channel();
        let (to_client, from_server) = mpsc::channel();
        self.joins
            .send(Player::new(to_client, from_client, view))
            .map_err(|_| io::Error::other("server thread ended"))?;
        Ok(LocalChannel {
            to_server,
            from_server,
        })
    }

    /// `IntegratedServer.shareToLAN`: listen on a free port, announce `<host> - <world>` on the
    /// LAN and give new players `game_type`. Returns the port.
    // shortcut: `allowCommands` is not kept, as the server has no commands yet.
    pub fn open_to_lan(&mut self, host: &str, game_type: i32, view: i32) -> io::Result<u16> {
        let lan = lan::Lan::open(&format!("{host} - {}", self.level_name), game_type, view)?;
        let port = lan.port()?;
        self.lans
            .send(lan)
            .map_err(|_| io::Error::other("server thread ended"))?;
        self.public = true;
        Ok(port)
    }

    /// `IntegratedServer.getPublic`.
    pub fn is_public(&self) -> bool {
        self.public
    }

    /// `IntegratedServer.isGamePaused`: the client's `Minecraft.isGamePaused`, read each tick.
    pub fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::Release);
    }

    /// Stops the loop after the current tick, saves the world and returns the stats.
    pub fn stop(self) -> io::Result<Stats> {
        self.running.store(false, Ordering::Release);
        self.thread
            .join()
            .map_err(|_| io::Error::other("server thread panicked"))?
    }
}

/// `MinecraftServer.run`: catch up in 50 ms steps, sleep the rest of the step.
fn run(
    world: &mut World,
    running: &AtomicBool,
    paused: &AtomicBool,
    inbox: &Inbox,
) -> io::Result<Stats> {
    let start = Instant::now();
    let start_time = world.day_time;
    let (mut ticks, mut max_tick) = (0u64, Duration::ZERO);
    let mut last = Instant::now();
    let mut behind = 0u64;
    let mut players: Vec<Player> = Vec::new();
    let mut lan: Option<lan::Lan> = None;
    let mut next_id = 1;
    let mut was_paused = false;
    while running.load(Ordering::Acquire) {
        let now = Instant::now();
        behind += (now.duration_since(last).as_millis() as u64).min(MAX_BEHIND_MS);
        last = now;
        while behind > TICK_MS {
            behind -= TICK_MS;
            if skip_paused(world, &players, paused, &mut was_paused) {
                continue;
            }
            let t = Instant::now();
            world.tick();
            take_in(inbox, &mut lan, &mut players, &mut next_id);
            network_tick(world, &mut players);
            ticks += 1;
            max_tick = max_tick.max(t.elapsed());
        }
        thread::sleep(Duration::from_millis(TICK_MS.saturating_sub(behind).max(1)));
    }
    let elapsed = start.elapsed();
    save(world, &players)?;
    Ok(Stats {
        ticks,
        elapsed,
        max_tick,
        chunks: world
            .regions
            .iter()
            .map(|(_, r)| {
                (0..32)
                    .flat_map(|z| (0..32).map(move |x| (x, z)))
                    .filter(|&(x, z)| r.chunk(x, z).is_some())
                    .count()
            })
            .sum(),
        start_time,
        end_time: world.day_time,
    })
}

/// `IntegratedServer.tick`: a paused game skips the tick; the first paused tick saves.
fn skip_paused(world: &mut World, players: &[Player], paused: &AtomicBool, was: &mut bool) -> bool {
    let now = paused.load(Ordering::Acquire);
    if now && !*was {
        if let Err(e) = save(world, players) {
            eprintln!("Couldn't save the world on pause: {e}");
        }
    }
    *was = now;
    now
}

/// `NetworkSystem.networkTick`: the new local and LAN connections get the next entity ids.
fn take_in(
    inbox: &Inbox,
    lan: &mut Option<lan::Lan>,
    players: &mut Vec<Player>,
    next_id: &mut i32,
) {
    if let Some(l) = inbox.lans.try_iter().last() {
        *lan = Some(l);
    }
    let mut fresh: Vec<Player> = inbox.joins.try_iter().collect();
    if let Some(l) = lan {
        l.tick(&mut fresh);
    }
    for mut p in fresh {
        p.eid = *next_id;
        *next_id += 1;
        players.push(p);
    }
}

/// `NetworkSystem.networkTick`: a failed connection drops only that player, and
/// `playerLoggedOut` keeps its position for the next save. Then each client gets the moves of
/// the players as they stood at the start of the tick.
fn network_tick(world: &mut World, players: &mut Vec<Player>) {
    let seen: Vec<Seen> = players.iter().filter_map(Player::seen).collect();
    players.retain_mut(|p| {
        match p
            .tick(world, seen.len())
            .and_then(|()| p.sync_others(&seen))
        {
            Ok(()) => true,
            Err(e) => {
                eprintln!("A player lost connection: {e}");
                p.save(world);
                false
            }
        }
    });
}

/// `saveAllPlayerData`, then `saveAllWorlds`.
fn save(world: &mut World, players: &[Player]) -> io::Result<()> {
    for p in players {
        p.save(world);
    }
    world.save()
}

/// One `updateWeather` timer: reroll at zero, else count down and toggle the flag on reaching zero.
fn step_timer(timer: &mut i32, flag: &mut bool, reroll: impl FnOnce(bool) -> i32) {
    if *timer <= 0 {
        *timer = reroll(*flag);
    } else {
        *timer -= 1;
        if *timer <= 0 {
            *flag = !*flag;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn java_random_matches_vanilla() {
        // `new java.util.Random(42).nextInt(168000)` and `nextInt(12000)` (non-power-of-two path),
        // then `nextInt(16)` (power-of-two path).
        let mut r = JavaRandom::new(42);
        assert_eq!(r.next_int(168_000), 31130);
        assert_eq!(r.next_int(12000), 8763);
        assert_eq!(r.next_int(16), 10);
    }

    #[test]
    fn weather_timers_count_down_and_toggle() {
        let mut w = World {
            dir: PathBuf::new(),
            info: LevelInfo {
                nbt: Nbt {
                    name: String::new(),
                    root: vec![("Data".into(), Tag::Compound(Vec::new()))],
                },
                data_at: 0,
                data: Vec::new(),
            },
            regions: Vec::new(),
            rand: JavaRandom::new(1),
            total_time: 0,
            day_time: 0,
            daylight_cycle: false,
            clear_weather_time: 0,
            rain_time: 2,
            raining: false,
            thunder_time: 0,
            thundering: false,
        };
        w.tick();
        assert_eq!((w.rain_time, w.raining), (1, false));
        assert!(
            (12000..180_000).contains(&w.thunder_time),
            "thunder timer reset"
        );
        w.tick();
        assert_eq!((w.rain_time, w.raining), (0, true));
        w.tick();
        assert!(
            (12000..24000).contains(&w.rain_time),
            "rain timer reset while raining"
        );
        assert_eq!(
            (w.total_time, w.day_time),
            (3, 0),
            "doDaylightCycle false keeps DayTime"
        );
    }
}
