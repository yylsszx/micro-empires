//! The daily economy: farms and seasons, food and starvation, taxes, loyalty,
//! recruitment, wall repairs, siege attrition, rebellions and army rations.

use crate::brain::EvalBase;
use crate::consts::*;
use crate::ops;
use crate::world::*;

fn season_mult(day: u32) -> f32 {
    match season_of_day(day) {
        0 => 1.2,
        1 => 1.3,
        2 => 1.6,
        _ => 0.35,
    }
}

fn wall_code(k: WallKind) -> u8 {
    match k {
        WallKind::Stone => 10,
        WallKind::Palisade => 11,
        WallKind::Gate => 12,
        WallKind::Tower => 13,
        WallKind::Breach => 14,
    }
}

pub fn on_day(world: &mut World) {
    let day = world.day;
    // --- cities -------------------------------------------------------------
    let city_ids: Vec<CityId> = world.cities.iter().map(|c| c.id).collect();
    for cid in city_ids {
        let Some(c) = world.city(cid) else { continue };
        let besieged = c.siege.is_some();
        let n_farms = c.farms.len() as f32;
        let mut food = c.food;
        let mut pop = c.pop;
        let mut loyalty = c.loyalty as i32;
        let tax = c.tax;
        let nation = c.nation;

        // Production and consumption.
        if !besieged {
            food += n_farms * 0.05 * season_mult(day);
        }
        food -= pop as f32 * 0.0011 + 0.4;
        let mut starving = false;
        if food < 0.0 {
            food = 0.0;
            starving = true;
            loyalty -= 6;
            pop = (pop as f32 * 0.985) as u32;
        }

        // Growth in good years.
        if !besieged && !starving && food > 6.0 && loyalty > 55 {
            let g = if season_of_day(day) == 3 {
                0.002
            } else {
                0.005
            };
            pop = (pop as f32 * (1.0 + g)) as u32;
        }

        // Taxes.
        let rate = match tax {
            0 => 0.010,
            2 => 0.022,
            _ => 0.015,
        };
        let income = pop as f32 * rate;
        if let Some(n) = world.nations.get_mut(nation as usize) {
            n.gold += income;
        }

        // Loyalty drift.
        let mut target = 50
            + match tax {
                0 => 10,
                2 => -14,
                _ => 0,
            };
        if besieged {
            target -= 18;
        }
        if starving {
            target -= 30;
        }
        if target > 100 {
            target = 100;
        }
        let drift = ((target - loyalty) as f32 * 0.08).round() as i32;
        loyalty += drift.clamp(-3, 3);
        loyalty = loyalty.clamp(0, 100);

        // Recruitment.
        let rate = 1.0 + pop as f32 / 220.0;
        let mut done: Vec<Kind> = Vec::new();
        {
            let Some(cm) = world.city_mut(cid) else {
                continue;
            };
            for it in cm.prod.iter_mut() {
                it.remaining = it.remaining.saturating_sub(rate as u16);
                if it.remaining == 0 {
                    done.push(it.kind);
                }
            }
            cm.prod.retain(|it| it.remaining > 0);
        }
        for kind in done {
            muster(world, cid, kind);
        }

        // Wall repair in peacetime.
        if !besieged
            && world
                .nations
                .get(nation as usize)
                .map(|n| n.gold)
                .unwrap_or(0.0)
                >= 3.0
        {
            let mut repaired = false;
            let segs = {
                let Some(cm) = world.city(cid) else { continue };
                cm.wall.clone()
            };
            for seg in &segs {
                if seg.hp == 0 || seg.hp >= seg.hp_max {
                    continue;
                }
                if seg.kind == WallKind::Breach && seg.hp > 0 {
                    continue; // breaches need the full rebuild below
                }
                let Some(cm) = world.city_mut(cid) else { break };
                if let Some(s) = cm
                    .wall
                    .iter_mut()
                    .find(|s| s.tx == seg.tx && s.ty == seg.ty)
                {
                    s.hp = (s.hp + 10).min(s.hp_max);
                    repaired = true;
                }
                break; // one segment a day
            }
            if repaired {
                if let Some(n) = world.nations.get_mut(nation as usize) {
                    n.gold -= 2.0;
                }
            }
        }

        // Rebuilt breaches become walls again at full hp.
        {
            let ready: Vec<(i32, i32, WallKind)> = match world.city(cid) {
                Some(cm) => cm
                    .wall
                    .iter()
                    .filter(|s| s.kind == WallKind::Breach && s.hp >= s.hp_max)
                    .map(|s| (s.tx, s.ty, s.orig))
                    .collect(),
                None => Vec::new(),
            };
            for (tx, ty, orig) in ready {
                if let Some(cm) = world.city_mut(cid) {
                    for s in cm.wall.iter_mut() {
                        if s.tx == tx && s.ty == ty {
                            s.kind = s.orig;
                        }
                    }
                }
                if let Some(i) = world.idx(tx, ty) {
                    world.struct_k[i] = wall_code(orig);
                }
                world.path_epoch += 1;
            }
            if world
                .city(cid)
                .map(|c| {
                    c.wall
                        .iter()
                        .any(|s| s.kind != WallKind::Breach && s.hp >= s.hp_max && s.kind == s.orig)
                })
                .unwrap_or(false)
            {
                // Only true right after a rebuild pass flipped a kind.
                world.mark_city_chunk(cid);
            }
        }

        // Siege attrition & surrender.
        if besieged {
            loyalty -= 2;
            if food <= 0.0 {
                let surrender = loyalty < 30 && world.rng.chance(0.22);
                if surrender {
                    if let Some(s) = world.city(cid).and_then(|c| c.siege.as_ref()) {
                        let by = s.besieger;
                        ops::capture_city(world, cid, by, false);
                        continue;
                    }
                }
            }
        }

        // Rebellion clock.
        let rebel_alive = world
            .nations
            .iter()
            .find(|n| n.id == REBEL_ID)
            .map(|n| n.alive)
            .unwrap_or(false);
        let rebel_army_exists = world
            .armies
            .iter()
            .any(|a| a.id != 0 && world.is_rebel(a.nation));
        if loyalty < 25 && !rebel_army_exists {
            if let Some(cm) = world.city_mut(cid) {
                cm.rebel_clock += 1;
                if cm.rebel_clock >= 6 {
                    cm.rebel_clock = 0;
                    spawn_rebellion(world, cid);
                    loyalty = 42;
                }
            }
        } else if let Some(cm) = world.city_mut(cid) {
            cm.rebel_clock = cm.rebel_clock.saturating_sub(1);
        }
        if !rebel_alive {
            if let Some(n) = world.nations.iter_mut().find(|n| n.id == REBEL_ID) {
                n.alive = true;
            }
        }

        // Store back.
        if let Some(cm) = world.city_mut(cid) {
            cm.food = food.max(0.0);
            cm.pop = pop.max(20);
            cm.loyalty = loyalty.clamp(0, 100) as u8;
        }
    }

    // --- armies: rations, morale, desertion ----------------------------------
    let army_ids: Vec<ArmyId> = world
        .armies
        .iter()
        .filter(|a| a.id != 0 && !a.ents.is_empty())
        .map(|a| a.id)
        .collect();
    for aid in army_ids {
        let (nation, home, x, y, camping, mut rations, n_members) = {
            let Some(a) = world.army(aid) else { continue };
            (
                a.nation,
                a.objective,
                a.x,
                a.y,
                a.camping,
                a.rations,
                a.ents.len(),
            )
        };
        rations -= 1.0;
        if rations < 0.0 {
            // Draw from the nearest friendly, unbesieged city.
            let mut best: Option<(f32, CityId)> = None;
            for c in &world.cities {
                if c.nation != nation || c.siege.is_some() || c.food < 4.0 {
                    continue;
                }
                let d = ((c.cx as f32 * TILE as f32 - x).powi(2)
                    + (c.cy as f32 * TILE as f32 - y).powi(2))
                .sqrt();
                if best.map(|(bd, _)| d < bd).is_none() {
                    best = Some((d, c.id));
                }
            }
            match best {
                Some((_, cid)) => {
                    if let Some(cm) = world.city_mut(cid) {
                        let take = (cm.food - 2.0).min(5.0).max(0.0);
                        cm.food -= take;
                        rations = take;
                    }
                }
                None => rations = 0.0,
            }
        }
        let starving = rations <= 0.0;
        let members: Vec<EntId> = world.army(aid).map(|a| a.ents.clone()).unwrap_or_default();
        let mut deserted: Vec<EntId> = Vec::new();
        for &mid in &members {
            let Some(e) = world.ents.get_mut(mid) else {
                continue;
            };
            if starving {
                e.morale = e.morale.saturating_sub(6);
                e.hp -= 2;
                if e.hp <= 0 || world.rng.chance(0.05) {
                    deserted.push(mid);
                    continue;
                }
            } else if camping && e.state != U_ENGAGE {
                e.morale = (e.morale as u16 + 7).min(100) as u8;
            } else if e.state != U_ENGAGE {
                e.morale = (e.morale as u16 + 3).min(100) as u8;
            }
        }
        for mid in deserted {
            ops::kill_ent(world, mid);
        }
        if let Some(a) = world.army_mut(aid) {
            a.rations = rations.clamp(0.0, 8.0);
        }
        let _ = (home, n_members);
        // Wipe empty armies.
        let empty = world.army(aid).map(|a| a.ents.is_empty()).unwrap_or(true);
        if empty {
            if let Some(a) = world.army_mut(aid) {
                a.id = 0;
            }
        }
    }
    // Disband militia-less check + nation death sweeps.
    let n_nations = world.nations.len();
    for n in 0..n_nations {
        ops::check_nation_dead(world, n as NationId);
    }

    // --- festivals -----------------------------------------------------------
    let festivals: Vec<(NationId, String)> = world
        .nations
        .iter()
        .filter(|n| n.alive && n.festival_today)
        .map(|n| (n.id, n.name.clone()))
        .collect();
    for (nid, name) in festivals {
        if let Some(n) = world.nations.iter_mut().find(|n| n.id == nid) {
            n.festival_today = false;
            if n.gold >= 25.0 {
                n.gold -= 25.0;
            } else {
                continue;
            }
        }
        for c in world.cities.iter_mut() {
            if c.nation == nid {
                c.loyalty = (c.loyalty + 7).min(100);
            }
        }
        world.push_event(1, format!("{name}举办了庆典，民怨稍稍平息"));
    }

    // --- war bookkeeping ------------------------------------------------------
    for a in 0..world.nations.len().min(MAX_NATIONS) {
        for b in (a + 1)..world.nations.len().min(MAX_NATIONS) {
            if world.diplo.rel[a as usize][b as usize] == REL_WAR {
                world.diplo.war_days[a as usize][b as usize] += 1;
                world.diplo.war_days[b as usize][a as usize] += 1;
            }
        }
    }

    // --- season checkpoints: brains evolve ------------------------------------
    if day % SEASON_DAYS == 0 {
        season_checkpoint(world);
        let msg = match season_of_day(day) {
            0 => "春天来了，田里的新绿一望无际",
            1 => "夏日漫长，麦浪在风里起伏",
            2 => "秋天到了，农人开始收获",
            _ => "冬天降临，大地安静下来",
        };
        world.push_event(0, msg.to_string());
    }
    world.map_dirty = true;
}

