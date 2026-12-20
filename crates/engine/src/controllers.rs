//! Nation controllers: the digest every planner sees, the shared Plan
//! interpreter, and the three control modes — hand-written rules, a
//! self-evolving neural network, and an LLM driven from the browser.

use crate::brain::{self, N_IN};
use crate::combat::hostile;
use crate::consts::*;
use crate::json::J;
use crate::world::*;

// ------------------------------------------------------------------ plan ----

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Task {
    Attack(CityId),
    Raid(CityId),
    Defend(f32, f32),
    Garrison(CityId),
    Merge(ArmyId),
    Hold,
    Settle,
}

#[derive(Clone, Debug, Default)]
pub struct Plan {
    pub wars: Vec<NationId>,
    pub peaces: Vec<NationId>,
    pub accept_peaces: Vec<NationId>,
    pub alliances: Vec<NationId>,
    pub accept_alliances: Vec<NationId>,
    pub tax: u8,
    pub festival: bool,
    /// (kind, count) recruit requests for today.
    pub recruits: Vec<(Kind, u16)>,
    pub orders: Vec<(ArmyId, Task)>,
    pub stance: u8,
}

fn nation_by_name(world: &World, name: &str) -> Option<NationId> {
    world.nations.iter().find(|n| n.name == name).map(|n| n.id)
}
fn city_by_name(world: &World, name: &str) -> Option<CityId> {
    world.cities.iter().find(|c| c.name == name).map(|c| c.id)
}
fn army_by_name(world: &World, name: &str) -> Option<ArmyId> {
    world
        .armies
        .iter()
        .find(|a| a.id != 0 && a.name == name)
        .map(|a| a.id)
}

// ---------------------------------------------------------------- digest ----

/// Everything a planner (human, LLM or net) may see about one nation.
pub fn build_digest(world: &World, nid: NationId) -> J {
    let mut cities = Vec::new();
    let mut food = 0.0;
    let mut pop = 0u32;
    let mut min_loyalty = 100u8;
    let mut armies = Vec::new();
    let mut my_units = 0usize;
    let mut my_power = 0.0f32;
    for c in &world.cities {
        if c.nation != nid {
            continue;
        }
        food += c.food;
        pop += c.pop;
        min_loyalty = min_loyalty.min(c.loyalty);
        cities.push(J::obj(vec![
            ("name", J::str(c.name.clone())),
            ("pop", J::int(c.pop)),
            ("food_days", J::num((c.food * 10.0).round() / 10.0)),
            ("loyalty", J::int(c.loyalty)),
            ("walls", J::num((c.wall_hp_frac() * 100.0).round() / 100.0)),
            (
                "garrison",
                J::int(
                    world
                        .ents
                        .slots
                        .iter()
                        .filter(|s| s.alive && s.home == c.id && s.is_unit())
                        .count() as i64,
                ),
            ),
            ("sieged", J::Bool(c.siege.is_some())),
        ]));
    }
    for a in &world.armies {
        if a.id == 0 || a.nation != nid {
            continue;
        }
        let mut p = 0.0;
        for &e in &a.ents {
            if let Some(s) = world.ents.get(e) {
                my_units += 1;
                my_power += (s.hp as f32) * (s.stat().atk as f32) * 0.1;
            }
        }
        p = a.power(world);
        armies.push(J::obj(vec![
            ("name", J::str(a.name.clone())),
            ("size", J::int(a.ents.len() as i64)),
            ("power", J::num((p * 10.0).round() / 10.0)),
            ("rations", J::num((a.rations * 10.0).round() / 10.0)),
            ("task", J::str(format!("{:?}", a.objective))),
        ]));
    }
    let mut enemies = Vec::new();
    for n in &world.nations {
        if !n.alive || n.id == nid || world.is_rebel(n.id) {
            continue;
        }
        let rel = if world.is_rebel(nid) {
            REL_PEACE
        } else {
            world.diplo.rel(nid, n.id)
        };
        let mut their_power = 0.0;
        for a in &world.armies {
            if a.id != 0 && a.nation == n.id {
                their_power += a.power(world);
            }
        }
        let mut their_units = 0usize;
        for s in world.ents.slots.iter() {
            if s.alive && s.is_unit() {
                if let Some(h) = world.city(s.home) {
                    if h.nation == n.id {
                        their_units += 1;
                    }
                }
                if s.army != 0 {
                    if let Some(a) = world.army(s.army) {
                        if a.nation == n.id {
                            their_units += 1;
                        }
                    }
                }
            }
        }
        let their_power = their_power + their_units as f32 * 8.0;
        enemies.push(J::obj(vec![
            ("name", J::str(n.name.clone())),
            (
                "relation",
                J::str(match rel {
                    REL_WAR => "war",
                    REL_ALLY => "ally",
                    _ => "peace",
                }),
            ),
            ("power", J::num((their_power * 10.0).round() / 10.0)),
            (
                "cities",
                J::int(world.cities.iter().filter(|c| c.nation == n.id).count() as i64),
            ),
        ]));
    }
    let recent: Vec<J> = world
        .events
        .ring
        .iter()
        .rev()
        .take(6)
        .map(|e| J::str(e.text.clone()))
        .collect();
    J::obj(vec![
        ("day", J::int(world.day)),
        (
            "season",
            J::str(SEASON_NAMES[season_of_day(world.day) as usize]),
        ),
        (
            "nation",
            J::str(
                world
                    .nations
                    .iter()
                    .find(|n| n.id == nid)
                    .map(|n| n.name.clone())
                    .unwrap_or_default(),
            ),
        ),
        (
            "gold",
            J::num(
                (world
                    .nations
                    .iter()
                    .find(|n| n.id == nid)
                    .map(|n| n.gold)
                    .unwrap_or(0.0)
                    * 10.0)
                    .round()
                    / 10.0,
            ),
        ),
        ("population", J::int(pop)),
        ("food_days", J::num((food * 10.0).round() / 10.0)),
        ("loyalty_min", J::int(min_loyalty)),
        ("units", J::int(my_units as i64)),
        ("power", J::num((my_power * 10.0).round() / 10.0)),
        ("cities", J::arr(cities)),
        ("armies", J::arr(armies)),
        ("neighbours", J::arr(enemies)),
        ("recent_events", J::arr(recent)),
    ])
}

// ------------------------------------------------------- shared measures ----

