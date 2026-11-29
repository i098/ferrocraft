//! `BossStatus` and `GameRenderer.skyDarkness`: a Wither or Ender Dragon that a frame draws sets the boss bar,
//! and a drawn Wither darkens the lightmap and the fog colour.

use super::debug_overlay::entity_in_view;
use super::App;
use render::{Camera, EntityDraw};
use world::entities::Kind;

/// The darkness and its value one tick ago.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct SkyDarkness {
    now: f32,
    last: f32,
    /// `BossStatus.hasColorModifier`: set by a drawn boss, cleared by the tick.
    modifier: bool,
    /// The boss that the frames since the last tick drew last (`BossStatus.bossName` and `healthScale`).
    boss: Option<i32>,
}

impl SkyDarkness {
    /// `BossStatus.setBossStatus`, called by `RenderWither` (`colors` true) and `RenderDragon` (false) per drawn frame.
    fn see(&mut self, id: i32, colors: bool) {
        self.boss = Some(id);
        self.modifier = colors;
    }

    /// `GameRenderer.tick`: +0.05 (to 1.0) while a drawn boss sets `hasColorModifier`, else -0.0125. Returns the
    /// boss that was drawn since the last tick.
    fn tick(&mut self) -> Option<i32> {
        self.last = self.now;
        if std::mem::take(&mut self.modifier) {
            self.now = (self.now + 0.05).min(1.0);
        } else if self.now > 0.0 {
            self.now -= 0.0125;
        }
        self.boss.take()
    }

    /// `updateLightmap` and `updateFogColor`: the value is used only while the current one is positive.
    pub(super) fn at(&self, partial: f32) -> f32 {
        if self.now > 0.0 {
            self.last + (self.now - self.last) * partial
        } else {
            0.0
        }
    }
}

impl App {
    /// `RenderManager.shouldRender` for the Wither (id 64) and the Ender Dragon (id 63): only one that is in range,
    /// in a visible section and in the frustum reaches its renderer. `draws` hold one entry per entity of the world.
    pub(super) fn see_bosses(&mut self, cam: &Camera, draws: &[EntityDraw]) {
        let boss = |k: Kind| matches!(k, Kind::Mob(63 | 64));
        if !self.game.entities.iter().any(|e| boss(e.kind)) {
            return;
        }
        let feet = (
            cam.pos[0].floor() as i32 >> 4,
            cam.pos[2].floor() as i32 >> 4,
        );
        let Some((sections, frustum)) = self.view_sections(cam, feet) else {
            return;
        };
        let seen: Vec<(i32, bool)> = self
            .game
            .entities
            .iter()
            .zip(draws)
            .filter(|(e, d)| boss(e.kind) && entity_in_view(d, cam.pos, &sections, &frustum))
            .map(|(e, _)| (e.id, e.kind == Kind::Mob(64)))
            .collect();
        for (id, colors) in seen {
            self.sky_darkness.see(id, colors);
        }
    }

    /// One tick: the darkness follows the bosses drawn since the last one, and the last of them sets the bar.
    pub(super) fn boss_tick(&mut self) {
        let Some(id) = self.sky_darkness.tick() else {
            return;
        };
        let bar = self.game.entities.get(id).and_then(|e| {
            let (default, max) = match e.kind {
                Kind::Mob(64) => ("Wither", 300.0),
                Kind::Mob(63) => ("Ender Dragon", 200.0),
                _ => return None,
            };
            let name = e.name.clone().unwrap_or_else(|| default.into());
            Some((name, (e.health? / max).clamp(0.0, 1.0)))
        });
        if let Some((name, ratio)) = bar {
            self.hud.set_boss(name, ratio);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::SkyDarkness;

    #[test]
    fn a_wither_reaches_full_darkness_in_20_ticks_and_clears_in_80() {
        let mut d = SkyDarkness::default();
        (0..20).for_each(|_| {
            d.see(1, true);
            d.tick();
        });
        assert_eq!(d.at(1.0), 1.0);
        (0..79).for_each(|_| {
            d.tick();
        });
        assert!(d.at(1.0) > 0.0);
        d.tick();
        assert!(d.at(1.0) < 1e-5, "{}", d.at(1.0));
        d.tick();
        assert_eq!(d.at(1.0), 0.0);
    }

    #[test]
    fn the_value_is_interpolated_with_the_partial_tick() {
        let mut d = SkyDarkness::default();
        d.see(1, true);
        d.tick();
        d.see(1, true);
        d.tick();
        assert!((d.at(0.5) - 0.075).abs() < 1e-6);
    }

    #[test]
    fn a_boss_that_no_frame_drew_sets_no_bar_and_the_darkness_fades() {
        let mut d = SkyDarkness::default();
        d.see(7, true);
        assert_eq!(d.tick(), Some(7));
        assert_eq!(d.tick(), None);
        assert!((d.at(1.0) - 0.0375).abs() < 1e-6);
        d.see(9, false);
        d.tick();
        assert!(
            (d.at(1.0) - 0.025).abs() < 1e-6,
            "a dragon sets no colour modifier"
        );
    }
}
