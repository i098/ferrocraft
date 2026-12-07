//! `PlayerManager.updatePlayerPertinentChunks`: chunk send and unload for one player.

use std::io;

use ferrocraft_protocol::{codec::Bytes, play::clientbound as cb};

use super::Player;
use crate::server::World;

impl Player {
    /// `PlayerManager.updatePlayerPertinentChunks`: the square of `view` chunks around the player,
    /// nearest first; chunks that left the square are unloaded.
    pub(super) fn send_chunks(&mut self, world: &World) -> io::Result<()> {
        let center = (
            (self.pos[0].floor() as i32) >> 4,
            (self.pos[2].floor() as i32) >> 4,
        );
        if self.center == Some(center) {
            return Ok(());
        }
        self.center = Some(center);
        let view = self.view;
        let inside =
            |(x, z): (i32, i32)| (x - center.0).abs() <= view && (z - center.1).abs() <= view;
        let gone: Vec<_> = self.sent.iter().copied().filter(|&c| !inside(c)).collect();
        for (x, z) in gone {
            self.sent.remove(&(x, z));
            self.send(&cb::Packet::from(cb::ChunkData {
                x,
                z,
                continuous: true,
                bitmask: 0,
                data: Bytes(Vec::new()),
            }))?;
        }
        let mut new: Vec<_> = (-view..=view)
            .flat_map(|dz| (-view..=view).map(move |dx| (center.0 + dx, center.1 + dz)))
            .filter(|c| !self.sent.contains(c))
            .collect();
        new.sort_by_key(|&(x, z)| (x - center.0).pow(2) + (z - center.1).pow(2));
        for (x, z) in new {
            self.sent.insert((x, z));
            // shortcut: a chunk missing on disk stays empty; vanilla generates it (world
            // generation is a later step of #1027).
            if let Some(column) = world.column(x, z)? {
                let (bitmask, data) = column.packet_data();
                self.send(&cb::Packet::from(cb::ChunkData {
                    x,
                    z,
                    continuous: true,
                    bitmask,
                    data: Bytes(data),
                }))?;
            }
        }
        Ok(())
    }
}
