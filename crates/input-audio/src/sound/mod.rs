//! Vanilla 1.8.9 `SoundHandler` port: `sounds.json` events, category volumes, distance
//! attenuation, local block sounds and the music ticker, played through rodio.
//!
//! Skipped versus vanilla: streaming of `.ogg` files from the jar (assets are read from the
//! launcher's `assets/objects`). Sources are panned by the listener basis (eye and look vector).
pub mod blocks;
pub mod index;
pub mod music;

use blocks::{effect_sound, wire_pitch, BlockSound};
use index::{Category, Pack, SoundIndex};
use music::MusicTicker;
use rodio::source::ChannelVolume;
use rodio::{Decoder, DeviceSinkBuilder, MixerDeviceSink, Player, Source};
use std::collections::HashMap;
use std::path::Path;

fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// Left and right gains of a source: the pan is the source direction on the listener's right
/// axis, `look x up` (the OpenAL basis `updateListenerPosition` sets). Centered gives 1 and 1.
fn pan_gains(eye: [f64; 3], look: [f64; 3], src: [f64; 3]) -> [f32; 2] {
    let (rx, rz) = (-look[2], look[0]);
    let rn = rx.hypot(rz);
    let d = distance(eye, src);
    if rn < 1e-6 || d < 1e-6 {
        return [1.0, 1.0];
    }
    let pan = (((src[0] - eye[0]) * rx + (src[2] - eye[2]) * rz) / (rn * d)).clamp(-1.0, 1.0);
    [
        (1.0 - pan).sqrt().min(1.0) as f32,
        (1.0 + pan).sqrt().min(1.0) as f32,
    ]
}

/// `ItemRecord.recordName` for item ids 2256.., the `records.<name>` sound events.
const RECORDS: [&str; 12] = [
    "13", "cat", "blocks", "chirp", "far", "mall", "mellohi", "stal", "strad", "ward", "11", "wait",
];

/// `ItemRecord.recordName` of a record item id, or `None` for any other item.
pub fn record_name(item: i32) -> Option<&'static str> {
    usize::try_from(item - 2256)
        .ok()
        .and_then(|i| RECORDS.get(i))
        .copied()
}

/// Vanilla caps concurrent non-stream sounds at 28.
const MAX_SOUNDS: usize = 28;

pub struct Sound {
    index: SoundIndex,
    sink: MixerDeviceSink,
    players: Vec<Player>,
    music: Option<Player>,
    /// Jukebox records by block position, with their category-free gain base (`volume * variant`).
    records: HashMap<[i32; 3], (Player, f32)>,
    ticker: MusicTicker,
    volumes: HashMap<Category, f32>,
    listener: [f64; 3],
    look: [f64; 3],
    rng: u32,
}

impl Sound {
    /// Variants with no pack or asset file, named `ns:name` or in a non-`minecraft` domain; the engine writes them to its log.
    pub fn dropped(&self) -> &[String] {
        &self.index.dropped
    }

    /// `minecraft_dir` is the launcher dir holding `assets/`. Fails when assets or an output device are missing.
    /// `packs` are the selected resource packs, top first.
    pub fn new(minecraft_dir: &Path, version: &str, packs: &[Pack]) -> Result<Self, String> {
        let index = SoundIndex::load(minecraft_dir, version, packs)?;
        let mut sink = DeviceSinkBuilder::open_default_sink().map_err(|e| e.to_string())?;
        sink.log_on_drop(false);
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(1, |d| d.subsec_nanos() | 1);
        let mut s = Self {
            index,
            sink,
            players: Vec::new(),
            music: None,
            records: HashMap::new(),
            ticker: MusicTicker::new(seed),
            volumes: Category::ALL.iter().map(|c| (*c, 1.0)).collect(),
            listener: [0.0; 3],
            look: [0.0, 0.0, 1.0],
            rng: seed,
        };
        // Vanilla default: music slider at 100% is shipped as 1.0; keep it.
        s.volumes.insert(Category::Music, 1.0);
        Ok(s)
    }