fn power_of(world: &World, nid: NationId) -> f32 {
    let mut p = 0.0;
    for a in &world.armies {
        if a.id != 0 && a.nation == nid {
            p += a.power(world);
        }
    }
    for s in world.ents.slots.iter() {
        if s.alive && s.is_unit() && s.army == 0 {
            if let Some(h) = world.city(s.home) {
                if h.nation == nid {
                    p += 14.0;
                }
            }
        }
    }
    for c in &world.cities {
        if c.nation == nid {
            p += 20.0; // walls & towers count for something
        }
    }
    p
}

fn at_war_with(world: &World, nid: NationId) -> Vec<NationId> {
    let mut out = Vec::new();
    for n in &world.nations {
        if n.id == nid || !n.alive || world.is_rebel(n.id) {
            continue;
        }
        if hostile(world, nid, n.id) {
            out.push(n.id);
        }
    }
    out
}

fn best_settle_spot(world: &mut World, nid: NationId) -> Option<(f32, f32)> {
    let size = world.size as i32;
    let mut best: Option<(f32, f32)> = None;
    let mut best_score = f32::MIN;
    for _ in 0..220 {
        let tx = 10 + world.rng.below((size - 20) as u32) as i32;
        let ty = 10 + world.rng.below((size - 20) as u32) as i32;
        let Some(i) = world.idx(tx, ty) else { continue };
        if world.owner[i] != OWNER_NONE || !world.walkable(tx, ty) {
            continue;
        }
        if world.biome[i] != Biome::Grass as u8 && world.biome[i] != Biome::Savanna as u8 {
            continue;
        }
        let mut own = f32::MAX;
        let mut foe = f32::MAX;
        for c in &world.cities {
            let d = ((c.cx - tx) * (c.cx - tx) + (c.cy - ty) * (c.cy - ty)) as f32;
            if c.nation == nid {
                own = own.min(d);
            } else if hostile(world, nid, c.nation) {
                foe = foe.min(d);
            } else {
                foe = foe.min(d * 0.5);
            }
        }
        if own < 22.0 * 22.0 {
            continue; // too near home
        }
        if foe < 26.0 * 26.0 {
            continue; // too near others
        }
        let score = -own.sqrt() * 0.6 - foe.sqrt() * 0.2;
        if score > best_score {
            best_score = score;
            best = Some((tx as f32 * TILE as f32 + 4.0, ty as f32 * TILE as f32 + 4.0));
        }
    }
    best
}

// ------------------------------------------------------------ day begin ----

pub fn day_begin(world: &mut World) {
    // Expire stale offers.
    let day = world.day;
    world
        .diplo
        .offers
        .retain(|(_, _, d)| day.saturating_sub(*d) < 3);
    world
        .diplo
        .peace_offers
        .retain(|(_, _, d)| day.saturating_sub(*d) < 3);

    let n_nations = world.nations.len();
    for ni in 0..n_nations {
        let (nid, ctrl, alive, is_rebel) = {
            let n = &world.nations[ni];
            (n.id, n.ctrl, n.alive, world.is_rebel(n.id))
        };
        if !alive || is_rebel {
            continue;
        }
        // Resolve incoming offers according to the standing orders (rules
        // answer inside plan_rules; neuro via mercy knob; LLM via schema).
        let plan: Option<Plan> = match ctrl {
            CtrlKind::Rules => Some(plan_rules(world, nid)),
            CtrlKind::Neuro => Some(plan_neuro(world, nid)),
            CtrlKind::Llm => plan_llm(world, nid),
        };
        if let Some(p) = plan {
            apply_plan(world, nid, p, "决策");
        }
    }
}

/// Per-tick LLM bookkeeping: drop requests that timed out in game time.
pub fn llm_housekeeping(world: &mut World) {
    let day = world.day;
    let rebel_slot = world.rebel_slot;
    let mut expired: Vec<NationId> = Vec::new();
    for n in world.nations.iter_mut() {
        let is_rebel = n.id == REBEL_ID || n.id == rebel_slot;
        if n.ctrl != CtrlKind::Llm || !n.alive || is_rebel {
            continue;
        }
        if n.llm.pending_since_day != 0 && day > n.llm.pending_since_day + 2 {
            n.llm.pending_since_day = 0;
            n.llm.pending_payload.clear();
            n.llm.errors += 1;
            n.llm.last_error = "响应超时，本轮降级为本地规则".into();
            expired.push(n.id);
        }
    }
    for nid in expired {
        push_llm_log(world, nid, "超时", false);
    }
}

fn push_llm_log(world: &mut World, nid: NationId, note: &str, ok: bool) {
    if let Some(n) = world.nations.iter_mut().find(|n| n.id == nid) {
        n.llm.log.push((world.day, note.to_string(), ok));
        if n.llm.log.len() > 24 {
            n.llm.log.remove(0);
        }
    }
}

// --------------------------------------------------------------- rules ----

