//! `EntityItem.onCollideWithPlayer` and `EntityPlayerMP.onItemPickup`: a player takes the items it
//! walks over, its client gets the changed slots (`S2F`), and every client that tracks an item
//! gets `S0DPacketCollectItem`.

use std::io;

use ferrocraft_protocol::{codec::VarInt, play::clientbound as cb};

use super::{Player, State};
use crate::server::World;

impl Player {
    /// Moves the items that this player touches into its inventory; the collects go out at the
    /// next network tick, before the tracker destroys the taken items.
    pub(in crate::server) fn pick_up(&mut self, world: &mut World) -> io::Result<()> {
        // `EntityPlayer.onLivingUpdate`: a spectator does not collide with entities.
        if !matches!(self.state, State::Play) || self.game_type == 3 {
            return Ok(());
        }
        let pos = self.pos;
        if !world.entities.iter().any(|e| e.ready_near(pos)) {
            return Ok(());
        }
        let before = self.inventory.player.clone();
        for e in world.entities.iter_mut().filter(|e| e.ready_near(pos)) {
            if e.give(&mut self.inventory) {
                world.collected.push((e.eid, self.eid));
            }
        }
        for (i, old) in before.iter().enumerate() {
            if *old != self.inventory.player[i] {
                let item = self.inventory.player[i].clone();
                self.send(&cb::Packet::from(cb::SetSlot {
                    window_id: 0,
                    slot: i as i16,
                    item,
                }))?;
            }
        }
        Ok(())
    }

    /// `EntityTracker.sendToAllTrackingEntity` of the `S0D` for each item taken last tick.
    pub(in crate::server) fn send_collected(&mut self, collected: &[(i32, i32)]) -> io::Result<()> {
        for &(item, collector) in collected {
            if self.tracked.contains(&item) {
                self.send(&cb::Packet::from(cb::CollectItem {
                    collected: VarInt(item),
                    collector: VarInt(collector),
                }))?;
            }
        }
        Ok(())
    }
}
