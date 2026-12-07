//! Dungeon chest loot: `WeightedRandomChestContent.generateChestContents` over
//! `WorldGenDungeons.CHESTCONTENT` plus `ItemEnchantedBook.getRandom` (with
//! `EnchantmentHelper.addRandomEnchantment`).
use ferrocraft_protocol::nbt::{Compound, Tag};

use crate::server::JavaRandom;

/// `WorldGenDungeons.CHESTCONTENT`: item name, min count, max count, weight (damage is 0).
/// No item here has a stack size below its max count, so `generateChestContents` never splits.
const LOOT: [(&str, i32, i32, i32); 15] = [
    ("saddle", 1, 1, 10),
    ("iron_ingot", 1, 4, 10),
    ("bread", 1, 1, 10),
    ("wheat", 1, 4, 10),
    ("gunpowder", 1, 4, 10),
    ("string", 1, 4, 10),
    ("bucket", 1, 1, 10),
    ("golden_apple", 1, 1, 1),
    ("redstone", 1, 4, 10),
    ("record_13", 1, 1, 4),
    ("record_cat", 1, 1, 4),
    ("name_tag", 1, 1, 10),
    ("golden_horse_armor", 1, 1, 2),
    ("iron_horse_armor", 1, 1, 5),
    ("diamond_horse_armor", 1, 1, 1),
];