pub fn plan_rules(world: &mut World, nid: NationId) -> Plan {
    let mut p = Plan::default();
    if world.is_rebel(nid) {
        return p; // rebels act through their own mini-strategy in econ
    }
    let my_power = power_of(world, nid);
    let wars = at_war_with(world, nid);
    let gold = world
        .nations
        .iter()
        .find(|n| n.id == nid)
        .map(|n| n.gold)
        .unwrap_or(0.0);
    let my_cities: Vec<(CityId, u8)> = world
        .cities
        .iter()
        .filter(|c| c.nation == nid)
        .map(|c| (c.id, c.loyalty))
        .collect();
    let min_loyalty = my_cities.iter().map(|c| c.1).min().unwrap_or(70);

    // --- diplomacy ---------------------------------------------------------
    // Consider one new war per day when clearly stronger and not busy.
    if wars.is_empty() && my_cities.len() >= 1 {
        let mut best: Option<(f32, NationId)> = None;
        for n in &world.nations {
            if !n.alive || n.id == nid || world.is_rebel(n.id) {
                continue;
            }
            if world.diplo.rel(nid, n.id) == REL_WAR || world.diplo.rel(nid, n.id) == REL_ALLY {
                continue;
            }
            if world.diplo.treaty(nid, n.id) > world.day {
                continue;
            }
            let their = power_of(world, n.id);
            let ratio = my_power / (their + 1.0);
            if ratio > 1.6 && their > 40.0 {
                if best.map(|(br, _)| ratio > br).unwrap_or(true) {
                    best = Some((ratio, n.id));
                }
            }
        }
        if let Some((_, target)) = best {
            p.wars.push(target);
        }
    }
    // Sue for peace when losing badly or exhausted.
    for foe in &wars {
        let their = power_of(world, *foe);
        if my_power < their * 0.6 || world.diplo.war_days_of(nid, *foe) > 420 {
            p.peaces.push(*foe);
        }
    }
    // Accept incoming peace if losing or long war.
    for (from, to, _) in world.diplo.peace_offers.clone() {
        if to == nid {
            let their = power_of(world, from);
            if my_power < their * 0.8 || world.diplo.war_days_of(nid, from) > 360 {
                p.accept_peaces.push(from);
            }
        }
    }
    // Alliances against a common bully.
    for n in &world.nations {
        if !n.alive || n.id == nid || world.is_rebel(n.id) {
            continue;
        }
        if world.diplo.rel(nid, n.id) != REL_PEACE {
            continue;
        }
        let shared_enemy = wars.iter().any(|w| world.diplo.rel(n.id, *w) == REL_WAR);
        let strong_enemy = wars.iter().any(|w| power_of(world, *w) > my_power * 1.7);
        if shared_enemy && strong_enemy && my_cities.len() >= 2 {
            p.alliances.push(n.id);
            break;
        }
    }
    for (from, to, _) in world.diplo.offers.clone() {
        if to == nid {
            // Accept when the proposer fights our enemy.
            if at_war_with(world, from).iter().any(|w| wars.contains(w)) {
                p.accept_alliances.push(from);
            }
        }
    }

    // --- domestic ----------------------------------------------------------
    p.tax = if min_loyalty < 45 {
        0
    } else if gold < 120.0 && min_loyalty > 60 {
        2
    } else {
        1
    };
    if min_loyalty < 40 && gold > 60.0 {
        p.festival = true;
    }

    // --- recruitment -------------------------------------------------------
    let mut budget = gold * 0.55;
    let threatened = !wars.is_empty();
    let mut want: Vec<(Kind, u16)> = Vec::new();
    if threatened {
        want.push((Kind::Sword, 3));
        want.push((Kind::Spear, 2));
        want.push((Kind::Archer, 2));
        if world.rng.chance(0.5) {
            want.push((Kind::Cavalry, 1));
        }
        // One engine of each when planning a storm.
        let has_ram = world
            .ents
            .slots
            .iter()
            .any(|s| s.alive && s.kind == Kind::Ram && side_nation(world, s) == nid);
        let has_cat = world
            .ents
            .slots
            .iter()
            .any(|s| s.alive && s.kind == Kind::Catapult && side_nation(world, s) == nid);
        if !has_ram {
            want.push((Kind::Ram, 1));
        }
        if !has_cat {
            want.push((Kind::Catapult, 1));
        }
    } else {
        want.push((Kind::Sword, 1));
        if world.rng.chance(0.4) {
            want.push((Kind::Archer, 1));
        }
    }
    if my_cities.len() < 4 && wars.is_empty() && gold > 150.0 {
        want.push((Kind::Settler, 1));
    }
    for (kind, n) in want {
        let cost = KIND_TABLE[kind as usize].gold as f32 * n as f32;
        if budget >= cost {
            budget -= cost;
            p.recruits.push((kind, n));
        }
    }

    // --- army orders -------------------------------------------------------
    let mut mine: Vec<ArmyId> = world
        .armies
        .iter()
        .filter(|a| a.id != 0 && a.nation == nid && !a.ents.is_empty())
        .map(|a| a.id)
        .collect();
    mine.sort_by_key(|&aid| std::cmp::Reverse(world.army(aid).map(|a| a.ents.len()).unwrap_or(0)));
    p.stance = if threatened { 2 } else { 0 };
    for (k, &aid) in mine.iter().enumerate() {
        let n_members = world.army(aid).map(|a| a.ents.len()).unwrap_or(0);
        let has_settler = world
            .army(aid)
            .map(|a| {
                a.ents
                    .iter()
                    .any(|&e| world.ents.get(e).map(|x| x.kind) == Some(Kind::Settler))
            })
            .unwrap_or(false);
        if has_settler {
            if let Some(spot) = best_settle_spot(world, nid) {
                if let Some(a) = world.army_mut(aid) {
                    a.objective = Objective::FoundCity(spot.0, spot.1);
                    a.camping = false;
                }
                continue;
            }
        }
        if n_members < 7 && mine.len() > 1 {
            // Merge into the biggest.
            if let Some(big) = mine.first() {
                p.orders.push((aid, Task::Merge(*big)));
            }
            continue;
        }
        if k == 0 && threatened {
            // Storm the weakest enemy city.
            let mut best: Option<(f32, CityId)> = None;
            for c in &world.cities {
                if !hostile(world, nid, c.nation) {
                    continue;
                }
                let d = world
                    .army(aid)
                    .map(|a| {
                        ((c.cx as f32 * TILE as f32 - a.x).powi(2)
                            + (c.cy as f32 * TILE as f32 - a.y).powi(2))
                        .sqrt()
                    })
                    .unwrap_or(999.0);
                let score = (1.0 - c.wall_hp_frac()) * 100.0 + c.loyalty as f32 * 0.3 - d * 0.08;
                if best.map(|(bs, _)| score > bs).unwrap_or(true) {
                    best = Some((score, c.id));
                }
            }
            if let Some((_, cid)) = best {
                let cav_share = world
                    .army(aid)
                    .map(|a| a.count(world, Kind::Cavalry) as f32 / a.ents.len() as f32)
                    .unwrap_or(0.0);
                if cav_share > 0.45 {
                    p.orders.push((aid, Task::Raid(cid)));
                } else {
                    p.orders.push((aid, Task::Attack(cid)));
                }
            }
        } else if k == 1 && threatened {
            // Guard the least loyal city.
            if let Some(weak) = my_cities.iter().min_by_key(|c| c.1) {
                p.orders.push((aid, Task::Garrison(weak.0)));
            }
        } else if !threatened && k == 0 {
            if let Some(weak) = my_cities.iter().min_by_key(|c| c.1) {
                p.orders.push((aid, Task::Garrison(weak.0)));
            }
        } else {
            p.orders.push((aid, Task::Hold));
        }
    }
    p
}

fn side_nation(world: &World, s: &Ent) -> NationId {
    if s.army != 0 {
        if let Some(a) = world.army(s.army) {
            return a.nation;
        }
    }
    if s.home != 0 {
        if let Some(c) = world.city(s.home) {
            return c.nation;
        }
    }
    255
}

