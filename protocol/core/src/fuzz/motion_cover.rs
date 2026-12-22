//! Property tests for motion cover (0x5559).

use super::*;
use crate::motion_cover::{MAX_SKIP, MAX_STEPS, Move, Moves, Request, Step, UNIT};

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        Just(Step::Unknown),
        Just(Step::Still),
        Just(Step::Cut),
        any::<[i16; 8]>().prop_map(|units| {
            let mut by = Move::STILL;
            for (value, units) in by.0.iter_mut().zip(units) {
                *value += f32::from(units / 2) * UNIT;
            }
            Step::Moved(by)
        }),
    ]
}

round_trip!(
    motion_cover_moves,
    (any::<u32>(), 0..=MAX_SKIP, vec(step(), 0..=MAX_STEPS))
        .prop_map(|(frame, skip, steps)| Moves { frame, skip, steps }.encode().unwrap()),
    |b| Moves::decode(b),
    |v| v.encode()
);
round_trip!(
    motion_cover_request,
    any::<bool>().prop_map(|enabled| Request { enabled }.encode().to_vec()),
    |b| Request::decode(b),
    |v| Some(v.encode().to_vec())
);