    fn rand(&mut self) -> u32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        self.rng
    }

    /// A uniform float in `[0, 1)`, for callers that draw a pitch or volume like `Random.nextFloat`.
    pub fn roll(&mut self) -> f32 {
        (self.rand() >> 8) as f32 / (1u32 << 24) as f32
    }

    /// `rand.nextFloat() - rand.nextFloat()`: the pitch jitter of vanilla entity sounds, in -1..1.
    pub fn rand_diff(&mut self) -> f32 {
        self.roll() - self.roll()
    }

    /// `SoundEngine.updateListenerPosition`: the eye position and the look vector.
    pub fn set_listener(&mut self, eye: [f64; 3], look: [f64; 3]) {
        self.listener = eye;
        self.look = look;
    }

    /// Slider value 0.0..=1.0, as `options.txt` `soundCategory_*`.
    pub fn set_volume(&mut self, cat: Category, v: f32) {
        self.volumes.insert(cat, v.clamp(0.0, 1.0));
        if cat == Category::Music || cat == Category::Master {
            let gain = self.gain(Category::Music);
            match &self.music {
                Some(p) if gain > 0.0 => p.set_volume(gain),
                Some(p) => {
                    p.stop();
                    self.music = None;
                }
                None => {}
            }
        }
    }

    pub fn volume(&self, cat: Category) -> f32 {
        self.volumes[&cat]
    }

    fn gain(&self, cat: Category) -> f32 {
        let master = self.volumes[&Category::Master];
        if cat == Category::Master {
            master
        } else {
            master * self.volumes[&cat]
        }
    }

    /// Plays `event`; `at` is a world position, `None` is a non-positional (UI) sound.
    pub fn play(&mut self, event: &str, at: Option<[f64; 3]>, volume: f32, pitch: f32) {
        let roll = self.rand();
        let Some(ev) = self.index.event(event) else {
            return;
        };
        let Some(v) = ev.pick(roll) else { return };
        let mut gain = (volume * v.volume).clamp(0.0, 1.0) * self.gain(ev.category);
        let mut pan = None;
        if let Some(p) = at {
            // Vanilla: linear falloff over 16 blocks, scaled by volume when above 1.
            let range = 16.0 * f64::from(volume.max(1.0));
            let d = distance(self.listener, p);
            if d >= range {
                return;
            }
            gain *= (1.0 - d / range) as f32;
            pan = Some(pan_gains(self.listener, self.look, p));
        }
        if gain <= 0.0 {
            return;
        }
        self.players.retain(|p| !p.empty());
        if self.players.len() >= MAX_SOUNDS {
            return;
        }
        let Some(file) = v.file.read() else {
            return;
        };
        let Ok(dec) = Decoder::try_from(file) else {
            return;
        };
        let player = Player::connect_new(self.sink.mixer());
        player.set_volume(gain);
        let src = dec.speed((pitch * v.pitch).clamp(0.5, 2.0));
        match pan {
            Some([l, r]) => player.append(ChannelVolume::new(src, vec![l, r])),
            None => player.append(src),
        }
        self.players.push(player);
    }

    /// Server `SoundEffect` (0x29): `x/y/z` are fixed-point (eighths of a block).
    pub fn play_packet(&mut self, name: &str, x: i32, y: i32, z: i32, volume: f32, pitch: u8) {
        let p = [f64::from(x) / 8.0, f64::from(y) / 8.0, f64::from(z) / 8.0];
        self.play(name, Some(p), volume, wire_pitch(pitch));
    }

    /// UI click and other non-positional sounds.
    pub fn play_ui(&mut self, event: &str) {
        self.play(event, None, 1.0, 1.0);
    }

    /// The Super Secret Settings click: a random sound of the animal, block, mob, player and
    /// weather categories, as `PositionedSoundRecord.create(sound, 0.5f)` (volume 0.25, pitch 0.5).
    pub fn play_super_secret(&mut self) {
        use Category::{Block, Hostile, Neutral, Player, Weather};
        let roll = self.rand();
        let Some(name) = self
            .index
            .random_in(&[Neutral, Block, Hostile, Player, Weather], roll)
            .map(str::to_owned)
        else {
            return;
        };
        self.play(&name, None, 0.25, 0.5);
    }

    pub fn step(&mut self, block_id: u16, at: [f64; 3]) {
        let (e, v, p) = BlockSound::of(block_id).step();
        self.play(&e, Some(at), v, p);
    }

    /// Landing after a fall: the step sound at half volume and three quarters pitch (`takeFallDamage`).
    pub fn land(&mut self, block_id: u16, at: [f64; 3]) {
        let (e, v, p) = BlockSound::of(block_id).step();
        self.play(&e, Some(at), v * 0.5, p * 0.75);
    }

    /// Dig hit while breaking a block; the caller fires it every 4 ticks.
    pub fn dig_hit(&mut self, block_id: u16, at: [f64; 3]) {
        let (e, v, p) = BlockSound::of(block_id).dig_hit();
        self.play(&e, Some(at), v, p);
    }

    /// Local break (aux effect 2001) and place share this sound.
    pub fn dig(&mut self, block_id: u16, at: [f64; 3]) {
        let (e, v, p) = BlockSound::of(block_id).dig();
        self.play(&e, Some(at), v, p);
    }

    /// Server `Effect` (0x28) with its block position.
    pub fn play_effect(&mut self, id: i32, data: i32, at: [f64; 3]) {
        if id == 2001 {
            return self.dig((data & 0xfff) as u16, at);
        }
        let r = (self.rand() >> 8) as f32 / (1u32 << 24) as f32;
        let r2 = (self.rand() >> 8) as f32 / (1u32 << 24) as f32;
        if let Some((e, v, p)) = effect_sound(id, r, r2) {
            self.play(e, Some(at), v, p);
        }
    }

    /// `RenderGlobal.playRecord`: stops the record at `pos`, then starts `item`'s record there
    /// (volume 4, so linear falloff over 64 blocks). `item` is the `Effect` 1005 data: an item id.
    pub fn play_record(&mut self, pos: [i32; 3], item: i32) {
        if let Some((p, _)) = self.records.remove(&pos) {
            p.stop();
        }
        let Some(name) = record_name(item) else {
            return;
        };
        let roll = self.rand();
        let Some(ev) = self.index.event(&format!("records.{name}")) else {
            return;
        };
        let Some(v) = ev.pick(roll) else { return };
        let Some(file) = v.file.read() else {
            return;
        };
        let Ok(dec) = Decoder::try_from(file) else {
            return;
        };
        let player = Player::connect_new(self.sink.mixer());
        player.append(dec);
        self.records.insert(pos, (player, v.volume));
        self.update_records();
    }

    /// OpenAL re-evaluates a playing source's distance gain every frame; do the same for records.
    fn update_records(&mut self) {
        self.records.retain(|_, (p, _)| !p.empty());
        let gain = self.gain(Category::Record);
        for (pos, (p, base)) in &self.records {
            let at = pos.map(f64::from);
            let falloff = (1.0 - distance(self.listener, at) / 64.0).max(0.0) as f32;
            p.set_volume(base.min(1.0) * gain * falloff);
        }
    }

    /// `SoundManager.stopAllSounds`, called by `Minecraft.loadWorld`: world sounds and music end.
    pub fn stop_all(&mut self) {
        for p in self.players.drain(..) {
            p.stop();
        }
        if let Some(p) = self.music.take() {
            p.stop();
        }
        for (p, _) in self.records.drain().map(|(_, r)| r) {
            p.stop();
        }
    }

    /// Call once per game tick (20 Hz).
    pub fn tick(&mut self, in_world: bool) {
        self.update_records();
        if self.music.as_ref().is_some_and(Player::empty) {
            self.music = None;
        }
        let roll = self.rand();
        let tick = self.ticker.tick(in_world, self.music.is_some(), roll);
        if tick.stop {
            if let Some(p) = self.music.take() {
                p.stop();
            }
        }
        let Some(event) = tick.start else {
            return;
        };
        // `SoundManager.playSound` skips a zero-volume sound; the ticker has already rearmed its gap.
        if self.gain(Category::Music) <= 0.0 {
            return;
        }
        let pick = self.rand();
        let Some(v) = self.index.event(event).and_then(|e| e.pick(pick)) else {
            return;
        };
        let Some(file) = v.file.read() else {
            return;
        };
        let Ok(dec) = Decoder::try_from(file) else {
            return;
        };
        let player = Player::connect_new(self.sink.mixer());
        player.set_volume(self.gain(Category::Music) * v.volume);
        player.append(dec);
        self.music = Some(player);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_on_the_right_has_the_higher_right_gain() {
        // Yaw 0 faces +z; the player's right is -x.
        let [l, r] = pan_gains([0.0; 3], [0.0, 0.0, 1.0], [-4.0, 0.0, 0.0]);
        assert!(r > l);
        let [l, r] = pan_gains([0.0; 3], [0.0, 0.0, 1.0], [4.0, 0.0, 0.0]);
        assert!(l > r);
        assert_eq!(
            pan_gains([0.0; 3], [0.0, 0.0, 1.0], [0.0, 0.0, 4.0]),
            [1.0, 1.0]
        );
    }

    #[test]
    fn distance_is_from_the_eye() {
        assert_eq!(distance([0.0, 1.62, 0.0], [0.0, 1.62, 3.0]), 3.0);
    }
}