// ---------------------------------------------------------------- neuro ----

pub fn plan_neuro(world: &mut World, nid: NationId) -> Plan {
    let idx = world.nations.iter().position(|n| n.id == nid).unwrap_or(0);
    let Some(st) = world.brains.get(idx).and_then(|b| b.as_ref()) else {
        return plan_rules(world, nid);
    };
    let input = build_input(world, nid);
    let out = st.active().forward(&input);
    interpret_knobs(world, nid, &out)
}

/// 28 normalized inputs, layout fixed by `brain.rs`.
pub fn build_input(world: &World, nid: NationId) -> Vec<f32> {
    let mut v = vec![0.0f32; N_IN];
    let my_power = power_of(world, nid);
    v[brain::I_OUR_POWER] = ((my_power / 300.0) - 1.0).clamp(-1.0, 1.0);
    // Neighbour powers, sorted.
    let mut others: Vec<(f32, NationId)> = world
        .nations
        .iter()
        .filter(|n| n.alive && n.id != nid && !world.is_rebel(n.id))
        .map(|n| (power_of(world, n.id), n.id))
        .collect();
    others.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    if !others.is_empty() {
        v[brain::I_ENEMY_POWER_TOP] = (others[0].0 / 300.0 - 1.0).clamp(-1.0, 1.0);
    }
    if others.len() > 1 {
        v[brain::I_ENEMY_POWER_2ND] = (others[1].0 / 300.0 - 1.0).clamp(-1.0, 1.0);
    }
    if let Some((weakest, _)) = others.last() {
        v[brain::I_ENEMY_POWER_WEAK] = (*weakest / 300.0 - 1.0).clamp(-1.0, 1.0);
    }
    let wars = at_war_with(world, nid);
    v[brain::I_WAR_COUNT] = (wars.len() as f32 / 3.0).min(1.0);
    let allies = world
        .nations
        .iter()
        .filter(|n| n.id != nid && !world.is_rebel(n.id) && world.diplo.rel(nid, n.id) == REL_ALLY)
        .count();
    v[brain::I_ALLY_COUNT] = (allies as f32 / 3.0).min(1.0);
    // Border threat: hostile armies near my cities.
    let mut threat = 0.0;
    for a in &world.armies {
        if a.id != 0 && hostile(world, nid, a.nation) {
            for c in &world.cities {
                if c.nation == nid {
                    let d = ((a.x - c.cx as f32 * TILE as f32).powi(2)
                        + (a.y - c.cy as f32 * TILE as f32).powi(2))
                    .sqrt();
                    if d < 90.0 * TILE as f32 {
                        threat += a.power(world);
                    }
                }
            }
        }
    }
    v[brain::I_THREAT_BORDER] = (threat / 200.0 - 1.0).clamp(-1.0, 1.0);
    let my_cities: Vec<&City> = world.cities.iter().filter(|c| c.nation == nid).collect();
    let food = my_cities.iter().map(|c| c.food).fold(0.0, f32::max);
    v[brain::I_FOOD_DAYS] = (food / 60.0).clamp(0.0, 1.0) * 2.0 - 1.0;
    let gold = world
        .nations
        .iter()
        .find(|n| n.id == nid)
        .map(|n| n.gold)
        .unwrap_or(0.0);
    v[brain::I_GOLD] = ((gold + 1.0).ln() / 6.5 - 1.0).clamp(-1.0, 1.0);
    v[brain::I_POP_GROWTH] = 0.0;
    v[brain::I_CITIES] = (my_cities.len() as f32 / 6.0).min(1.0) * 2.0 - 1.0;
    let loyalty =
        my_cities.iter().map(|c| c.loyalty).sum::<u8>() as f32 / my_cities.len().max(1) as f32;
    v[brain::I_LOYALTY] = loyalty / 50.0 - 1.0;
    let garrison_units = world
        .ents
        .slots
        .iter()
        .filter(|s| s.alive && s.is_unit() && side_nation(world, s) == nid && s.army == 0)
        .count();
    let all_units = world
        .ents
        .slots
        .iter()
        .filter(|s| s.alive && s.is_unit() && side_nation(world, s) == nid)
        .count()
        .max(1);
    v[brain::I_GARRISON_RATIO] = (garrison_units as f32 / all_units as f32) * 2.0 - 1.0;
    let rations = world
        .armies
        .iter()
        .filter(|a| a.id != 0 && a.nation == nid)
        .map(|a| a.rations)
        .sum::<f32>()
        / 1.0;
    v[brain::I_FIELD_RATIONS] = (rations / 16.0).clamp(0.0, 1.0) * 2.0 - 1.0;
    v[brain::I_RECENT_BATTLES] = 0.0;
    let territory = world.owner.iter().filter(|&&o| o == nid).count();
    v[brain::I_TERRITORY_TREND] = 0.0;
    v[brain::I_SIEGE_US] =
        (my_cities.iter().filter(|c| c.siege.is_some()).count() as f32 / 2.0).min(1.0);
    let mut nearest_foe = f32::MAX;
    for c in &world.cities {
        if hostile(world, nid, c.nation) {
            for mine in &my_cities {
                let d = ((c.cx - mine.cx) * (c.cx - mine.cx) + (c.cy - mine.cy) * (c.cy - mine.cy))
                    as f32;
                nearest_foe = nearest_foe.min(d.sqrt());
            }
        }
    }
    v[brain::I_ENEMY_CITY_NEAR] = if nearest_foe == f32::MAX {
        -1.0
    } else {
        1.0 - (nearest_foe / 120.0).min(1.0) * 2.0
    };
    let s = season_of_day(world.day) as f32;
    v[brain::I_SEASON] = (s * std::f32::consts::TAU / 4.0).cos();
    v[brain::I_SEASON2] = (s * std::f32::consts::TAU / 4.0).sin();
    let mut weary = 0u32;
    for n in &world.nations {
        if n.id != nid && !world.is_rebel(n.id) {
            weary += world.diplo.war_days[nid as usize][n.id as usize];
        }
    }
    v[brain::I_WAR_WEARY] = (weary as f32 / 400.0).min(1.0);
    let queue: usize = my_cities.iter().map(|c| c.prod.len()).sum();
    v[brain::I_QUEUE] = (queue as f32 / 6.0).min(1.0) * 2.0 - 1.0;
    let unrest = my_cities.iter().map(|c| c.loyalty).min().unwrap_or(70);
    v[brain::I_UNREST] = unrest as f32 / 50.0 - 1.0;
    let walls =
        my_cities.iter().map(|c| c.wall_hp_frac()).sum::<f32>() / my_cities.len().max(1) as f32;
    v[brain::I_WALLS] = walls * 2.0 - 1.0;
    let mine_units: Vec<&Ent> = world
        .ents
        .slots
        .iter()
        .filter(|s| s.alive && s.is_unit() && side_nation(world, s) == nid)
        .collect();
    let n_mine = mine_units.len().max(1) as f32;
    v[brain::I_CAVALRY_SHARE] = mine_units
        .iter()
        .filter(|s| s.kind == Kind::Cavalry)
        .count() as f32
        / n_mine
        * 2.0
        - 1.0;
    v[brain::I_ARCHER_SHARE] =
        mine_units.iter().filter(|s| s.kind == Kind::Archer).count() as f32 / n_mine * 2.0 - 1.0;
    v[brain::I_SIEGE_ENGINES] = (mine_units
        .iter()
        .filter(|s| s.kind == Kind::Ram || s.kind == Kind::Catapult)
        .count() as f32
        / 6.0)
        .min(1.0);
    v[brain::I_PEACE_OFFERS] = (world
        .diplo
        .peace_offers
        .iter()
        .filter(|(_, to, _)| *to == nid)
        .count() as f32
        / 2.0)
        .min(1.0);
    let _ = territory;
    v
}

