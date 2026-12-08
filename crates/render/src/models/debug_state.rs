//! The properties of `Block.getActualState` that `GuiOverlayDebug.getDebugInfoRight` lists for the looked-at block.

use super::variants::variant;
use crate::ambient::flammable;
use world::dig::{fence_connects, pane_joins};
use world::place::solid_top;

/// `getStateFromMeta(meta).getProperties()` of 1.8.9, dumped from the jar: one line per block id with 16
/// `|`-separated metas, each `name=value` list in name order like `BlockState` sorts it.
const STATES: &str = include_str!("states.txt");

/// `EnumFacing.getHorizontal` order and the offset of each.
const HORIZONTAL: [&str; 4] = ["south", "west", "north", "east"];
const STEP: [[i32; 2]; 4] = [[0, 1], [-1, 0], [0, -1], [1, 0]];

/// The `getStateFromMeta` properties of `state`; empty for ids outside the 1.8.9 registry.
fn meta_properties(state: u16) -> impl Iterator<Item = (&'static str, &'static str)> {
    STATES
        .lines()
        .nth(usize::from(state >> 4))
        .and_then(|l| l.split('|').nth(usize::from(state & 15)))
        .unwrap_or("")
        .split(',')
        .filter_map(|p| p.split_once('='))
}

fn property(state: u16, name: &str) -> &'static str {
    meta_properties(state)
        .find(|p| p.0 == name)
        .map_or("", |p| p.1)
}

/// `getActualState` properties of `state` at `pos`, in vanilla order. `nb` reads the state at an offset from `pos`.
/// The renderer keeps a flower pot's contents in its state (`blocks::flower_pot_state`), so pots read meta 0.
pub fn actual_properties(
    state: u16,
    pos: [i32; 3],
    nb: &dyn Fn(i32, i32, i32) -> u16,
) -> Vec<(&'static str, String)> {
    let base = match state >> 4 {
        140 | 255 => 140 << 4,
        _ => state,
    };
    let mut props: Vec<_> = meta_properties(base)
        .map(|(k, v)| (k, v.to_owned()))
        .collect();
    for (k, v) in overrides(state, pos, nb) {
        if let Some(p) = props.iter_mut().find(|p| p.0 == k) {
            p.1 = v;
        }
    }
    props
}

/// The properties `getActualState` replaces, as `(name, value)`.
fn overrides(
    state: u16,
    pos: [i32; 3],
    nb: &dyn Fn(i32, i32, i32) -> u16,
) -> Vec<(String, String)> {
    let id = state >> 4;
    match id {
        2 | 3 | 110 => snowy(state, nb),
        26 | 64 | 71 | 175 | 193..=197 => halves(state, nb),
        51 => fire(pos, nb),
        _ => sides(state, nb),
    }
}

fn snowy(state: u16, nb: &dyn Fn(i32, i32, i32) -> u16) -> Vec<(String, String)> {
    if state >> 4 == 3 && state & 15 != 2 {
        return Vec::new();
    }
    let snowy = matches!(nb(0, 1, 0) >> 4, 78 | 80);
    vec![("snowy".into(), snowy.to_string())]
}

/// Beds and doors read the other half of the block; a double plant's upper half reads the lower.
fn halves(state: u16, nb: &dyn Fn(i32, i32, i32) -> u16) -> Vec<(String, String)> {
    let (id, meta) = (state >> 4, state & 15);
    match id {
        26 if meta & 8 == 0 => {
            let [dx, dz] = STEP[usize::from(meta & 3)];
            copy_from(id, nb(dx, 0, dz), &["occupied"])
        }
        64 | 71 | 193..=197 => {
            if meta & 8 == 0 {
                copy_from(id, nb(0, 1, 0), &["hinge", "powered"])
            } else {
                copy_from(id, nb(0, -1, 0), &["facing", "open"])
            }
        }
        175 if meta & 8 != 0 => copy_from(id, nb(0, -1, 0), &["variant"]),
        _ => Vec::new(),
    }
}

/// Properties that read the horizontal neighbours, or the variant key.
fn sides(state: u16, nb: &dyn Fn(i32, i32, i32) -> u16) -> Vec<(String, String)> {
    let (id, meta) = (state >> 4, state & 15);
    let side = |d: usize| nb(STEP[d][0], 0, STEP[d][1]);
    match id {
        85 | 113 | 188..=192 => each_side(&side, &|_, s| fence_connects(id, s >> 4)),
        101 | 102 | 160 => each_side(&side, &|_, s| pane_joins(s >> 4)),
        104 | 105 => stem_facing(id, &side),
        // `BlockTripWire.isConnectedTo`: a hook that faces back, or wire with the same `suspended`.
        132 => each_side(&side, &|d, s| tripwire_connects(meta, d, s)),
        131 => vec![("suspended".into(), (!solid_top(nb(0, -1, 0))).to_string())],
        // `BlockRedstoneRepeater.isLocked`: a powered repeater beside it that faces into it. A comparator's output
        // lives in its block entity, which the server never sends, so a client comparator locks nothing.
        93 | 94 => repeater_locked(meta, &side),
        // Gates, walls, wire, vines, stairs and pot contents: the renderer's variant key is the actual state.
        _ if super::variants::has_actual_state(id) => variant_properties(state, nb),
        _ => Vec::new(),
    }
}

