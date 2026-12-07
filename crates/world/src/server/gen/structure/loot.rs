//! Chest loot: vanilla 1.8.9 `WeightedRandomChestContent` and `ItemEnchantedBook.getRandom`.

use ferrocraft_protocol::nbt::{Compound, Tag};

use crate::server::JavaRandom;

/// One `WeightedRandomChestContent`: item `id`:`meta`, `min..=max` of it, draw `weight`, and the
/// stored enchantments (`id`, `lvl`) of an enchanted book.
#[derive(Clone, Debug)]
pub(super) struct Entry {
    pub id: u16,
    pub meta: u16,
    pub min: i32,
    pub max: i32,
    pub weight: i32,
    pub ench: Vec<(i16, i16)>,
}

pub(super) const fn e(id: u16, meta: u16, min: i32, max: i32, weight: i32) -> Entry {
    Entry { id, meta, min, max, weight, ench: Vec::new() }
}

/// `Items.enchanted_book.getRandom(rand)`: a weight-1 book with a level-30 random enchantment.
pub(super) fn enchanted_book(_r: &mut JavaRandom) -> Entry {
    unimplemented!("ported by the loot task")
}

/// `generateChestContents` / `generateDispenserContents`: `count` draws into `slots` slots, as
/// the `Items` list of the container (`Slot`, `id`, `Count`, `Damage`, `tag`).
pub(super) fn fill(_r: &mut JavaRandom, _table: &[Entry], _slots: i32, _count: i32) -> Vec<Tag> {
    unimplemented!("ported by the loot task")
}

/// The tile entity NBT of a container: `id` (`Chest`, `Trap`), `x`, `y`, `z` and `Items`.
pub(super) fn container(id: &str, [x, y, z]: [i32; 3], items: Vec<Tag>) -> Compound {
    vec![
        ("id".into(), Tag::String(id.into())),
        ("x".into(), Tag::Int(x)),
        ("y".into(), Tag::Int(y)),
        ("z".into(), Tag::Int(z)),
        ("Items".into(), Tag::List(items)),
    ]
}
