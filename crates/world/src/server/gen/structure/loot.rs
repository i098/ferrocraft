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
    Entry {
        id,
        meta,
        min,
        max,
        weight,
        ench: Vec::new(),
    }
}

/// `Items.enchanted_book.getRandom(rand)`: a weight-1 book with a level-30 random enchantment.
/// Callers that need other bounds (the stronghold library's `getRandom(rand, 1, 5, 2)`) set
/// `min`, `max` and `weight` on the result.
pub(super) fn enchanted_book(r: &mut JavaRandom) -> Entry {
    Entry {
        ench: random_enchantments(r, 30),
        ..e(403, 0, 1, 1, 1)
    }
}

/// `EnchantmentHelper.buildEnchantmentList` for a book (enchantability 1), as `(id, lvl)`.
fn random_enchantments(r: &mut JavaRandom, bonus: i32) -> Vec<(i16, i16)> {
    // Book enchantability 1, halved to 0: both draws are `nextInt(1)`.
    let base = 1 + r.next_int(1) + r.next_int(1) + bonus;
    let f = r.next_float();
    let spread = (f + r.next_float() - 1.0) * 0.15;
    let level = ((base as f32 * (1.0 + spread) + 0.5) as i32).max(1);
    // `mapEnchantmentData`: one entry per enchantment, the highest level whose power range holds.
    let mut map: Vec<(i16, i16, i32)> = Vec::new();
    for &(id, weight, max, [a, b, c, d]) in ENCHANTMENTS {
        // Min and max enchantability are linear in the level: `a + (l-1)b` and `c + (l-1)d`.
        if let Some(lvl) = (1..=max).rev().find(|&l| {
            let k = i32::from(l) - 1;
            (a + k * b..=c + k * d).contains(&level)
        }) {
            map.push((id, lvl, weight));
        }
    }
    if map.is_empty() {
        return Vec::new();
    }
    // HashMap<Integer, _> iteration order: bucket `id & (cap - 1)`, then insertion (= id) order.
    let cap = if map.len() <= 12 {
        16
    } else if map.len() <= 24 {
        32
    } else {
        64
    };
    map.sort_by_key(|&(id, ..)| (id & (cap - 1), id));
    let mut out = Vec::new();
    let Some(&(id, lvl, _)) = map.get(pick(r, &map, |m| m.2)) else {
        return out;
    };
    out.push((id, lvl));
    let mut i = level;
    while r.next_int(50) <= i {
        map.retain(|&(id, ..)| out.iter().all(|&(c, _)| differs(c, id)));
        if map.is_empty() {
            // Vanilla skips the draw but keeps looping.
        } else if let Some(&(id, lvl, _)) = map.get(pick(r, &map, |m| m.2)) {
            out.push((id, lvl));
        }
        i >>= 1;
    }
    out
}

/// `Enchantment.enchantmentsBookList` in id order: `(id, weight, max level, [a, b, c, d])` with
/// `getMinEnchantability(l) = a + (l-1)b` and `getMaxEnchantability(l) = c + (l-1)d`.
const ENCHANTMENTS: &[(i16, i32, i16, [i32; 4])] = &[
    (0, 10, 4, [1, 11, 21, 11]),
    (1, 5, 4, [10, 8, 22, 8]),
    (2, 5, 4, [5, 6, 15, 6]),
    (3, 2, 4, [5, 8, 17, 8]),
    (4, 5, 4, [3, 6, 18, 6]),
    (5, 2, 3, [10, 10, 40, 10]),
    (6, 2, 1, [1, 0, 41, 0]),
    (7, 1, 3, [10, 20, 61, 10]),
    (8, 2, 3, [10, 10, 25, 10]),
    (16, 10, 5, [1, 11, 21, 11]),
    (17, 5, 5, [5, 8, 25, 8]),
    (18, 5, 5, [5, 8, 25, 8]),
    (19, 5, 2, [5, 20, 61, 10]),
    (20, 2, 2, [10, 20, 61, 10]),
    (21, 2, 3, [15, 9, 61, 10]),
    (32, 10, 5, [1, 10, 61, 10]),
    (33, 1, 1, [15, 0, 61, 10]),
    (34, 5, 3, [5, 8, 61, 10]),
    (35, 2, 3, [15, 9, 61, 10]),
    (48, 10, 5, [1, 10, 16, 10]),
    (49, 2, 2, [12, 20, 37, 20]),
    (50, 2, 1, [20, 0, 50, 0]),
    (51, 1, 1, [20, 0, 50, 0]),
    (61, 2, 3, [15, 9, 61, 10]),
    (62, 2, 3, [15, 9, 61, 10]),
];