/// One `south/west/north/east` property per side, from `f(direction, neighbour state)`.
fn each_side(side: &dyn Fn(usize) -> u16, f: &dyn Fn(usize, u16) -> bool) -> Vec<(String, String)> {
    (0..4)
        .map(|d| (HORIZONTAL[d].to_owned(), f(d, side(d)).to_string()))
        .collect()
}

fn tripwire_connects(meta: u16, d: usize, s: u16) -> bool {
    match s >> 4 {
        131 => usize::from(s & 3) == (d + 2) % 4,
        132 => s & 2 == meta & 2,
        _ => false,
    }
}

fn variant_properties(state: u16, nb: &dyn Fn(i32, i32, i32) -> u16) -> Vec<(String, String)> {
    variant(state, nb)
        .map(|(_, key)| {
            key.split(',')
                .filter_map(|p| p.split_once('='))
                .map(|(k, v)| (k.to_owned(), v.to_owned()))
                .collect()
        })
        .unwrap_or_default()
}

/// The `names` properties of `from`, when `from` is the same block as `id` (the other half of a double block).
fn copy_from(id: u16, from: u16, names: &[&str]) -> Vec<(String, String)> {
    if from >> 4 != id {
        return Vec::new();
    }
    names
        .iter()
        .map(|n| ((*n).to_owned(), property(from, n).to_owned()))
        .collect()
}

/// A stem faces the fruit beside it, else `up`.
fn stem_facing(id: u16, side: &dyn Fn(usize) -> u16) -> Vec<(String, String)> {
    let fruit = if id == 104 { 86 } else { 103 };
    // `Plane.HORIZONTAL` order: north, east, south, west.
    let facing = [2, 3, 0, 1]
        .into_iter()
        .find(|&d| side(d) >> 4 == fruit)
        .map_or("up", |d| HORIZONTAL[d]);
    vec![("facing".into(), facing.into())]
}

fn repeater_locked(meta: u16, side: &dyn Fn(usize) -> u16) -> Vec<(String, String)> {
    let f = usize::from(meta & 3);
    let locked = [(f + 1) % 4, (f + 3) % 4]
        .into_iter()
        .any(|d| side(d) >> 4 == 94 && usize::from(side(d) & 3) == d);
    vec![("locked".into(), locked.to_string())]
}

/// `BlockFire.getActualState`: on a solid or burning floor the default state, else the burning sides and the
/// position parities.
fn fire([x, y, z]: [i32; 3], nb: &dyn Fn(i32, i32, i32) -> u16) -> Vec<(String, String)> {
    let below = nb(0, -1, 0);
    if solid_top(below) || flammable(below >> 4) {
        return meta_properties(51 << 4)
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect();
    }
    let alt = (x + y + z) & 1 == 1;
    let flip = (x / 2 + y / 2 + z / 2) & 1 == 1;
    let upper = match (flammable(nb(0, 1, 0) >> 4), alt) {
        (false, _) => 0,
        (true, true) => 1,
        (true, false) => 2,
    };
    let mut out: Vec<(String, String)> = (0..4)
        .map(|d| {
            let burns = flammable(nb(STEP[d][0], 0, STEP[d][1]) >> 4);
            (HORIZONTAL[d].to_owned(), burns.to_string())
        })
        .collect();
    out.extend([
        ("upper".into(), upper.to_string()),
        ("flip".into(), flip.to_string()),
        ("alt".into(), alt.to_string()),
    ]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn props(state: u16, at: &dyn Fn(i32, i32, i32) -> u16) -> Vec<String> {
        actual_properties(state, [0, 64, 0], at)
            .into_iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect()
    }

    #[test]
    fn meta_properties_follow_the_jar() {
        let air = |_, _, _| 0;
        // Spruce log lying along x.
        assert_eq!(props(17 << 4 | 5, &air), ["axis=x", "variant=spruce"]);
        assert_eq!(props(1 << 4, &air), ["variant=stone"]);
        assert!(props(0, &air).is_empty());
    }

    #[test]
    fn neighbours_set_the_actual_state() {
        // Grass under a snow layer, a fence beside stone to the east, a door's lower half reading its upper hinge.
        let snow = |_, dy, _| if dy == 1 { 78 << 4 } else { 0 };
        assert_eq!(props(2 << 4, &snow), ["snowy=true"]);
        let stone_east = |dx, _, _| if dx == 1 { 1 << 4 } else { 0 };
        assert_eq!(
            props(85 << 4, &stone_east),
            ["east=true", "north=false", "south=false", "west=false"]
        );
        let upper_right = |_, dy, _| if dy == 1 { 64 << 4 | 8 | 1 | 2 } else { 0 };
        assert_eq!(
            props(64 << 4, &upper_right),
            [
                "facing=east",
                "half=lower",
                "hinge=right",
                "open=false",
                "powered=true"
            ]
        );
        // A stem turns to its pumpkin on the west.
        let pumpkin_west = |dx, _, _| if dx == -1 { 86 << 4 } else { 0 };
        assert_eq!(props(104 << 4 | 7, &pumpkin_west), ["age=7", "facing=west"]);
    }
}