/// Season checkpoint for every neuro nation: score the brain in the field,
/// keep or revert, breed the next candidate.
fn season_checkpoint(world: &mut World) {
    let mut msgs: Vec<String> = Vec::new();
    let snap = |world: &World, n: NationId| -> EvalBase {
        let mut terr = 0u32;
        for &o in &world.owner {
            if o == n {
                terr += 1;
            }
        }
        let mut food = 0.0;
        let mut pop = 0u32;
        let mut cities = 0u32;
        for c in &world.cities {
            if c.nation == n {
                cities += 1;
                food += c.food;
                pop += c.pop;
            }
        }
        EvalBase {
            territory: terr,
            cities,
            gold: world
                .nations
                .iter()
                .find(|x| x.id == n)
                .map(|x| x.gold)
                .unwrap_or(0.0),
            food,
            pop,
            battles_won: 0,
            battles_lost: 0,
            day: world.day,
        }
    };
    for n in 0..world.nations.len() {
        let nid = world.nations[n].id;
        if world.is_rebel(nid) {
            continue;
        }
        if world.brains.get(n).map(|b| b.is_some()) != Some(true) {
            continue;
        }
        let now = snap(world, nid);
        let name = world.nations[n].name.clone();
        let Some(st) = world.brains.get_mut(n).and_then(|b| b.as_mut()) else {
            continue;
        };
        let delta = |a: f32, b: f32, scale: f32| -> f32 { ((a - b) / scale).clamp(-1.0, 1.0) };
        let fitness = 0.34 * delta(now.territory as f32, st.base.territory as f32, 900.0)
            + 0.14 * delta(now.cities as f32, st.base.cities as f32, 3.0)
            + 0.14 * delta(now.gold, st.base.gold, 400.0)
            + 0.12 * delta(now.food, st.base.food, 300.0)
            + 0.16 * delta(now.pop as f32, st.base.pop as f32, 1200.0)
            + 0.10 * ((now.territory as f32) / 6000.0).min(1.0);
        let prev = st.last_fitness;
        st.last_fitness = fitness;
        if fitness > st.best_fitness {
            st.best_fitness = fitness;
        }
        let evaluating = st.fielded;
        if evaluating {
            let accept = fitness >= prev * 0.97 - 0.02;
            if accept {
                // Candidate earns promotion.
                if let Some(cand) = st.candidate.take() {
                    st.incumbent = cand;
                }
                st.accepts += 1;
                st.reject_streak = 0;
                st.sigma = (st.sigma * 1.05).min(0.30);
            } else {
                st.clear_candidate();
                st.rejects += 1;
                st.reject_streak += 1;
                st.sigma = (st.sigma * 0.95).max(0.02);
                if st.reject_streak >= 12 {
                    st.sigma = 0.25;
                    st.reject_streak = 0;
                }
            }
        }
        st.generation += 1;
        st.history.push(st.last_fitness);
        if st.history.len() > 240 {
            st.history.remove(0);
        }
        st.base = now;
        st.fitness_day = world.day;
        if st.candidate.is_none() {
            st.spawn_candidate(&mut world.rng);
        }
        msgs.push(format!(
            "{name}的神经网络进化到第{}代（适应度{:.2}）",
            st.generation, st.last_fitness
        ));
    }
    for m in msgs {
        world.push_event(0, m);
    }
}