/// `chosen.canApplyTogether(other)`.
fn differs(chosen: i16, other: i16) -> bool {
    match chosen {
        0..=4 if (0..=4).contains(&other) => chosen != other && (chosen == 2 || other == 2),
        16..=18 => !(16..=18).contains(&other),
        21 | 35 | 61 => chosen != other && other != 33,
        33 => other != 33 && other != 35,
        _ => chosen != other,
    }
}

/// `WeightedRandom.getRandomItem`: the index drawn by `nextInt(total weight)`.
fn pick<T>(r: &mut JavaRandom, items: &[T], weight: impl Fn(&T) -> i32) -> usize {
    let mut n = r.next_int(items.iter().map(&weight).sum());
    items
        .iter()
        .position(|t| {
            n -= weight(t);
            n < 0
        })
        .unwrap_or(items.len())
}

/// `Item.getItemStackLimit` of every item whose limit is not 64.
fn max_stack(id: u16) -> i32 {
    match id {
        323 | 325 | 332 | 344 | 368 | 387 | 416 | 425 => 16,
        256..=259
        | 261
        | 267..=279
        | 282..=286
        | 290..=294
        | 298..=317
        | 326..=329
        | 333
        | 335
        | 342
        | 343
        | 346
        | 354
        | 355
        | 359
        | 373
        | 386
        | 398
        | 403
        | 407
        | 408
        | 413
        | 417..=419
        | 422
        | 2256..=2267 => 1,
        _ => 64,
    }
}

