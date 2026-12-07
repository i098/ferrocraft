//! `NetHandlerPlayServer.processPlayerDigging` and `ItemInWorldManager`: a player breaks a block
//! of the stored world, a survival break drops its item, and every client that has the chunk gets
//! the change (`S23`) and the item.

use std::io;

use ferrocraft_protocol::{
    codec::{Position, VarInt},
    play::{clientbound as cb, serverbound as sb},
};

use super::Player;
use crate::server::World;

/// `C07PacketPlayerDigging.Action`: `START_DESTROY_BLOCK` and `STOP_DESTROY_BLOCK`.
const START: u8 = 0;
const STOP: u8 = 2;
/// `NetHandlerPlayServer.processPlayerDigging` ignores a block more than 6 blocks away.
const REACH_SQ: f64 = 36.0;

/// `ItemInWorldManager`: creative breaks on start; survival breaks on stop, or on start for a
/// block of hardness 0 (`onBlockClicked`: relative hardness 1 or more); adventure and spectator
/// do not break.
// shortcut: the break time and the tool are not checked (an Efficiency or Haste instant break of
// stone stays), as the server has no inventory yet; the client already waited for the break time.
fn breaks(game_type: i32, status: u8, id: u16) -> bool {
    match (game_type, status) {
        (1, START) | (0, STOP) => true,
        (0, START) => id != 0 && crate::dig::hardness(id) == 0.0,
        _ => false,
    }
}

impl Player {
    pub(super) fn dig(&mut self, d: &sb::PlayerDigging, world: &mut World) -> io::Result<()> {
        let Position { x, y, z } = d.location;
        let [px, py, pz] = self.pos;
        let dist = (px - (f64::from(x) + 0.5)).powi(2)
            + (py - (f64::from(y) + 0.5) + 1.5).powi(2)
            + (pz - (f64::from(z) + 0.5)).powi(2);
        if dist > REACH_SQ || !(0..256).contains(&y) {
            return Ok(());
        }
        let state = world.block_state([x, y, z])?;
        if !breaks(self.game_type, d.status, state >> 4) {
            return Ok(());
        }
        world.set_air([x, y, z])?;
        world.broken.push([x, y, z]);
        // `ItemInWorldManager.tryHarvestBlock`: only survival harvests.
        if self.game_type == 0 {
            world.drop_block(state, [x, y, z]);
        }
        Ok(())
    }

    /// `PlayerManager.PlayerInstance.flagChunkForUpdate`: air at each broken block in a chunk that
    /// this client has.
    pub(in crate::server) fn send_broken(&mut self, broken: &[[i32; 3]]) -> io::Result<()> {
        for &[x, y, z] in broken {
            if self.sent.contains(&(x >> 4, z >> 4)) {
                self.send(&cb::Packet::from(cb::BlockChange {
                    location: Position { x, y, z },
                    block_id: VarInt(0),
                }))?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn break_rules_follow_the_game_type() {
        let (stone, tall_grass, torch) = (1, 31, 50);
        assert!(
            breaks(0, START, tall_grass),
            "survival: hardness 0 breaks on start"
        );
        assert!(breaks(0, START, torch));
        assert!(!breaks(0, START, stone), "survival stone waits for stop");
        assert!(!breaks(0, START, 0), "air does not break");
        assert!(breaks(0, STOP, stone));
        assert!(breaks(1, START, stone), "creative breaks on start");
        assert!(!breaks(1, STOP, stone));
        assert!(!breaks(2, STOP, stone), "adventure does not break");
        assert!(!breaks(3, START, tall_grass), "spectator does not break");
    }
}
