//! The tick orchestrator. One call = one simulation tick.

use crate::combat;
use crate::consts::*;
use crate::controllers;
use crate::econ;
use crate::movement;
use crate::world::*;

/// Advance the world by exactly one tick.
pub fn tick(world: &mut World) {
    world.tick_total += 1;
    world.tick_in_day += 1;
    movement::tick_move(world);
    combat::tick_combat(world);
    // Decal expiry sweep.
    if world.tick_total % 64 == 0 {
        let t = world.tick_total;
        world.decals.retain(|d| d.born_tick + d.ttl as u64 > t);
    }
    if world.tick_in_day >= DAY_TICKS {
        world.tick_in_day = 0;
        world.day += 1;
        controllers::day_begin(world);
        econ::on_day(world);
    }
    controllers::llm_housekeeping(world);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worldgen;

    fn world(nations: usize, ctrls: &[CtrlKind]) -> World {
        let p = WorldParams::generate(777, 512, nations, ctrls);
        worldgen::generate(&p)
    }

    #[test]
    fn thousand_ticks_stable() {
        let mut w = world(4, &[CtrlKind::Rules]);
        let ents0 = w.ents.n_alive;
        for _ in 0..1200 {
            tick(&mut w);
        }
        assert!(
            w.ents.n_alive > 20,
            "world should stay alive, got {}",
            w.ents.n_alive
        );
        assert!(w.ents.n_alive < 4000);
        assert!(w.day >= 5);
        assert!(w.events.next_seq > 5);
        let _ = ents0;
    }

    #[test]
    fn determinism_two_worlds() {
        let mut a = world(3, &[CtrlKind::Rules]);
        let mut b = world(3, &[CtrlKind::Rules]);
        for _ in 0..600 {
            tick(&mut a);
            tick(&mut b);
        }
        // Same seed, same controller set (cycled), same ticks → same state.
        let fa = crate::saveload::fingerprint(&a);
        let fb = crate::saveload::fingerprint(&b);
        assert_eq!(fa, fb);
        // Per-entity spot check.
        for (sa, sb) in a.ents.slots.iter().zip(b.ents.slots.iter()) {
            assert_eq!(sa.x.to_bits(), sb.x.to_bits(), "entity drift");
        }
    }
}