/// Put a freshly recruited unit on the streets or into the garrison army.
fn muster(world: &mut World, cid: CityId, kind: Kind) {
    let Some(c) = world.city(cid) else { return };
    let (cx, cy) = (c.cx, c.cy);
    let nation = c.nation;
    // Prefer this city's garrison army.
    let mut target_army: ArmyId = 0;
    for a in &world.armies {
        if a.id != 0
            && a.nation == nation
            && matches!(a.objective, Objective::Garrison(h) if h == cid)
            && a.ents.len() < 70
        {
            target_army = a.id;
            break;
        }
    }
    let (mut px, mut py) = world
        .city(cid)
        .map(|c| world.plaza_of(c))
        .unwrap_or((cx as f32 * TILE as f32, cy as f32 * TILE as f32));
    // Nudge off the exact plaza tile so recruits don't stack.
    for _ in 0..8 {
        let ox = px + world.rng.f32_sym() * 10.0;
        let oy = py + world.rng.f32_sym() * 10.0;
        if world.walkable((ox / TILE as f32) as i32, (oy / TILE as f32) as i32) {
            px = ox;
            py = oy;
            break;
        }
    }
    let slot = if target_army != 0 {
        world.army(target_army).map(|a| a.ents.len()).unwrap_or(0) as u16
    } else {
        0
    };
    let state = if target_army != 0 {
        U_GARRISON
    } else {
        U_GARRISON
    };
    let id = ops::spawn_ent(world, kind, px, py, target_army, cid, state, slot);
    let _ = id;
}

