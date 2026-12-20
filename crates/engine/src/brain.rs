//! The local self-evolving neural controller: a fixed-topology MLP whose
//! weights improve per nation through a (1+1) evolution strategy, evaluated
//! once per in-game season.
//!
//! Topology: 28 inputs → 24 tanh → 16 tanh → 20 tanh outputs, all in [-1, 1].
//! Input/output layouts are fixed by the constants below; `controllers`
//! builds the input vector and interprets the outputs, so a saved brain keeps
//! working across engine versions that don't change the layout.

use crate::rng::Rng;

pub const N_IN: usize = 28;
pub const H1: usize = 24;
pub const H2: usize = 16;
pub const N_OUT: usize = 20;
pub const N_W: usize = N_IN * H1 + H1 + H1 * H2 + H2 + H2 * N_OUT + N_OUT; // 1436

// Input layout (all roughly normalized to [-1, 1]):
pub const I_OUR_POWER: usize = 0; // log army strength vs initial
pub const I_ENEMY_POWER_TOP: usize = 1; // strongest neighbour strength (rel-scaled)
pub const I_ENEMY_POWER_2ND: usize = 2;
pub const I_ENEMY_POWER_WEAK: usize = 3;
pub const I_WAR_COUNT: usize = 4; // active wars / 3
pub const I_ALLY_COUNT: usize = 5;
pub const I_THREAT_BORDER: usize = 6; // enemy strength mass near our border
pub const I_FOOD_DAYS: usize = 7; // stock / 60 clipped
pub const I_GOLD: usize = 8; // log gold / 8
pub const I_POP_GROWTH: usize = 9; // last-season pop delta (scaled)
pub const I_CITIES: usize = 10; // cities / 6
pub const I_LOYALTY: usize = 11; // mean loyalty / 100 * 2 - 1
pub const I_GARRISON_RATIO: usize = 12; // garrison power / total power
pub const I_FIELD_RATIONS: usize = 13; // mean army rations / 8 * 2 - 1
pub const I_RECENT_BATTLES: usize = 14; // (won - lost) window / 5
pub const I_TERRITORY_TREND: usize = 15; // owned tiles delta last season (scaled)
pub const I_SIEGE_US: usize = 16; // sieges involving us / 2
pub const I_ENEMY_CITY_NEAR: usize = 17; // 1 - nearest enemy city dist / 120
pub const I_SEASON: usize = 18; // cos(2π·season/4)
pub const I_SEASON2: usize = 19; // sin(...)
pub const I_WAR_WEARY: usize = 20; // total war days / 400
pub const I_QUEUE: usize = 21; // recruitment queue length / 6
pub const I_UNREST: usize = 22; // min city loyalty / 100 * 2 - 1
pub const I_WALLS: usize = 23; // mean wall hp fraction * 2 - 1
pub const I_CAVALRY_SHARE: usize = 24;
pub const I_ARCHER_SHARE: usize = 25;
pub const I_SIEGE_ENGINES: usize = 26; // rams+catapults / 6
pub const I_PEACE_OFFERS: usize = 27; // pending offers / 2

// Output layout (all in [-1, 1] after tanh):
pub const O_AGGRESSION: usize = 0;
pub const O_CAUTION: usize = 1;
pub const O_RECRUIT: usize = 2;
pub const O_MIX_INF: usize = 3;
pub const O_MIX_ARCH: usize = 4;
pub const O_MIX_CAV: usize = 5;
pub const O_TAX: usize = 6;
pub const O_EXPAND: usize = 7;
pub const O_ALLY: usize = 8;
pub const O_GARRISON: usize = 9;
pub const O_PURSUE: usize = 10;
pub const O_RESERVE: usize = 11;
pub const O_FESTIVAL: usize = 12;
pub const O_RAID: usize = 13;
pub const O_MERCY: usize = 14;
pub const O_WALLS: usize = 15;
pub const O_SETTLE: usize = 16;
pub const O_PATIENCE: usize = 17;
pub const O_STAND: usize = 18; // army stance bias (defensive..aggressive)
pub const O_MERGE: usize = 19;

#[derive(Clone, Debug)]
pub struct Brain {
    pub w: Vec<f32>,
}

impl Brain {
    pub fn random(rng: &mut Rng) -> Brain {
        let mut w = vec![0.0f32; N_W];
        for i in 0..N_W {
            w[i] = rng.gauss() * 0.35;
        }
        Brain { w }
    }