/// An enchantment id, its weight and the enchantability range of each level.
type Enchantment = (i16, i32, &'static [(i32, i32)]);

/// `Enchantment.enchantmentsBookList`: id, weight and the (min, max) enchantability of each
/// level from 1, dumped from the 1.8.9 server.
const ENCHANTMENTS: [Enchantment; 25] = [
    (0, 10, &[(1, 21), (12, 32), (23, 43), (34, 54)]),
    (1, 5, &[(10, 22), (18, 30), (26, 38), (34, 46)]),
    (2, 5, &[(5, 15), (11, 21), (17, 27), (23, 33)]),
    (3, 2, &[(5, 17), (13, 25), (21, 33), (29, 41)]),
    (4, 5, &[(3, 18), (9, 24), (15, 30), (21, 36)]),
    (5, 2, &[(10, 40), (20, 50), (30, 60)]),
    (6, 2, &[(1, 41)]),
    (7, 1, &[(10, 61), (30, 71), (50, 81)]),
    (8, 2, &[(10, 25), (20, 35), (30, 45)]),
    (16, 10, &[(1, 21), (12, 32), (23, 43), (34, 54), (45, 65)]),
    (17, 5, &[(5, 25), (13, 33), (21, 41), (29, 49), (37, 57)]),
    (18, 5, &[(5, 25), (13, 33), (21, 41), (29, 49), (37, 57)]),
    (19, 5, &[(5, 61), (25, 71)]),
    (20, 2, &[(10, 61), (30, 71)]),
    (21, 2, &[(15, 61), (24, 71), (33, 81)]),
    (32, 10, &[(1, 61), (11, 71), (21, 81), (31, 91), (41, 101)]),
    (33, 1, &[(15, 61)]),
    (34, 5, &[(5, 61), (13, 71), (21, 81)]),
    (35, 2, &[(15, 61), (24, 71), (33, 81)]),
    (48, 10, &[(1, 16), (11, 26), (21, 36), (31, 46), (41, 56)]),
    (49, 2, &[(12, 37), (32, 57)]),
    (50, 2, &[(20, 50)]),
    (51, 1, &[(20, 50)]),
    (61, 2, &[(15, 61), (24, 71), (33, 81)]),
    (62, 2, &[(15, 61), (24, 71), (33, 81)]),
];

/// `EnchantmentData`: enchantment id, level and weight.
#[derive(Clone, Copy)]
struct Entry {
    id: i16,
    level: i16,
    weight: i32,
}

/// `WeightedRandom.getRandomItem`: the index picked from `weights`.
fn pick(r: &mut JavaRandom, weights: impl Iterator<Item = i32> + Clone) -> usize {
    let mut n = r.next_int(weights.clone().sum());
    weights
        .into_iter()
        .position(|w| {
            n -= w;
            n < 0
        })
        .unwrap_or(0)
}

/// `WeightedRandomChestContent.generateChestContents(r, CHESTCONTENT + book, chest, 8)`:
/// the chest `Items`, each with its `Slot`.
pub(super) fn fill(r: &mut JavaRandom) -> Vec<Tag> {
    let book = book(r);
    let mut slots: [Option<Compound>; 27] = std::array::from_fn(|_| None);
    for _ in 0..8 {
        let i = pick(r, LOOT.iter().map(|l| l.3).chain([1]));
        let stack = match LOOT.get(i) {
            Some(&(name, min, max, _)) => item(name, min + r.next_int(max - min + 1), None),
            None => item("enchanted_book", 1 + r.next_int(1), Some(book.clone())),
        };
        slots[r.next_int(27) as usize] = Some(stack);
    }
    (0i8..)
        .zip(slots)
        .filter_map(|(slot, s)| {
            let mut c = vec![("Slot".into(), Tag::Byte(slot))];
            c.extend(s?);
            Some(Tag::Compound(c))
        })
        .collect()
}

/// `ItemStack.writeToNBT` without the slot.
fn item(name: &str, count: i32, tag: Option<Compound>) -> Compound {
    let mut c = vec![
        ("id".into(), Tag::String(format!("minecraft:{name}"))),
        ("Count".into(), Tag::Byte(count as i8)),
        ("Damage".into(), Tag::Short(0)),
    ];
    if let Some(t) = tag {
        c.push(("tag".into(), Tag::Compound(t)));
    }
    c
}

/// `ItemEnchantedBook.getRandom`: a book enchanted at level 30; the item `tag`.
fn book(r: &mut JavaRandom) -> Compound {
    let stored = enchantments(r, 30)
        .iter()
        .map(|e| {
            Tag::Compound(vec![
                ("id".into(), Tag::Short(e.id)),
                ("lvl".into(), Tag::Short(e.level)),
            ])
        })
        .collect();
    vec![("StoredEnchantments".into(), Tag::List(stored))]
}

/// `EnchantmentHelper.buildEnchantmentList` for a book (`getItemEnchantability` 1).
fn enchantments(r: &mut JavaRandom, level: i32) -> Vec<Entry> {
    let j = 1 + r.next_int(1) + r.next_int(1) + level;
    let f = (r.next_float() + r.next_float() - 1.0) * 0.15;
    let k = ((j as f32 * (1.0 + f) + 0.5) as i32).max(1);
    let mut map = candidates(k);
    let first = map[pick(r, map.iter().map(|e| e.weight))];
    let mut list = vec![first];
    let mut l = k;
    while r.next_int(50) <= l {
        map.retain(|e| list.iter().all(|c| differs(c.id, e.id)));
        if !map.is_empty() {
            list.push(map[pick(r, map.iter().map(|e| e.weight))]);
        }
        l >>= 1;
    }
    list
}

/// `EnchantmentHelper.mapEnchantmentData(k, book)` in `HashMap<Integer, _>` iteration order:
/// by `id & (capacity - 1)`, ties in insertion (id) order.
fn candidates(k: i32) -> Vec<Entry> {
    let mut map: Vec<Entry> = ENCHANTMENTS
        .iter()
        .filter_map(|&(id, weight, powers)| {
            let level = (1i16..)
                .zip(powers)
                .filter(|(_, &(min, max))| (min..=max).contains(&k))
                .last()?
                .0;
            Some(Entry { id, level, weight })
        })
        .collect();
    let cap = match map.len() {
        0..=12 => 16,
        13..=24 => 32,
        _ => 64,
    };
    map.sort_by_key(|e| e.id & (cap - 1));
    map
}

/// `Enchantment.canApplyTogether(other)` of `a` and `b`, with the vanilla asymmetry: silk
/// touch only excludes fortune, while fortune, looting and luck of the sea exclude silk touch.
fn differs(a: i16, b: i16) -> bool {
    let protection = [0, 1, 3, 4];
    let damage = [16, 17, 18];
    a != b
        && !(protection.contains(&a) && protection.contains(&b))
        && !(damage.contains(&a) && damage.contains(&b))
        && !([21, 35, 61].contains(&a) && b == 33)
        && !(a == 33 && b == 35)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `EnchantmentHelper.addRandomEnchantment(new Random(seed), book, 30)` from the 1.8.9
    /// server: (id, lvl) per seed 0.. and the next `nextInt()` after it.
    #[test]
    fn books_match_vanilla() {
        let want: [&[(i16, i16)]; 20] = [
            &[(2, 4), (48, 3), (34, 3), (16, 3)],
            &[(19, 2), (6, 1), (16, 3)],
            &[(48, 4), (0, 3)],
            &[(5, 3), (18, 4), (48, 3)],
            &[(16, 4), (19, 2)],
            &[(0, 3), (49, 1)],
            &[(16, 3), (34, 3), (20, 2)],
            &[(35, 2), (16, 3)],
            &[(32, 3), (18, 4)],
            &[(0, 4), (62, 3)],
            &[(17, 4), (19, 2)],
            &[(8, 2), (16, 3)],
            &[(4, 4), (34, 3)],
            &[(32, 3), (48, 3), (19, 2)],
            &[(32, 4), (5, 3)],
            &[(48, 3), (20, 1)],
            &[(18, 4)],
            &[(49, 2)],
            &[(5, 2)],
            &[(1, 3)],
        ];
        let next = [
            1_654_374_947,
            26_273_138,
            -613_647_601,
            -1_458_916_125,
            336_672_924,
            1_926_715_444,
            -1_378_615_879,
            -1_253_369_595,
            -1_893_091_589,
            -303_049_070,
            -778_209_333,
            811_833_187,
            172_111_193,
            347_474_121,
            1_286_993_450,
            -1_417_931_327,
            145_841_627,
            -789_258_487,
            2_016_041_856,
            1_080_941_741,
        ];
        for (seed, (w, n)) in want.iter().zip(next).enumerate() {
            let mut r = JavaRandom::new(seed as u64);
            let got: Vec<_> = enchantments(&mut r, 30)
                .iter()
                .map(|e| (e.id, e.level))
                .collect();
            assert_eq!(got, *w, "seed {seed}");
            assert_eq!(r.next(32), n, "seed {seed}");
        }
    }
}
