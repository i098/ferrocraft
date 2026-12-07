//! TODO-PORT stronghold

use super::{piece::BBox, Blocks};
use crate::server::JavaRandom;

/// `MapGenStronghold.structureCoords`: the three stronghold chunks.
pub(super) fn positions(_ctx: &super::Ctx) -> Vec<(i32, i32)> {
    Vec::new()
}

pub(super) struct Start;

impl Start {
    pub fn new(_r: &mut JavaRandom, _cx: i32, _cz: i32) -> Self {
        Self
    }
}

impl super::Start for Start {
    fn bb(&self) -> BBox {
        BBox::empty()
    }

    fn generate(&mut self, _w: &mut dyn Blocks, _r: &mut JavaRandom, _clip: &BBox, _chunk: (i32, i32)) -> bool {
        true
    }
}
