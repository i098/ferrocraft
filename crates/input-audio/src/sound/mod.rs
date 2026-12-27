//! Vanilla 1.8.9 `SoundHandler` port: `sounds.json` events, category volumes, distance
//! attenuation, local block sounds and the music ticker, played through rodio.
//!
//! Skipped versus vanilla: streaming of `.ogg` files from the jar (assets are read from the
//! launcher's `assets/objects`). Mono sources are panned by the listener basis (eye and look
//! vector); stereo sources keep their channels, as OpenAL Soft plays them.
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

/// Left and right gains of a mono source, as OpenAL Soft 1.15.1 (`CalcSourceParams`, no HRTF)
/// in the listener basis vanilla sets: forward `look`, up `look` turned 90 degrees up, right
/// `look x up`. The horizontal part `h` of the unit direction pans with constant power between
/// speakers at -90 and +90 degrees; the vertical part adds `sqrt(1/2) * (1 - h)` to each channel.
fn pan_gains(eye: [f64; 3], look: [f64; 3], src: [f64; 3]) -> [f32; 2] {
    let ambient = std::f64::consts::FRAC_1_SQRT_2;
    let hn = look[0].hypot(look[2]);
    let d = distance(eye, src);
    // `look_vector` keeps a tiny horizontal part at pitch +-90, enough for the yaw.
    if hn == 0.0 || d <= f64::from(f32::EPSILON) {
        return [ambient as f32; 2];
    }
    let (fx, fz) = (look[0] / hn, look[2] / hn);
    let v = [
        (src[0] - eye[0]) / d,
        (src[1] - eye[1]) / d,
        (src[2] - eye[2]) / d,
    ];
    let x = -v[0] * fz + v[2] * fx;
    let z = v[0] * look[0] + v[1] * look[1] + v[2] * look[2];
    let h = x.hypot(z).min(1.0);
    // Behind the listener mirrors to the front: the pair of speakers wraps through the back.
    let a = 0.5 + x.atan2(z.abs()) / std::f64::consts::PI;
    let ambient = ambient * (1.0 - h);
    [
        ((1.0 - a).sqrt() * h).max(ambient) as f32,
        (a.sqrt() * h).max(ambient) as f32,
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

fn with_pan<S>(src: S, gains: [f32; 2]) -> Box<dyn Source + Send>
where
    S: Source<Item = rodio::Sample> + Send + 'static,
{
    if src.channels().get() == 1 {
        Box::new(ChannelVolume::new(src, vec![gains[0], gains[1]]))
    } else {
        Box::new(src)
    }
}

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
        let src = dec.speed((pitch * v.pitch).clamp(0.5, 2.0));
        let player = match pan {
            Some(gains) => self.start(with_pan(src, gains), gain),
            None => self.start(src, gain),
        };
        self.players.push(player);
    }

    /// A player already holding `src` at `volume` when the mixer gets it. The mixer reads the
    /// channel count of a new source for its first span: an empty player reports mono, so the first 512
    /// samples of a stereo source played as mono (a click and high-frequency noise at the start).
    fn start(&self, src: impl Source + Send + 'static, volume: f32) -> Player {
        let (player, out) = Player::new();
        player.set_volume(volume);
        player.append(src);
        self.sink.mixer().add(out);
        player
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
        let player = self.start(dec, 0.0);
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
        let player = self.start(dec, self.gain(Category::Music) * v.volume);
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
        let [l, r] = pan_gains([0.0; 3], [0.0, 0.0, 1.0], [0.0, 0.0, 4.0]);
        assert!((l - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-6 && l == r);
        // Behind on the right mirrors to front right: 45 degrees off the right speaker.
        let [l, r] = pan_gains([0.0; 3], [0.0, 0.0, 1.0], [-4.0, 0.0, -4.0]);
        assert!((r - 0.75f32.sqrt()).abs() < 1e-6 && (l - 0.5).abs() < 1e-6);
    }

    #[test]
    fn source_below_the_eye_while_looking_down_dips_like_openal() {
        // Vanilla 1.8.9, pitch 20, `note.harp` 0.12 below the eye: -6.64 dB versus gain 1.
        let p = 20f64.to_radians();
        let [l, r] = pan_gains([0.0; 3], [0.0, -p.sin(), p.cos()], [0.0, -0.12, 0.0]);
        assert!(l == r && (l - 0.4656).abs() < 0.01, "{l}");
    }

    #[test]
    fn distance_is_from_the_eye() {
        assert_eq!(distance([0.0, 1.62, 0.0], [0.0, 1.62, 3.0]), 3.0);
    }

    #[test]
    fn stereo_source_keeps_its_channels_without_pan_or_fold() {
        let stereo = rodio::buffer::SamplesBuffer::new(
            std::num::NonZero::new(2).unwrap(),
            std::num::NonZero::new(44_100).unwrap(),
            vec![0.8f32, -0.8, 0.5, -0.25],
        );
        let mut out = with_pan(stereo, [0.0, 1.0]);
        assert_eq!(out.channels().get(), 2);
        let samples: Vec<f32> = out.by_ref().take(4).collect();
        assert_eq!(samples, vec![0.8, -0.8, 0.5, -0.25]);
    }

    #[test]
    fn mono_source_is_panned_to_both_channels() {
        let mono = rodio::buffer::SamplesBuffer::new(
            std::num::NonZero::new(1).unwrap(),
            std::num::NonZero::new(44_100).unwrap(),
            vec![1.0f32, -0.5],
        );
        let mut out = with_pan(mono, [0.25, 1.0]);
        assert_eq!(out.channels().get(), 2);
        let samples: Vec<f32> = out.by_ref().take(4).collect();
        assert_eq!(samples, vec![0.25, 1.0, -0.125, -0.5]);
    }
}