/// Turn network outputs into a validated Plan.
pub fn interpret_knobs(world: &mut World, nid: NationId, out: &[f32; brain::N_OUT]) -> Plan {
    let mut p = Plan::default();
    if world.is_rebel(nid) {
        return p;
    }
    let my_power = power_of(world, nid);
    let wars = at_war_with(world, nid);
    // War appetite: aggression up, caution down, and a real power edge.
    if wars.is_empty() && out[brain::O_AGGRESSION] > 0.35 && out[brain::O_CAUTION] < 0.3 {
        let mut best: Option<(f32, NationId)> = None;
        for n in &world.nations {
            if !n.alive || n.id == nid || world.is_rebel(n.id) {
                continue;
            }
            if world.diplo.rel(nid, n.id) != REL_PEACE {
                continue;
            }
            if world.diplo.treaty(nid, n.id) > world.day {
                continue;
            }
            let their = power_of(world, n.id);
            let need = 1.8 - out[brain::O_AGGRESSION] as f32 * 0.6;
            let ratio = my_power / (their + 1.0);
            if ratio > need.max(1.05) {
                if best.map(|(bs, _)| ratio > bs).unwrap_or(true) {
                    best = Some((ratio, n.id));
                }
            }
        }
        if let Some((_, t)) = best {
            p.wars.push(t);
        }
    }
    for foe in &wars {
        let their = power_of(world, *foe);
        if my_power < their * (0.75 - out[brain::O_MERCY] as f32 * 0.2)
            || world.diplo.war_days_of(nid, *foe) > 420
        {
            p.peaces.push(*foe);
        }
    }
    for (from, to, _) in world.diplo.peace_offers.clone() {
        if to == nid {
            if out[brain::O_MERCY] > -0.1 {
                p.accept_peaces.push(from);
            }
        }
    }
    if out[brain::O_ALLY] > 0.45 {
        for n in &world.nations {
            if n.alive
                && n.id != nid
                && !world.is_rebel(n.id)
                && world.diplo.rel(nid, n.id) == REL_PEACE
            {
                p.alliances.push(n.id);
                break;
            }
        }
    }
    for (from, to, _) in world.diplo.offers.clone() {
        if to == nid && out[brain::O_ALLY] > 0.0 {
            p.accept_alliances.push(from);
        }
    }
    // Domestic.
    p.tax = if out[brain::O_TAX] > 0.33 {
        2
    } else if out[brain::O_TAX] < -0.33 {
        0
    } else {
        1
    };
    let min_loyalty = world
        .cities
        .iter()
        .filter(|c| c.nation == nid)
        .map(|c| c.loyalty)
        .min()
        .unwrap_or(70);
    if out[brain::O_FESTIVAL] > 0.5 && min_loyalty < 60 {
        p.festival = true;
    }
    // Recruits.
    let gold = world
        .nations
        .iter()
        .find(|n| n.id == nid)
        .map(|n| n.gold)
        .unwrap_or(0.0);
    let volume = ((out[brain::O_RECRUIT] + 1.0) * 0.5 * gold * 0.6) as i32;
    let mut weights = [
        out[brain::O_MIX_INF] + 1.2,
        (out[brain::O_MIX_ARCH] + 1.0) * 1.15,
        (out[brain::O_MIX_CAV] + 1.0) * 0.85,
    ];
    let wsum: f32 = weights.iter().sum::<f32>().max(0.2);
    for w in weights.iter_mut() {
        *w /= wsum;
    }
    let n_inf = (volume as f32 * weights[0] / KIND_TABLE[Kind::Sword as usize].gold as f32) as u16;
    let n_arch =
        (volume as f32 * weights[1] / KIND_TABLE[Kind::Archer as usize].gold as f32) as u16;
    let n_cav =
        (volume as f32 * weights[2] / KIND_TABLE[Kind::Cavalry as usize].gold as f32) as u16;
    if n_inf > 0 {
        p.recruits.push((Kind::Sword, n_inf.min(4)));
    }
    if n_arch > 0 {
        p.recruits.push((Kind::Archer, n_arch.min(4)));
    }
    if n_cav > 0 {
        p.recruits.push((Kind::Cavalry, n_cav.min(3)));
    }
    if !wars.is_empty() {
        let has_ram = world
            .ents
            .slots
            .iter()
            .any(|s| s.alive && s.kind == Kind::Ram && side_nation(world, s) == nid);
        if !has_ram {
            p.recruits.push((Kind::Ram, 1));
        }
    }
    let my_cities = world.cities.iter().filter(|c| c.nation == nid).count();
    if out[brain::O_SETTLE] > 0.15 && my_cities < 5 && wars.is_empty() {
        p.recruits.push((Kind::Settler, 1));
    }
    // Orders.
    let mut mine: Vec<ArmyId> = world
        .armies
        .iter()
        .filter(|a| a.id != 0 && a.nation == nid && !a.ents.is_empty())
        .map(|a| a.id)
        .collect();
    mine.sort_by_key(|&aid| std::cmp::Reverse(world.army(aid).map(|a| a.ents.len()).unwrap_or(0)));
    p.stance = if out[brain::O_STAND] > 0.33 {
        2
    } else if out[brain::O_STAND] < -0.33 {
        0
    } else {
        1
    };
    for (k, &aid) in mine.iter().enumerate() {
        let has_settler = world
            .army(aid)
            .map(|a| {
                a.ents
                    .iter()
                    .any(|&e| world.ents.get(e).map(|x| x.kind) == Some(Kind::Settler))
            })
            .unwrap_or(false);
        if has_settler {
            if let Some(spot) = best_settle_spot(world, nid) {
                if let Some(a) = world.army_mut(aid) {
                    a.objective = Objective::FoundCity(spot.0, spot.1);
                    a.camping = false;
                }
            }
            continue;
        }
        let members = world.army(aid).map(|a| a.ents.len()).unwrap_or(0);
        if members < 7 && mine.len() > 1 {
            if let Some(big) = mine.first() {
                p.orders.push((aid, Task::Merge(*big)));
            }
            continue;
        }
        if k == 0 && !wars.is_empty() {
            let mut best: Option<(f32, CityId)> = None;
            for c in &world.cities {
                if !hostile(world, nid, c.nation) {
                    continue;
                }
                let d = world
                    .army(aid)
                    .map(|a| {
                        ((c.cx as f32 * TILE as f32 - a.x).powi(2)
                            + (c.cy as f32 * TILE as f32 - a.y).powi(2))
                        .sqrt()
                    })
                    .unwrap_or(999.0);
                let score = (1.0 - c.wall_hp_frac()) * 100.0 - d * 0.08;
                if best.map(|(bs, _)| score > bs).unwrap_or(true) {
                    best = Some((score, c.id));
                }
            }
            if let Some((_, cid)) = best {
                if out[brain::O_RAID] > 0.5 {
                    p.orders.push((aid, Task::Raid(cid)));
                } else {
                    p.orders.push((aid, Task::Attack(cid)));
                }
            }
        } else if k == 1 {
            if let Some(weak) = world
                .cities
                .iter()
                .filter(|c| c.nation == nid)
                .min_by_key(|c| c.loyalty)
            {
                p.orders.push((aid, Task::Garrison(weak.id)));
            }
        } else {
            p.orders.push((aid, Task::Hold));
        }
    }
    p
}