    /// tanh MLP; input values are clamped to [-3, 3] for safety.
    pub fn forward(&self, input: &[f32]) -> [f32; N_OUT] {
        debug_assert_eq!(input.len(), N_IN);
        let mut h1 = [0.0f32; H1];
        let mut off = 0;
        for j in 0..H1 {
            let mut acc = 0.0;
            for i in 0..N_IN {
                let v = input[i].clamp(-3.0, 3.0);
                acc += v * self.w[off + i];
            }
            h1[j] = (acc + self.w[off + N_IN]).tanh();
            off += N_IN + 1;
        }
        let mut h2 = [0.0f32; H2];
        for j in 0..H2 {
            let mut acc = 0.0;
            for i in 0..H1 {
                acc += h1[i] * self.w[off + i];
            }
            h2[j] = (acc + self.w[off + H1]).tanh();
            off += H1 + 1;
        }
        let mut out = [0.0f32; N_OUT];
        for j in 0..N_OUT {
            let mut acc = 0.0;
            for i in 0..H2 {
                acc += h2[i] * self.w[off + i];
            }
            out[j] = (acc + self.w[off + H2]).tanh();
            off += H2 + 1;
        }
        out
    }
}

/// Metrics captured when a brain took charge; the season checkpoint scores
/// progress against it.
#[derive(Clone, Copy, Debug)]
pub struct EvalBase {
    pub territory: u32,
    pub cities: u32,
    pub gold: f32,
    pub food: f32,
    pub pop: u32,
    pub battles_won: u16,
    pub battles_lost: u16,
    pub day: u32,
}

/// One nation's evolving controller state.
#[derive(Clone, Debug)]
pub struct NeuroState {
    pub incumbent: Brain,
    pub candidate: Option<Brain>,
    /// true while the candidate is fielded for evaluation.
    pub fielded: bool,
    pub sigma: f32,
    pub generation: u32,
    pub accepts: u32,
    pub rejects: u32,
    pub reject_streak: u32,
    pub last_fitness: f32,
    pub best_fitness: f32,
    pub history: Vec<f32>,
    pub base: EvalBase,
    pub fitness_day: u32,
}

impl NeuroState {
    pub fn new(rng: &mut Rng) -> NeuroState {
        NeuroState {
            incumbent: Brain::random(rng),
            candidate: None,
            fielded: false,
            sigma: 0.12,
            generation: 0,
            accepts: 0,
            rejects: 0,
            reject_streak: 0,
            last_fitness: 0.0,
            best_fitness: f32::NEG_INFINITY,
            history: Vec::new(),
            base: EvalBase {
                territory: 0,
                cities: 0,
                gold: 0.0,
                food: 0.0,
                pop: 0,
                battles_won: 0,
                battles_lost: 0,
                day: 0,
            },
            fitness_day: 0,
        }
    }

    /// The brain that drives decisions right now.
    pub fn active(&self) -> &Brain {
        match (&self.candidate, self.fielded) {
            (Some(c), true) => c,
            _ => &self.incumbent,
        }
    }

    /// Breed a fresh candidate from whichever brain is active.
    pub fn spawn_candidate(&mut self, rng: &mut Rng) {
        let src = self.active().w.clone();
        let sigma = self.sigma;
        let mut cand = src;
        for i in 0..cand.len() {
            cand[i] += rng.gauss() * sigma;
            cand[i] = cand[i].clamp(-3.0, 3.0);
        }
        self.candidate = Some(Brain { w: cand });
        self.fielded = true;
    }

    pub fn clear_candidate(&mut self) {
        self.candidate = None;
        self.fielded = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-5
    }

    #[test]
    fn weight_count_matches_layout() {
        assert_eq!(N_W, N_IN * H1 + H1 + H1 * H2 + H2 + H2 * N_OUT + N_OUT);
    }

    #[test]
    fn forward_is_deterministic_and_bounded() {
        let mut rng = Rng::seeded(5);
        let b = Brain::random(&mut rng);
        let input: Vec<f32> = (0..N_IN)
            .map(|i| (i as f32 * 0.13 - 1.8).clamp(-1.0, 1.0))
            .collect();
        let o1 = b.forward(&input);
        let o2 = b.forward(&input);
        for i in 0..N_OUT {
            assert!(approx(o1[i], o2[i]));
            assert!(o1[i] >= -1.0 && o1[i] <= 1.0, "out of range");
        }
    }

    #[test]
    fn mutation_changes_behaviour() {
        let mut rng = Rng::seeded(6);
        let mut st = NeuroState::new(&mut rng);
        let input = vec![0.0; N_IN];
        let before = st.active().forward(&input);
        st.spawn_candidate(&mut rng);
        let after = st.active().forward(&input);
        let mut diff = 0.0;
        for i in 0..N_OUT {
            diff += (before[i] - after[i]).abs();
        }
        assert!(
            diff > 0.05,
            "candidate should behave differently, diff={diff}"
        );
    }

    #[test]
    fn clear_candidate_restores_incumbent() {
        let mut rng = Rng::seeded(7);
        let mut st = NeuroState::new(&mut rng);
        st.spawn_candidate(&mut rng);
        assert!(st.fielded);
        st.clear_candidate();
        assert!(!st.fielded);
        assert!(st.candidate.is_none());
    }
}