/// `generateChestContents` / `generateDispenserContents` (the same code): `count` draws into
/// `slots` slots, as the `Items` list of the container (`Slot`, `id`, `Count`, `Damage`, `tag`).
pub(super) fn fill(r: &mut JavaRandom, table: &[Entry], slots: i32, count: i32) -> Vec<Tag> {
    let mut inv: Vec<Option<(&Entry, i32)>> = vec![None; usize::try_from(slots).unwrap_or(0)];
    for _ in 0..count {
        let Some(entry) = table.get(pick(r, table, |t| t.weight)) else {
            break;
        };
        let n = entry.min + r.next_int(entry.max - entry.min + 1);
        let (stacks, size) = if max_stack(entry.id) >= n {
            (1, n)
        } else {
            (n, 1)
        };
        for _ in 0..stacks {
            if let Some(slot) = inv.get_mut(r.next_int(slots) as usize) {
                *slot = Some((entry, size));
            }
        }
    }
    let mut items = Vec::new();
    for (slot, s) in inv.into_iter().enumerate() {
        let Some((entry, size)) = s else { continue };
        let mut c: Compound = vec![
            ("Slot".into(), Tag::Byte(slot as i8)),
            ("id".into(), Tag::Short(entry.id as i16)),
            ("Count".into(), Tag::Byte(size as i8)),
            ("Damage".into(), Tag::Short(entry.meta as i16)),
        ];
        if !entry.ench.is_empty() {
            let list = entry.ench.iter().map(|&(id, lvl)| {
                Tag::Compound(vec![
                    ("id".into(), Tag::Short(id)),
                    ("lvl".into(), Tag::Short(lvl)),
                ])
            });
            c.push((
                "tag".into(),
                Tag::Compound(vec![(
                    "StoredEnchantments".into(),
                    Tag::List(list.collect()),
                )]),
            ));
        }
        items.push(Tag::Compound(c));
    }
    items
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

#[cfg(test)]
mod tests {
    use super::*;

    type Item<'a> = (i8, i16, i16, i8, &'a [(i16, i16)]);
    type Owned = (i8, i16, i16, i8, Vec<(i16, i16)>);

    /// `(slot, id, meta, count, ench)` of an `Items` list.
    fn items(list: &[Tag]) -> Vec<Owned> {
        let field = |c: &Compound, k: &str| c.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
        list.iter()
            .map(|t| {
                let Tag::Compound(c) = t else {
                    panic!("item {t:?}")
                };
                let (
                    Some(Tag::Byte(s)),
                    Some(Tag::Short(id)),
                    Some(Tag::Short(m)),
                    Some(Tag::Byte(n)),
                ) = (
                    field(c, "Slot"),
                    field(c, "id"),
                    field(c, "Damage"),
                    field(c, "Count"),
                )
                else {
                    panic!("item {c:?}")
                };
                let ench = match field(c, "tag") {
                    Some(Tag::Compound(tag)) => match field(&tag, "StoredEnchantments") {
                        Some(Tag::List(l)) => l
                            .iter()
                            .map(|e| match e {
                                Tag::Compound(e) => match (field(e, "id"), field(e, "lvl")) {
                                    (Some(Tag::Short(i)), Some(Tag::Short(l))) => (i, l),
                                    x => panic!("ench {x:?}"),
                                },
                                x => panic!("ench {x:?}"),
                            })
                            .collect(),
                        x => panic!("tag {x:?}"),
                    },
                    _ => Vec::new(),
                };
                (s, id, m, n, ench)
            })
            .collect()
    }

    fn check(got: &[Tag], want: &[Item]) {
        let want: Vec<_> = want
            .iter()
            .map(|&(s, i, m, n, e)| (s, i, m, n, e.to_vec()))
            .collect();
        assert_eq!(items(got), want);
    }

    /// `TemplePieces.DesertPyramid.CHEST_LOOT_TABLE`.
    fn desert() -> Vec<Entry> {
        vec![
            e(264, 0, 1, 3, 3),
            e(265, 0, 1, 5, 10),
            e(266, 0, 2, 7, 15),
            e(388, 0, 1, 3, 2),
            e(352, 0, 4, 6, 20),
            e(367, 0, 3, 7, 16),
            e(329, 0, 1, 1, 3),
            e(417, 0, 1, 1, 1),
            e(418, 0, 1, 1, 1),
            e(419, 0, 1, 1, 1),
        ]
    }

    // Java: `Items.ENCHANTED_BOOK.getLootTable(new Random(seed * 7919 + 3))`, then `nextLong()`.
    #[test]
    fn enchanted_book_matches_vanilla() {
        let want: &[(&[(i16, i16)], i64)] = &[
            (&[(5, 3), (18, 4), (48, 3)], -6265997042966714236),
            (&[(34, 3)], -5718166431945465972),
            (&[(8, 3)], 3695700074935405755),
            (&[(32, 3), (16, 3)], 611620007467508906),
            (&[(62, 2)], -3882799060004293510),
            (&[(16, 3)], 4159354525887760323),
            (&[(17, 4), (19, 2)], -7764345037447161573),
            (&[(8, 2), (0, 3)], -6057933120927494040),
            (&[(32, 4), (62, 2), (2, 4)], -5526391347107885117),
            (&[(32, 4), (2, 4)], 9157449410252443985),
            (&[(4, 4)], -6531956085755049484),
            (&[(1, 3)], 1510197495842037052),
            (&[(34, 3), (18, 4), (48, 4)], 4661201460045584997),
            (&[(0, 3), (48, 4)], 5315045294270094785),
            (&[(1, 3), (50, 1)], 1334037692133929109),
            (&[(18, 4), (0, 3)], 3040449612948563938),
            (&[(6, 1), (18, 4)], 2655588765065466988),
            (&[(34, 3)], -6912785921930673568),
            (&[(48, 4), (21, 2), (32, 4)], 5959007949878113136),
            (&[(19, 2), (49, 2)], -4230459500641040089),
            (&[(0, 3)], -4067285037603028783),
            (&[(0, 4), (48, 4)], -2971118914299270106),
            (&[(18, 4), (0, 3)], 7605271413597333341),
            (&[(16, 3), (19, 2)], -2356355096618379311),
            (&[(32, 4), (34, 3)], 8926822486528871220),
            (&[(16, 3), (32, 4)], -8477076138150414543),
            (&[(6, 1)], -6716442063353784757),
            (&[(48, 4), (16, 3)], 7695072249942638930),
            (&[(4, 4), (5, 3)], 531505759380337846),
            (&[(34, 3), (6, 1), (50, 1)], -1596488822751279951),
        ];
        for (seed, (ench, next)) in want.iter().enumerate() {
            let mut r = JavaRandom::new(seed as u64 * 7919 + 3);
            let book = enchanted_book(&mut r);
            assert_eq!((book.id, book.min, book.max, book.weight), (403, 1, 1, 1));
            assert_eq!(book.ench, *ench, "seed {seed}");
            assert_eq!(r.next_long(), *next, "seed {seed}");
        }
    }

    // Java: `fillInventory(r, combineLootTables(DesertPyramid table, getLootTable(r)), chest,
    // 2 + r.nextInt(7))` with `r = new Random(seed)`.
    #[test]
    fn desert_chest_matches_vanilla() {
        let want: &[(&[Item], i64)] = &[
            (
                &[
                    (5, 403, 0, 1, &[(2, 4), (48, 3), (34, 3), (16, 3)]),
                    (14, 367, 0, 3, &[]),
                ],
                3246199166113899023,
            ),
            (
                &[
                    (0, 367, 0, 5, &[]),
                    (5, 352, 0, 4, &[]),
                    (11, 266, 0, 6, &[]),
                    (13, 352, 0, 5, &[]),
                    (17, 329, 0, 1, &[]),
                    (21, 352, 0, 6, &[]),
                    (22, 266, 0, 4, &[]),
                ],
                -6273872167485304708,
            ),
            (
                &[
                    (0, 352, 0, 6, &[]),
                    (7, 352, 0, 4, &[]),
                    (16, 352, 0, 6, &[]),
                    (18, 367, 0, 5, &[]),
                    (20, 367, 0, 7, &[]),
                    (22, 264, 0, 1, &[]),
                    (23, 266, 0, 2, &[]),
                ],
                6500425952402280020,
            ),
            (
                &[
                    (1, 367, 0, 4, &[]),
                    (10, 352, 0, 5, &[]),
                    (23, 367, 0, 7, &[]),
                    (24, 265, 0, 2, &[]),
                ],
                8839496184265400733,
            ),
            (
                &[(11, 266, 0, 4, &[]), (23, 352, 0, 6, &[])],
                4940604407130039723,
            ),
            (
                &[
                    (2, 367, 0, 3, &[]),
                    (3, 388, 0, 1, &[]),
                    (5, 265, 0, 3, &[]),
                    (11, 265, 0, 1, &[]),
                    (12, 352, 0, 6, &[]),
                    (16, 352, 0, 4, &[]),
                ],
                -97177574995951143,
            ),
            (
                &[
                    (0, 352, 0, 4, &[]),
                    (7, 265, 0, 4, &[]),
                    (8, 367, 0, 7, &[]),
                    (15, 367, 0, 4, &[]),
                    (26, 367, 0, 4, &[]),
                ],
                -189464370240027598,
            ),
            (
                &[
                    (0, 266, 0, 5, &[]),
                    (6, 266, 0, 2, &[]),
                    (7, 352, 0, 4, &[]),
                    (10, 265, 0, 2, &[]),
                    (15, 367, 0, 7, &[]),
                    (25, 367, 0, 7, &[]),
                ],
                -7551808761734510367,
            ),
        ];
        for (seed, (chest, next)) in want.iter().enumerate() {
            let mut r = JavaRandom::new(seed as u64);
            let mut t = desert();
            t.push(enchanted_book(&mut r));
            let n = 2 + r.next_int(7);
            check(&fill(&mut r, &t, 27, n), chest);
            assert_eq!(r.next_long(), *next, "seed {seed}");
        }
    }

    // Java: the stronghold library table plus `getLootTable(r, 1, 5, 2)` (books split to single
    // stacks), `1 + r.nextInt(4)` draws, `r = new Random(seed + 100)`.
    #[test]
    fn library_chest_matches_vanilla() {
        let want: &[(&[Item], i64)] = &[
            (
                &[
                    (9, 339, 0, 3, &[]),
                    (14, 339, 0, 6, &[]),
                    (24, 340, 0, 3, &[]),
                ],
                -8770588431429725762,
            ),
            (
                &[
                    (3, 340, 0, 1, &[]),
                    (9, 339, 0, 4, &[]),
                    (16, 340, 0, 3, &[]),
                    (18, 340, 0, 1, &[]),
                ],
                307195170219675311,
            ),
            (
                &[
                    (6, 403, 0, 1, &[(32, 4), (16, 3)]),
                    (7, 339, 0, 4, &[]),
                    (15, 403, 0, 1, &[(32, 4), (16, 3)]),
                    (20, 403, 0, 1, &[(32, 4), (16, 3)]),
                    (22, 403, 0, 1, &[(32, 4), (16, 3)]),
                    (25, 340, 0, 3, &[]),
                ],
                -4421699018919467769,
            ),
            (&[(24, 340, 0, 1, &[])], -6304432927056768478),
            (
                &[
                    (4, 403, 0, 1, &[(16, 4), (3, 4)]),
                    (10, 403, 0, 1, &[(16, 4), (3, 4)]),
                    (14, 403, 0, 1, &[(16, 4), (3, 4)]),
                ],
                5669101011271344183,
            ),
            (
                &[(0, 339, 0, 6, &[]), (12, 339, 0, 7, &[])],
                -657385070012763596,
            ),
            (
                &[(10, 340, 0, 1, &[]), (20, 339, 0, 6, &[])],
                4622840696246807098,
            ),
            (
                &[
                    (1, 403, 0, 1, &[(19, 2), (0, 3)]),
                    (6, 403, 0, 1, &[(19, 2), (0, 3)]),
                    (7, 403, 0, 1, &[(19, 2), (0, 3)]),
                    (10, 339, 0, 2, &[]),
                    (20, 340, 0, 3, &[]),
                ],
                -6514489327171282471,
            ),
        ];
        for (seed, (chest, next)) in want.iter().enumerate() {
            let mut r = JavaRandom::new(seed as u64 + 100);
            let mut t = vec![
                e(340, 0, 1, 3, 20),
                e(339, 0, 2, 7, 20),
                e(395, 0, 1, 1, 1),
                e(345, 0, 1, 1, 1),
            ];
            t.push(Entry {
                min: 1,
                max: 5,
                weight: 2,
                ..enchanted_book(&mut r)
            });
            let n = 1 + r.next_int(4);
            check(&fill(&mut r, &t, 27, n), chest);
            assert_eq!(r.next_long(), *next, "seed {seed}");
        }
    }

    // Java: `fillDispenser(new Random(seed + 500), JunglePyramid.DISPENSER_LOOT_TABLE, d, 2)`.
    #[test]
    fn dispenser_matches_vanilla() {
        let want: &[(&[Item], i64)] = &[
            (
                &[(2, 262, 0, 4, &[]), (5, 262, 0, 5, &[])],
                -2464015365151218407,
            ),
            (&[(0, 262, 0, 3, &[])], -6480239775234783756),
            (
                &[(1, 262, 0, 3, &[]), (7, 262, 0, 2, &[])],
                5568433455015912293,
            ),
        ];
        for (seed, (disp, next)) in want.iter().enumerate() {
            let mut r = JavaRandom::new(seed as u64 + 500);
            check(&fill(&mut r, &[e(262, 0, 2, 7, 30)], 9, 2), disp);
            assert_eq!(r.next_long(), *next, "seed {seed}");
        }
    }
}