// ------------------------------------------------------------------ llm ----

/// LLM decision for one day. Real mode emits a request and returns None this
/// cycle; simulated mode answers locally with rules plus jitter.
pub fn plan_llm(world: &mut World, nid: NationId) -> Option<Plan> {
    let (mode, pending, cap, sent_today) = {
        let n = world.nations.iter().find(|n| n.id == nid)?;
        (
            n.llm.mode,
            n.llm.pending_since_day != 0,
            n.llm.calls_per_day,
            0u32,
        )
    };
    if pending {
        return None;
    }
    if mode == 0 {
        // Simulated: rules with a temperature wobble.
        let mut p = plan_rules(world, nid);
        if world.rng.chance(0.3) && !p.recruits.is_empty() {
            if let Some(last) = p.recruits.last_mut() {
                last.1 = last.1.saturating_sub(1).max(1);
            }
        }
        if let Some(n) = world.nations.iter_mut().find(|n| n.id == nid) {
            n.llm.ok += 1;
            n.llm.sent += 1;
        }
        return Some(p);
    }
    let _ = (cap, sent_today);
    // Real endpoint: queue a request for the browser.
    let digest = crate::json::write(&build_digest(world, nid));
    let payload = format!("{{\"nation\":{},\"digest\":{}}}", nid, digest);
    if let Some(n) = world.nations.iter_mut().find(|n| n.id == nid) {
        if n.llm.sent > 100_000 {
            return None;
        }
        n.llm.pending_since_day = world.day;
        n.llm.pending_payload = payload.clone();
        n.llm.sent += 1;
    }
    world.llm_outbox.push((nid, payload));
    None
}

/// Browser answered a request (ok or failed).
pub fn ingest_llm_result(world: &mut World, nid: NationId, ok: bool, text: &str, latency_ms: u32) {
    let pending = world
        .nations
        .iter()
        .find(|n| n.id == nid)
        .map(|n| n.llm.pending_since_day != 0)
        .unwrap_or(false);
    if let Some(n) = world.nations.iter_mut().find(|n| n.id == nid) {
        n.llm.pending_since_day = 0;
        n.llm.pending_payload.clear();
        n.llm.last_latency_ms = latency_ms;
    }
    if !pending {
        return;
    }
    if !ok {
        if let Some(n) = world.nations.iter_mut().find(|n| n.id == nid) {
            n.llm.errors += 1;
            n.llm.last_error = text.chars().take(160).collect();
        }
        push_llm_log(world, nid, "请求失败", false);
        let p = plan_rules(world, nid);
        apply_plan(world, nid, p, "降级");
        return;
    }
    if let Some(n) = world.nations.iter_mut().find(|n| n.id == nid) {
        n.llm.ok += 1;
    }
    push_llm_log(world, nid, "已回复", true);
    match crate::json::parse(text.as_bytes()) {
        Ok(v) => {
            let plan = plan_from_llm_json(world, &v);
            apply_plan(world, nid, plan, "LLM");
        }
        Err(e) => {
            if let Some(n) = world.nations.iter_mut().find(|n| n.id == nid) {
                n.llm.errors += 1;
                n.llm.last_error = format!("JSON 解析失败 @{:?}: {}", e.at, e.msg);
            }
            let p = plan_rules(world, nid);
            apply_plan(world, nid, p, "降级");
        }
    }
}

