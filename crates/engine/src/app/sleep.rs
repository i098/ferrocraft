//! Sleeping in a bed: `GuiSleepMP` and the bed camera of `EntityRenderer.orientCamera`.

use super::App;
use gui::Button;
use render::Camera;

const BED: u16 = 26;

impl App {
    /// `EntityRenderer.renderHand`: first person, HUD shown, alive, not a spectator and not in bed.
    pub(super) fn hand_visible(&self) -> bool {
        !self.hide_hud
            && self.perspective == 0
            && self.game.player.is_some()
            && self.game.gamemode != 3
            && self.game.bed.is_none()
    }

    /// `Minecraft.runTick`: `GuiSleepMP` opens while the player sleeps and no screen is open, and
    /// closes when the player wakes.
    pub(super) fn sleep_tick(&mut self) {
        let sleeping = self.game.bed.is_some();
        if sleeping && self.input.chat_input().is_none() && !self.modal() {
            self.input.open_sleep_chat();
        } else if !sleeping && self.input.sleep_chat_open() {
            self.input.close_chat();
        }
    }

    /// `GuiSleepMP.wakeFromSleep`: `C0B` action 2 (`STOP_SLEEPING`); the screen stays until the server wakes the player.
    pub(super) fn leave_bed(&mut self) {
        let id = self.game.entity_id;
        let r = self.session_send(|s| s.entity_action(id, 2, 0));
        self.send_result(r);
    }

    /// `GuiSleepMP.initGui`: the "Leave Bed" button, while that screen is open.
    pub(super) fn leave_bed_button(&self) -> Option<Button> {
        let (w, h) = (self.ui.width, self.ui.height);
        self.input.sleep_chat_open().then(|| {
            let label = self.ui.texts.tr("multiplayer.stopSleeping");
            Button::new(1, w / 2 - 100, h - 40, 200, 20, label)
        })
    }

    /// `GuiScreen.mouseClicked` on the "Leave Bed" button. True when the click is used up.
    pub(super) fn leave_bed_click(&mut self) -> bool {
        let (mx, my) = self.gui_cursor();
        if !self.leave_bed_button().is_some_and(|b| b.pressed(mx, my)) {
            return false;
        }
        self.play_ui_sound("gui.button.press");
        self.leave_bed();
        true
    }

    /// `orientCamera` for a sleeping player; `None` while awake or when the view is another entity.
    pub(super) fn sleep_camera(&self, fov_deg: f32) -> Option<Camera> {
        let [x, y, z] = self.game.bed.filter(|_| self.game.camera.is_none())?;
        let (pos, yaw) = bed_view([x, y, z], self.game.store.get_block(x, y, z));
        Some(Camera {
            pos,
            yaw,
            pitch: 0.0,
            fov_deg,
            ..Camera::default()
        })
    }
}

/// The camera position and yaw in the bed at `pos` with block `state`.
/// `trySleep` puts the feet at `y + 0.6875`, pushed 0.4 towards the head by the bed `FACING`; gravity
/// then drops the 0.2 box onto the 0.5625 bed top, as `onLivingUpdate` still moves a sleeping player.
/// `orientCamera` adds 1 to the 0.2 eye height and moves 0.3 down: the eye is 0.9 over the feet.
/// Its yaw and pitch rotations cancel, which leaves only `rotate(facing * 90)` about y.
fn bed_view(pos: [i32; 3], state: u16) -> ([f64; 3], f32) {
    let [x, y, z] = pos.map(f64::from);
    let facing = (state >> 4 == BED).then_some(state & 3);
    let (dx, dz) = match facing {
        Some(0) => (0.5, 0.9),
        Some(1) => (0.1, 0.5),
        Some(2) => (0.5, 0.1),
        Some(3) => (0.9, 0.5),
        _ => (0.5, 0.5),
    };
    let yaw = f32::from(facing.unwrap_or(0)) * 90.0 - 180.0;
    ([x + dx, y + 0.5625 + 0.9, z + dz], yaw)
}

#[cfg(test)]
mod tests {
    use super::bed_view;

    #[test]
    fn bed_view_lies_towards_the_head_and_looks_to_the_foot() {
        let eye = 4.0 + 0.5625 + 0.9;
        // Head part facing south (meta 8 | 0): feet at z + 0.9, looking north (yaw -180).
        assert_eq!(
            bed_view([1, 4, 2], 26 << 4 | 8),
            ([1.5, eye, 2.0 + 0.9], -180.0)
        );
        // Facing east (meta 3): feet at x + 0.9, looking west (yaw 90).
        assert_eq!(
            bed_view([1, 4, 2], 26 << 4 | 11),
            ([1.0 + 0.9, eye, 2.5], 90.0)
        );
        // Not a bed: the block centre and no facing turn.
        assert_eq!(bed_view([1, 4, 2], 0), ([1.5, eye, 2.5], -180.0));
    }
}
