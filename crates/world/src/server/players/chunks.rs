//! `PlayerManager.updatePlayerPertinentChunks`: chunk send and unload for one player, and
//! `EntityTracker` for the entities it can see.

use std::{collections::HashSet, io};

use ferrocraft_protocol::{
    codec::{Bytes, VarInt},
    play::clientbound as cb,
};

use super::{Player, State};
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
            .flat_map(|dx| (-view..=view).map(move |dz| (center.0 + dx, center.1 + dz)))
            .filter(|c| !self.sent.contains(c))
            .collect();
        world.load_chunks(&new);
        new.sort_by_key(|&(x, z)| (x - center.0).pow(2) + (z - center.1).pow(2));
        for (x, z) in new {
            self.sent.insert((x, z));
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

    /// `EntityTracker.updateTrackedEntities`: spawn each entity that came in range of this
    /// client (`isVisibleTo` and a chunk it has), destroy the ones that left, then send the
    /// `moves` of the entities it still tracks.
    pub(in crate::server) fn track(
        &mut self,
        world: &World,
        moves: &[(i32, cb::Packet)],
    ) -> io::Result<()> {
        if !matches!(self.state, State::Play) {
            return Ok(());
        }
        let want: HashSet<i32> = world
            .entities
            .iter()
            .filter(|e| self.sent.contains(&e.chunk()) && e.visible_to(self.pos, self.view))
            .map(|e| e.eid)
            .collect();
        let entity_ids: Vec<_> = self
            .tracked
            .difference(&want)
            .map(|&id| VarInt(id))
            .collect();
        if !entity_ids.is_empty() {
            self.send(&cb::Packet::from(cb::DestroyEntities { entity_ids }))?;
        }
        for e in world.entities.iter().filter(|e| want.contains(&e.eid)) {
            if !self.tracked.contains(&e.eid) {
                for p in e.spawn() {
                    self.send(&p)?;
                }
            }
        }
        for (eid, p) in moves {
            if self.tracked.contains(eid) && want.contains(eid) {
                self.send(p)?;
            }
        }
        self.tracked = want;
        Ok(())
    }
}