/// Map an LLM's JSON answer onto a Plan (names in, ids out).
pub fn plan_from_llm_json(world: &World, v: &J) -> Plan {
    let mut p = Plan::default();
    let names = |j: &J, key: &str| -> Vec<String> {
        j.get(key)
            .and_then(|x| x.as_arr())
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default()
    };
    for n in names(v, "wars") {
        if let Some(id) = nation_by_name(world, &n) {
            p.wars.push(id);
        }
    }
    for n in names(v, "peace") {
        if let Some(id) = nation_by_name(world, &n) {
            p.peaces.push(id);
        }
    }
    for n in names(v, "accept_peace") {
        if let Some(id) = nation_by_name(world, &n) {
            p.accept_peaces.push(id);
        }
    }
    for n in names(v, "alliances") {
        if let Some(id) = nation_by_name(world, &n) {
            p.alliances.push(id);
        }
    }
    for n in names(v, "accept_alliance") {
        if let Some(id) = nation_by_name(world, &n) {
            p.accept_alliances.push(id);
        }
    }
    p.tax = match v.get("tax").and_then(|x| x.as_str()).unwrap_or("normal") {
        "low" => 0,
        "high" => 2,
        _ => 1,
    };
    p.festival = v.get("festival").and_then(|x| x.as_bool()).unwrap_or(false);
    if let Some(rec) = v.get("recruit") {
        let get = |k: &str| -> u16 {
            rec.get(k)
                .and_then(|x| x.as_i64())
                .unwrap_or(0)
                .clamp(0, 12) as u16
        };
        let pairs = [
            ("sword", Kind::Sword),
            ("spear", Kind::Spear),
            ("archer", Kind::Archer),
            ("cavalry", Kind::Cavalry),
            ("ram", Kind::Ram),
            ("catapult", Kind::Catapult),
            ("settler", Kind::Settler),
        ];
        for (k, kind) in pairs {
            let n = get(k);
            if n > 0 {
                p.recruits.push((kind, n));
            }
        }
    }
    if let Some(orders) = v.get("orders").and_then(|x| x.as_arr()) {
        for o in orders {
            let army = o
                .get("army")
                .and_then(|x| x.as_str())
                .and_then(|n| army_by_name(world, n));
            let Some(army) = army else { continue };
            let task = o.get("task").and_then(|x| x.as_str()).unwrap_or("hold");
            let target = o
                .get("target")
                .and_then(|x| x.as_str())
                .and_then(|n| city_by_name(world, n));
            let t = match task {
                "attack" => target.map(Task::Attack).unwrap_or(Task::Hold),
                "raid" => target.map(Task::Raid).unwrap_or(Task::Hold),
                "garrison" => target.map(Task::Garrison).unwrap_or(Task::Hold),
                "defend" => match (
                    o.get("x").and_then(|x| x.as_f64()),
                    o.get("y").and_then(|y| y.as_f64()),
                ) {
                    (Some(x), Some(y)) => Task::Defend(x as f32, y as f32),
                    _ => Task::Hold,
                },
                "merge" => o
                    .get("army2")
                    .and_then(|x| x.as_str())
                    .and_then(|n| army_by_name(world, n))
                    .map(Task::Merge)
                    .unwrap_or(Task::Hold),
                "settle" => Task::Settle,
                _ => Task::Hold,
            };
            p.orders.push((army, t));
        }
    }
    p.stance = match v
        .get("stance")
        .and_then(|x| x.as_str())
        .unwrap_or("balanced")
    {
        "aggressive" => 2,
        "defensive" => 0,
        _ => 1,
    };
    p
}

// ---------------------------------------------------------- interpreter ----

