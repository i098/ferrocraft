//! Look from pointer positions while the OS only confines the pointer (X11, Windows).
//!
//! LWJGL turns the camera by how far the pointer itself moved and brings the pointer back to the
//! middle of the window. Raw device deltas are no substitute: an XTEST or remote-desktop pointer
//! jump arrives there as absolute coordinates, and one jump turned the camera to pitch 90.

use std::sync::atomic::{AtomicBool, Ordering};

/// The OS grant is `Confined`, not `Locked`: the pointer still moves, so its position drives the look.
static CONFINED: AtomicBool = AtomicBool::new(false);

pub(crate) fn set_confined(confined: bool) {
    CONFINED.store(confined, Ordering::Relaxed);
}

pub(crate) fn is_confined() -> bool {
    CONFINED.load(Ordering::Relaxed)
}

/// Pointer events that may pass before a pending warp is given up as lost.
const WARP_PATIENCE: u8 = 8;
/// The pointer is brought back to the centre when it comes within this fraction of the window size
/// (1/16) of an edge.
const EDGE: f64 = 16.0;

#[derive(Debug, Default)]
pub(crate) struct PointerLook {
    last: Option<(f64, f64)>,
    /// A warp to the window centre is on its way: the event that lands there carries no movement.
    warp: Option<(f64, f64)>,
    waited: u8,
}

pub(crate) struct Step {
    /// Pointer movement in pixels since the last event.
    pub delta: (f64, f64),
    /// Move the pointer here, back to the window centre.
    pub warp_to: Option<(f64, f64)>,
}

impl PointerLook {
    /// The grab ended: the next position only sets the starting point.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn warp_failed(&mut self) {
        self.warp = None;
    }

    /// Feed one pointer position inside a window of `size` pixels.
    pub fn moved(&mut self, pos: (f64, f64), size: (f64, f64)) -> Step {
        let centre = (size.0 / 2.0, size.1 / 2.0);
        if let Some(target) = self.warp {
            self.waited += 1;
            if (pos.0 - target.0).abs() < 1.0 && (pos.1 - target.1).abs() < 1.0 {
                self.warp = None;
                self.last = Some(pos);
                return Step {
                    delta: (0.0, 0.0),
                    warp_to: None,
                };
            }
            if self.waited > WARP_PATIENCE {
                self.warp = None;
            }
        }
        let delta = self.last.map_or((0.0, 0.0), |l| (pos.0 - l.0, pos.1 - l.1));
        self.last = Some(pos);
        // Warp only when the pointer nears the window edge (the OS stops it there), and one warp at
        // a time: a second warp would land after real movement and take that movement back.
        let near_edge = pos.0 < size.0 / EDGE
            || pos.0 > size.0 - size.0 / EDGE
            || pos.1 < size.1 / EDGE
            || pos.1 > size.1 - size.1 / EDGE;
        let warp_to = (self.warp.is_none() && near_edge).then_some(centre);
        if warp_to.is_some() {
            self.warp = warp_to;
            self.waited = 0;
        }
        Step { delta, warp_to }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (f64, f64) = (1280.0, 720.0);

    #[test]
    fn a_jump_turns_by_the_distance_the_pointer_moved() {
        let mut p = PointerLook::default();
        p.moved((640.0, 360.0), SIZE);
        assert_eq!(p.moved((640.0, 400.0), SIZE).delta, (0.0, 40.0));
        assert_eq!(p.moved((437.0, 189.0), SIZE).delta, (-203.0, -211.0));
    }

    #[test]
    fn the_first_position_after_a_grab_has_no_delta() {
        let mut p = PointerLook::default();
        assert_eq!(p.moved((5.0, 700.0), SIZE).delta, (0.0, 0.0));
    }

    #[test]
    fn the_event_of_a_warp_adds_no_delta_and_one_warp_is_pending_at_a_time() {
        let mut p = PointerLook::default();
        let step = p.moved((40.0, 360.0), SIZE);
        assert_eq!(step.warp_to, Some((640.0, 360.0)));
        // Real movement before the warp lands counts and starts no second warp.
        let step = p.moved((30.0, 360.0), SIZE);
        assert_eq!((step.delta, step.warp_to), ((-10.0, 0.0), None));
        let step = p.moved((640.0, 360.0), SIZE);
        assert_eq!((step.delta, step.warp_to), ((0.0, 0.0), None));
        assert_eq!(p.moved((650.0, 360.0), SIZE).delta, (10.0, 0.0));
    }

    #[test]
    fn a_lost_warp_is_given_up_after_a_few_events() {
        let mut p = PointerLook::default();
        p.moved((40.0, 360.0), SIZE);
        for _ in 0..WARP_PATIENCE {
            assert_eq!(p.moved((40.0, 360.0), SIZE).warp_to, None);
        }
        assert_eq!(p.moved((40.0, 360.0), SIZE).warp_to, Some((640.0, 360.0)));
    }

    #[test]
    fn a_jump_inside_the_window_asks_for_no_warp() {
        let mut p = PointerLook::default();
        p.moved((640.0, 360.0), SIZE);
        assert_eq!(p.moved((437.0, 189.0), SIZE).warp_to, None);
        assert_eq!(p.moved((985.0, 545.0), SIZE).warp_to, None);
    }
}