/// A city in open revolt raises the grey banners.
fn spawn_rebellion(world: &mut World, cid: CityId) {
    let Some(c) = world.city(cid) else { return };
    let (cx, cy) = (c.cx, c.cy);
    let owner = c.nation;
    world.rebel_foe = owner;
    let aid = ops::create_army(
        world,
        REBEL_ID,
        cx as f32 * TILE as f32,
        cy as f32 * TILE as f32 - 40.0,
        Objective::AttackCity(cid),
    );
    let recipe: [(Kind, u8); 4] = [
        (Kind::Sword, 6),
        (Kind::Spear, 4),
        (Kind::Archer, 3),
        (Kind::Cavalry, 1),
    ];
    let mut slot = 0u16;
    for (kind, n) in recipe {
        for _ in 0..n {
            let (ox, oy) = formation_offset(1, slot as usize);
            ops::spawn_ent(
                world,
                kind,
                cx as f32 * TILE as f32 + 4.0 + ox,
                cy as f32 * TILE as f32 + 4.0 + oy,
                aid,
                0,
                U_MARCH,
                slot,
            );
            slot += 1;
        }
    }
    if let Some(a) = world.army_mut(aid) {
        a.rations = 5.0;
        a.stance = 2;
    }
    let cname = world.city(cid).map(|x| x.name.clone()).unwrap_or_default();
    let oname = world
        .nations
        .iter()
        .find(|n| n.id == owner)
        .map(|n| n.name.clone())
        .unwrap_or_default();
    world.push_event(3, format!("{cname}的百姓揭竿而起！叛军向{oname}的统治宣战"));
    if let Some(n) = world.nations.iter_mut().find(|n| n.id == REBEL_ID) {
        n.alive = true;
    }
}