/// Validate and apply one nation's plan; returns how many orders took effect.
pub fn apply_plan(world: &mut World, nid: NationId, plan: Plan, source: &str) -> usize {
    let mut applied = 0usize;
    if world.is_rebel(nid) {
        return 0;
    }
    let day = world.day;
    let name = world
        .nations
        .iter()
        .find(|n| n.id == nid)
        .map(|n| n.name.clone())
        .unwrap_or_default();

    // Wars.
    for t in plan.wars.clone() {
        if t == nid || world.is_rebel(t) {
            continue;
        }
        let Some((t_alive, t_name)) = world
            .nations
            .iter()
            .find(|n| n.id == t)
            .map(|n| (n.alive, n.name.clone()))
        else {
            continue;
        };
        if !t_alive {
            continue;
        }
        if world.diplo.rel(nid, t) == REL_WAR {
            continue;
        }
        if world.diplo.treaty(nid, t) > day {
            continue;
        }
        if world.diplo.rel(nid, t) == REL_ALLY {
            world.push_event(2, format!("{name}背弃了与{}的同盟", t_name));
        }
        world.diplo.set_rel(nid, t, REL_WAR);
        world.push_event(3, format!("{name}向{}宣战", t_name));
        applied += 1;
    }
    // Peace proposals.
    for t in plan.peaces.clone() {
        if t == nid || world.diplo.rel(nid, t) != REL_WAR {
            continue;
        }
        if !world
            .diplo
            .peace_offers
            .iter()
            .any(|&(f, to, _)| f == nid && to == t)
        {
            world.diplo.peace_offers.push((nid, t, day));
            world.push_event(
                1,
                format!(
                    "{name}向{}递出了橄榄枝",
                    world
                        .nations
                        .iter()
                        .find(|n| n.id == t)
                        .map(|n| n.name.clone())
                        .unwrap_or_default()
                ),
            );
        }
    }
    // Accepting peace.
    for t in plan.accept_peaces.clone() {
        let has_offer = world
            .diplo
            .peace_offers
            .iter()
            .any(|&(f, to, _)| to == nid && f == t && world.diplo.rel(nid, t) == REL_WAR);
        if !has_offer {
            continue;
        }
        world.diplo.set_rel(nid, t, REL_PEACE);
        world.diplo.set_treaty(nid, t, day + 180);
        world
            .diplo
            .peace_offers
            .retain(|&(f, to, _)| !(f == t && to == nid));
        // End sieges between the two.
        for c in world.cities.iter_mut() {
            if let Some(s) = c.siege.as_ref() {
                if (s.besieger == nid && c.nation == t) || (s.besieger == t && c.nation == nid) {
                    c.siege = None;
                }
            }
        }
        world.push_event(
            1,
            format!(
                "{name}与{}罢兵言和，约定至少休战180天",
                world
                    .nations
                    .iter()
                    .find(|n| n.id == t)
                    .map(|n| n.name.clone())
                    .unwrap_or_default()
            ),
        );
        applied += 1;
    }
    // Alliance offers / accepts.
    for t in plan.alliances.clone() {
        if t == nid || world.diplo.rel(nid, t) != REL_PEACE || world.is_rebel(t) {
            continue;
        }
        if !world
            .diplo
            .offers
            .iter()
            .any(|&(f, to, _)| f == nid && to == t)
        {
            world.diplo.offers.push((nid, t, day));
        }
    }
    for t in plan.accept_alliances.clone() {
        let has = world
            .diplo
            .offers
            .iter()
            .any(|&(f, to, _)| to == nid && f == t && world.diplo.rel(nid, t) == REL_PEACE);
        if !has {
            continue;
        }
        world.diplo.set_rel(nid, t, REL_ALLY);
        world
            .diplo
            .offers
            .retain(|&(f, to, _)| !(f == t && to == nid));
        world.push_event(
            1,
            format!(
                "{name}与{}结为同盟",
                world
                    .nations
                    .iter()
                    .find(|n| n.id == t)
                    .map(|n| n.name.clone())
                    .unwrap_or_default()
            ),
        );
        applied += 1;
    }
    // Tax & festival.
    for c in world.cities.iter_mut() {
        if c.nation == nid {
            c.tax = plan.tax;
        }
    }
    if plan.festival {
        if let Some(n) = world.nations.iter_mut().find(|n| n.id == nid) {
            n.festival_today = true;
        }
    }
    // Recruitment: charge gold up front, spread over cities.
    let mut budget = world
        .nations
        .iter()
        .find(|n| n.id == nid)
        .map(|n| n.gold)
        .unwrap_or(0.0);
    let my_city_ids: Vec<CityId> = world
        .cities
        .iter()
        .filter(|c| c.nation == nid && c.siege.is_none() && c.prod.len() < 6)
        .map(|c| c.id)
        .collect();
    let mut qi = 0usize;
    for (kind, n) in plan.recruits.clone() {
        let stat = &KIND_TABLE[kind as usize];
        for _ in 0..n {
            if my_city_ids.is_empty() || budget < stat.gold as f32 {
                break;
            }
            let cid = my_city_ids[qi % my_city_ids.len()];
            qi += 1;
            budget -= stat.gold as f32;
            if let Some(c) = world.city_mut(cid) {
                c.prod.push(ProdItem {
                    kind,
                    remaining: stat.recruit,
                    total: stat.recruit,
                });
            }
            applied += 1;
        }
    }
    if let Some(n) = world.nations.iter_mut().find(|n| n.id == nid) {
        n.gold = budget;
    }
    // Orders.
    for (aid, task) in plan.orders.clone() {
        let Some(a) = world.army(aid) else { continue };
        if a.id == 0 || a.nation != nid || a.ents.is_empty() {
            continue;
        }
        let obj = match task {
            Task::Attack(ct) => {
                let Some((owner, cid)) = world.city(ct).map(|c| (c.nation, c.id)) else {
                    continue;
                };
                if !hostile(world, nid, owner) {
                    continue;
                }
                if let Some(cm) = world.city_mut(ct) {
                    cm.siege = None; // a new assault resets old bookkeeping
                }
                Objective::AttackCity(cid)
            }
            Task::Raid(ct) => {
                let Some((owner, cid)) = world.city(ct).map(|c| (c.nation, c.id)) else {
                    continue;
                };
                if !hostile(world, nid, owner) {
                    continue;
                }
                Objective::Raid(cid)
            }
            Task::Defend(x, y) => Objective::MoveTo(x, y),
            Task::Garrison(ct) => {
                let Some(c) = world.city(ct) else { continue };
                if c.nation != nid {
                    continue;
                }
                Objective::Garrison(c.id)
            }
            Task::Merge(other) => {
                let Some(o) = world.army(other) else { continue };
                if o.id == 0 || o.nation != nid || other == aid {
                    continue;
                }
                Objective::Merge(other)
            }
            Task::Hold => Objective::Hold,
            Task::Settle => match best_settle_spot(world, nid) {
                Some((x, y)) => Objective::FoundCity(x, y),
                None => continue,
            },
        };
        if let Some(a) = world.army_mut(aid) {
            if a.objective != obj {
                a.objective = obj;
                a.camping = false;
                a.path.clear();
                applied += 1;
            }
            a.stance = plan.stance;
            for &eid in a.ents.clone().iter() {
                if let Some(e) = world.ents.get_mut(eid) {
                    if e.state == U_GARRISON {
                        e.state = U_MARCH;
                    }
                }
            }
        }
    }
    if applied > 0 {
        let _ = source;
    }
    applied
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worldgen;

    fn w(n: usize, ctrls: &[CtrlKind]) -> World {
        let p = WorldParams::generate(4242, 512, n, ctrls);
        worldgen::generate(&p)
    }

    #[test]
    fn rules_plan_is_sane() {
        let mut w = w(4, &[CtrlKind::Rules]);
        let ids: Vec<NationId> = w.nations.iter().map(|n| n.id).collect();
        for nid in ids {
            if w.is_rebel(nid) {
                continue;
            }
            let p = plan_rules(&mut w, nid);
            assert!(p.tax <= 2);
            for (k, cnt) in &p.recruits {
                assert!(*cnt > 0 && *cnt <= 20, "recruit count out of range");
                assert!(*k as usize <= 6);
            }
        }
    }

    #[test]
    fn digest_is_json_and_mentions_cities() {
        let w = w(3, &[CtrlKind::Rules]);
        let d = build_digest(&w, 0);
        let s = crate::json::write(&d);
        assert!(s.contains("cities"));
        assert!(crate::json::parse(s.as_bytes()).is_ok());
    }

    #[test]
    fn neuro_input_is_bounded() {
        let w = w(3, &[CtrlKind::Neuro, CtrlKind::Neuro, CtrlKind::Rules]);
        let v = build_input(&w, 0);
        assert_eq!(v.len(), brain::N_IN);
        for x in &v {
            assert!(*x >= -3.0 && *x <= 3.0, "input out of range: {x}");
        }
    }

    #[test]
    fn llm_json_roundtrip_into_plan() {
        let w = w(3, &[CtrlKind::Llm, CtrlKind::Rules, CtrlKind::Rules]);
        // Force a war so a peace offer is meaningful.
        let mut ww = w;
        ww.diplo.set_rel(0, 1, REL_WAR);
        let v = crate::json::parse(
            r#"{"wars":[],"peace":[],"accept_peace":[],"alliances":[],"accept_alliance":[],"tax":"high","festival":true,"recruit":{"sword":3,"archer":1,"settler":1},"orders":[{"army":"玄岚·第一军","task":"hold"}],"stance":"defensive"}"#
                .as_bytes(),
        )
        .unwrap();
        let p = plan_from_llm_json(&ww, &v);
        assert_eq!(p.tax, 2);
        assert!(p.festival);
        assert_eq!(p.recruits.len(), 3);
        assert_eq!(p.stance, 0);
        assert_eq!(p.orders.len(), 1);
    }
}
