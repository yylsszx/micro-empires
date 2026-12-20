//! Per-tick movement: army anchors along their paths, units steering into
//! formation slots, animals wandering, routing units fleeing, birds drifting.
//!
//! Every helper takes `&mut World` whole — one borrow at a time, no games.

use crate::consts::*;
use crate::ops;
use crate::path;
use crate::rng::hash2;
use crate::world::*;

/// Night factor 0..1 (0 = bright noon, 1 = deep night).
pub fn night_factor(world: &World) -> f32 {
    let d = world.tick_in_day as f32 / DAY_TICKS as f32;
    if d > 0.78 {
        (d - 0.78) / 0.22
    } else if d < 0.08 {
        1.0 - d / 0.08
    } else {
        0.0
    }
}

/// Move entity `id` toward (tx, ty). Returns true when already there.
fn step_ent(world: &mut World, id: EntId, tx: f32, ty: f32, speed: f32) -> bool {
    let Some(me) = world.ents.get(id) else {
        return true;
    };
    let (x, y) = (me.x, me.y);
    let dx = tx - x;
    let dy = ty - y;
    let d2 = dx * dx + dy * dy;
    if d2 < 1.0 {
        return true;
    }
    let d = d2.sqrt();
    for k in 0..3 {
        let ang: f32 = match k {
            0 => 0.0,
            1 => 0.6,
            _ => -0.6,
        };
        let c = ang.cos();
        let s = ang.sin();
        let px = x + (dx / d * c - dy / d * s) * speed;
        let py = y + (dx / d * s + dy / d * c) * speed;
        let ttx = (px / TILE as f32) as i32;
        let tty = (py / TILE as f32) as i32;
        let (sk, _si) = world.struct_at(ttx, tty);
        let blocked = sk != 0 && Struct::from(sk).blocks_walk();
        let bio_ok = world
            .biome_at(ttx, tty)
            .map(|b| !b.blocks())
            .unwrap_or(false);
        if !blocked && bio_ok && world.in_world(px, py) {
            if let Some(e) = world.ents.get_mut(id) {
                e.x = px;
                e.y = py;
                if dx.abs() > 0.6 {
                    e.dir = if dx > 0.0 { 1 } else { -1 };
                }
                e.anim_t += 1;
                if e.anim_t >= 6 {
                    e.anim_t = 0;
                    e.anim = (e.anim + 1) & 3;
                }
            }
            return false;
        }
    }
    false
}

pub fn tick_move(world: &mut World) {
    let night = night_factor(world) > 0.5;
    // --- armies ----------------------------------------------------------
    let army_ids: Vec<ArmyId> = world
        .armies
        .iter()
        .filter(|a| a.id != 0 && !a.ents.is_empty())
        .map(|a| a.id)
        .collect();
    for aid in army_ids {
        // 1) ensure a path when the objective asks for one
        let (needs_path, from, to) = {
            let a = world.army(aid).unwrap();
            let target: (f32, f32) = match a.objective {
                Objective::Hold => (a.x, a.y),
                Objective::MoveTo(x, y) => (x, y),
                Objective::Garrison(c) | Objective::AttackCity(c) | Objective::Raid(c) => {
                    match world.city(c) {
                        Some(c) => {
                            let dx = a.x - c.cx as f32 * TILE as f32;
                            let dy = a.y - c.cy as f32 * TILE as f32;
                            let d = (dx * dx + dy * dy).sqrt().max(1.0);
                            let r = (c.ring_r as f32 + 3.0) * TILE as f32;
                            (
                                c.cx as f32 * TILE as f32 + 4.0 + dx / d * r,
                                c.cy as f32 * TILE as f32 + 4.0 + dy / d * r,
                            )
                        }
                        None => (a.x, a.y),
                    }
                }
                Objective::Merge(other) => match world.army(other) {
                    Some(o) if o.id != 0 => (o.x, o.y),
                    _ => (a.x, a.y),
                },
                Objective::FoundCity(x, y) => (x, y),
            };
            let moving = (a.x, a.y) != target;
            (moving, (a.x, a.y), target)
        };
        if needs_path {
            let stale = world
                .army(aid)
                .map(|a| {
                    a.path_i >= a.path.len()
                        || a.path
                            .last()
                            .map(|p| (p.0 - to.0).abs() + (p.1 - to.1).abs() > 40.0)
                            .unwrap_or(true)
                })
                .unwrap_or(true);
            if stale {
                let p = path::find_path(world, from, to);
                if let Some(a) = world.army_mut(aid) {
                    a.path = p;
                    a.path_i = 0;
                }
            }
        } else if let Some(a) = world.army_mut(aid) {
            a.path.clear();
        }
        // 2) advance the anchor along waypoints
        let camping = world.army(aid).map(|a| a.camping).unwrap_or(false);
        if !camping {
            let arrived = {
                let slowest = {
                    let ids = world.army(aid).map(|a| a.ents.clone()).unwrap_or_default();
                    let mut sp = f32::MAX;
                    for id in ids {
                        if let Some(e) = world.ents.get(id) {
                            sp = sp.min(e.stat().speed);
                        }
                    }
                    if sp == f32::MAX {
                        0.5
                    } else {
                        sp
                    }
                };
                let a = world.army_mut(aid).unwrap();
                let mut arrived = false;
                if a.path_i < a.path.len() {
                    let (wx, wy) = a.path[a.path_i];
                    let dx = wx - a.x;
                    let dy = wy - a.y;
                    let d = (dx * dx + dy * dy).sqrt();
                    if d < 10.0 {
                        a.path_i += 1;
                        if a.path_i >= a.path.len() {
                            arrived = true;
                        }
                    } else {
                        a.x += dx / d * slowest;
                        a.y += dy / d * slowest;
                    }
                    a.dest = (a.x, a.y);
                } else {
                    arrived = true;
                }
                arrived
            };
            if arrived {
                on_arrive(world, aid);
            }
        }
        // 3) members steer to formation slots
        let member_ids: Vec<EntId> = world.army(aid).map(|a| a.ents.clone()).unwrap_or_default();
        let formation = world.army(aid).map(|a| a.formation).unwrap_or(1);
        let (ax, ay) = world.army(aid).map(|a| (a.x, a.y)).unwrap();
        for &mid in &member_ids {
            let Some(info) = world.ents.get(mid).map(|e| (e.state, e.slot, e.x, e.y)) else {
                continue;
            };
            let (state, slot, ex, ey) = info;
            if state == U_ROUT || state == U_ENGAGE {
                continue; // combat module owns them
            }
            if state == U_GARRISON {
                garrison_wander(world, mid, night);
                continue;
            }
            let (ox, oy) = formation_offset(formation, slot as usize);
            let j = hash2((mid & 0xF_FFFF) as i32, slot as i32, world.params.seed);
            let jx = ((j & 7) as f32 - 3.5) * 1.6;
            let jy = (((j >> 3) & 7) as f32 - 3.5) * 1.6;
            let tx = ax + ox + jx;
            let ty = ay + oy + jy;
            let d = ((ex - tx) * (ex - tx) + (ey - ty) * (ey - ty)).sqrt();
            let catchup = d > 90.0;
            let sp = world.ents.get(mid).map(|e| e.stat().speed).unwrap_or(0.5)
                * if catchup { 1.5 } else { 0.85 }
                * if night { 0.7 } else { 1.0 };
            step_ent(world, mid, tx, ty, sp);
        }
    }

    // --- militia & garrisonless units -------------------------------------
    let solo: Vec<EntId> = world
        .ents
        .slots
        .iter()
        .enumerate()
        .filter(|(_, s)| s.alive && s.army == 0 && s.is_unit())
        .map(|(i, s)| ((s.gen as u32) << 20) | i as u32)
        .collect();
    for id in solo {
        garrison_wander(world, id, night);
    }

    // --- animals ----------------------------------------------------------
    let animal_ids: Vec<EntId> = world
        .ents
        .slots
        .iter()
        .enumerate()
        .filter(|(_, s)| s.alive && !s.is_unit())
        .map(|(i, s)| ((s.gen as u32) << 20) | i as u32)
        .collect();
    for id in animal_ids {
        let Some(me) = world.ents.get(id) else {
            continue;
        };
        if me.kind == Kind::Bird {
            // Straight flight; despawn on arrival or ttl end.
            let (wx, wy, ttl) = (me.wander_x, me.wander_y, me.ttl);
            if let Some(e) = world.ents.get_mut(id) {
                e.anim_t += 1;
                if e.anim_t >= 3 {
                    e.anim_t = 0;
                    e.anim ^= 1;
                }
                if ttl <= 1 {
                    e.alive = false;
                    world.ents.n_alive -= 1;
                    world.ents.free.push((id & 0xF_FFFF) as u32);
                    continue;
                }
                e.ttl = ttl - 1;
            }
            step_ent(
                world,
                id,
                wx,
                wy,
                world.ents.get(id).map(|e| e.stat().speed).unwrap_or(1.2),
            );
            let gone = world.ents.get(id).map(|e| !e.alive).unwrap_or(true)
                || ((e_x(world, id) - wx).abs() + (e_y(world, id) - wy).abs() < 6.0);
            if gone {
                if let Some(e) = world.ents.get_mut(id) {
                    if e.alive {
                        e.alive = false;
                        world.ents.n_alive -= 1;
                        world.ents.free.push((id & 0xF_FFFF) as u32);
                    }
                }
            }
            continue;
        }
        let Some(info) = world
            .ents
            .get(id)
            .map(|e| (e.state, e.target, e.fear, e.wander_t))
        else {
            continue;
        };
        let (state, target, fear, wt) = info;
        match state {
            A_FLEE => {
                let (wx, wy) = (e_wx(world, id), e_wy(world, id));
                let sp = world.ents.get(id).map(|e| e.stat().speed).unwrap_or(0.8) * 1.25;
                step_ent(world, id, wx, wy, sp);
                if fear > 0 {
                    if let Some(e) = world.ents.get_mut(id) {
                        e.fear = fear - 1;
                        if fear - 1 == 0 {
                            e.state = A_WANDER;
                            e.target = NULL_ENT;
                        }
                    }
                }
            }
            A_HUNT => {
                if let Some(t) = world.ents.get(target) {
                    let d =
                        ((t.x - e_x(world, id)).powi(2) + (t.y - e_y(world, id)).powi(2)).sqrt();
                    if d > 70.0 {
                        if let Some(e) = world.ents.get_mut(id) {
                            e.state = A_WANDER;
                            e.target = NULL_ENT;
                        }
                    } else {
                        let sp = world.ents.get(id).map(|e| e.stat().speed).unwrap_or(0.8);
                        step_ent(world, id, t.x, t.y, sp);
                    }
                } else if let Some(e) = world.ents.get_mut(id) {
                    e.state = A_WANDER;
                    e.target = NULL_ENT;
                }
            }
            A_GRAZE => {
                if wt > 0 {
                    if let Some(e) = world.ents.get_mut(id) {
                        e.wander_t = wt - 1;
                    }
                } else if world.rng.chance(0.02) {
                    let x = e_x(world, id) + world.rng.f32_sym() * 6.0;
                    let y = e_y(world, id) + world.rng.f32_sym() * 6.0;
                    step_ent(world, id, x, y, 0.2);
                    if let Some(e) = world.ents.get_mut(id) {
                        e.wander_t = 40;
                    }
                }
                if world.rng.chance(0.006) {
                    if let Some(e) = world.ents.get_mut(id) {
                        e.state = A_WANDER;
                    }
                }
            }
            _ => {
                // Wander near the herd anchor.
                if wt > 0 {
                    if let Some(e) = world.ents.get_mut(id) {
                        e.wander_t = wt - 1;
                    }
                } else if world.rng.chance(0.05) {
                    let ang = world.rng.f32() * std::f32::consts::TAU;
                    let r = 6.0 + world.rng.f32() * 22.0;
                    let bx = e_wx(world, id);
                    let by = e_wy(world, id);
                    if let Some(e) = world.ents.get_mut(id) {
                        e.wander_x = bx + ang.cos() * r;
                        e.wander_y = by + ang.sin() * r;
                        e.wander_t = 120 + world.rng.below(240) as u16;
                    }
                }
                let (tx, ty) = (e_wx(world, id), e_wy(world, id));
                let far =
                    ((e_x(world, id) - tx).powi(2) + (e_y(world, id) - ty).powi(2)).sqrt() > 3.0;
                if far {
                    let sp = world.ents.get(id).map(|e| e.stat().speed).unwrap_or(0.5) * 0.6;
                    step_ent(world, id, tx, ty, sp);
                }
                if world.rng.chance(0.004) {
                    if let Some(e) = world.ents.get_mut(id) {
                        e.state = A_GRAZE;
                        e.wander_t = 100;
                    }
                }
            }
        }
    }

    // --- birds ambient ----------------------------------------------------
    if world.ents.n_alive < MAX_ENTITIES && world.rng.chance(0.02) {
        let size_px = world.size as f32 * TILE as f32;
        let horizontal = world.rng.chance(0.5);
        let (x, y, tx, ty) = if horizontal {
            let y = world.rng.f32() * size_px;
            if world.rng.chance(0.5) {
                (8.0, y, size_px - 8.0, y + world.rng.f32_sym() * 120.0)
            } else {
                (size_px - 8.0, y, 8.0, y + world.rng.f32_sym() * 120.0)
            }
        } else {
            let x = world.rng.f32() * size_px;
            if world.rng.chance(0.5) {
                (x, 8.0, x + world.rng.f32_sym() * 120.0, size_px - 8.0)
            } else {
                (x, size_px - 8.0, x + world.rng.f32_sym() * 120.0, 8.0)
            }
        };
        let id = ops::spawn_ent(world, Kind::Bird, x, y, 0, 0, A_WANDER, 0);
        if let Some(e) = world.ents.get_mut(id) {
            e.wander_x = tx;
            e.wander_y = ty;
            e.ttl = 900;
        }
    }
}

fn e_x(world: &World, id: EntId) -> f32 {
    world.ents.get(id).map(|e| e.x).unwrap_or(0.0)
}
fn e_y(world: &World, id: EntId) -> f32 {
    world.ents.get(id).map(|e| e.y).unwrap_or(0.0)
}
fn e_wx(world: &World, id: EntId) -> f32 {
    world.ents.get(id).map(|e| e.wander_x).unwrap_or(0.0)
}
fn e_wy(world: &World, id: EntId) -> f32 {
    world.ents.get(id).map(|e| e.wander_y).unwrap_or(0.0)
}

fn garrison_wander(world: &mut World, id: EntId, night: bool) {
    if night && world.rng.chance(0.9) {
        return; // asleep
    }
    let Some(home) = world.ents.get(id).map(|e| e.home) else {
        return;
    };
    let Some(c) = world.city(home) else { return };
    let (cx, cy, ring_r) = (c.cx, c.cy, c.ring_r);
    if world.ents.get(id).map(|e| e.wander_t).unwrap_or(0) > 0 {
        let (tx, ty) = (e_wx(world, id), e_wy(world, id));
        let d = ((e_x(world, id) - tx).powi(2) + (e_y(world, id) - ty).powi(2)).sqrt();
        if d > 3.0 {
            let sp = world.ents.get(id).map(|e| e.stat().speed).unwrap_or(0.5) * 0.45;
            step_ent(world, id, tx, ty, sp);
        } else {
            let wt = world.ents.get(id).map(|e| e.wander_t).unwrap_or(1);
            if let Some(e) = world.ents.get_mut(id) {
                e.wander_t = wt - 1;
            }
        }
        return;
    }
    for _ in 0..6 {
        let ang = world.rng.f32() * std::f32::consts::TAU;
        let r = world.rng.f32() * (ring_r as f32 - 3.0).max(2.0) * TILE as f32;
        let wx = cx as f32 * TILE as f32 + 4.0 + ang.cos() * r;
        let wy = cy as f32 * TILE as f32 + 4.0 + ang.sin() * r;
        if !world.walkable((wx / TILE as f32) as i32, (wy / TILE as f32) as i32) {
            continue; // streets only
        }
        if let Some(e) = world.ents.get_mut(id) {
            e.wander_x = wx;
            e.wander_y = wy;
            e.wander_t = 150 + world.rng.below(300) as u16;
        }
        break;
    }
}

/// Objective arrival transitions.
fn on_arrive(world: &mut World, aid: ArmyId) {
    use Objective::*;
    let (obj, x, y) = match world.army(aid) {
        Some(a) => (a.objective, a.x, a.y),
        None => return,
    };
    match obj {
        Garrison(c) => {
            if let Some(a) = world.army_mut(aid) {
                a.camping = true;
            }
            let ids: Vec<EntId> = world.army(aid).map(|a| a.ents.clone()).unwrap_or_default();
            for id in ids {
                if let Some(e) = world.ents.get_mut(id) {
                    e.state = U_GARRISON;
                    e.home = c;
                }
            }
        }
        AttackCity(c) => {
            if world.city(c).map(|c| c.siege.is_none()).unwrap_or(false) {
                let besieger = world.army(aid).map(|a| a.nation).unwrap_or(0);
                let day = world.day;
                if let Some(cm) = world.city_mut(c) {
                    cm.siege = Some(Siege {
                        besieger,
                        since_day: day,
                        tower_cd: 60,
                    });
                }
                let cname = world.city(c).map(|c| c.name.clone()).unwrap_or_default();
                let nname = world
                    .nation_any(besieger)
                    .map(|n| n.name.clone())
                    .unwrap_or_default();
                world.push_event(2, format!("{nname}的军队围住了{cname}"));
            }
            let _ = (x, y);
        }
        Raid(c) => {
            raid_impact(world, aid, c);
        }
        Merge(other) => {
            let ok = world
                .army(other)
                .map(|o| o.id != 0 && o.nation == world.army(aid).map(|a| a.nation).unwrap_or(99))
                .unwrap_or(false);
            if ok {
                let take: Vec<EntId> = world
                    .army(other)
                    .map(|o| o.ents.clone())
                    .unwrap_or_default();
                if !take.is_empty() {
                    if let Some(o) = world.army_mut(other) {
                        for id in &take {
                            o.ents.push(*id);
                        }
                    }
                    for (k, id) in take.iter().enumerate() {
                        if let Some(e) = world.ents.get_mut(*id) {
                            e.army = other;
                            e.state = U_MARCH;
                            e.slot = k as u16 + 1;
                            e.home = 0;
                        }
                    }
                    if let Some(a) = world.army_mut(aid) {
                        a.ents.clear();
                        a.id = 0;
                    }
                    let merged_name = world
                        .army(other)
                        .map(|a| a.name.clone())
                        .unwrap_or_default();
                    world.push_event(1, format!("{merged_name}吸收了友军，兵力更厚"));
                }
            }
        }
        FoundCity(sx, sy) => {
            settle_found(world, aid, sx, sy);
        }
        _ => {
            if let Some(a) = world.army_mut(aid) {
                a.camping = true;
            }
        }
    }
}

fn raid_impact(world: &mut World, aid: ArmyId, c: CityId) {
    let nation = world.army(aid).map(|a| a.nation).unwrap_or(0);
    let Some(city) = world.city_mut(c) else {
        return;
    };
    let burned = city.farms.len();
    city.food = (city.food * 0.75).max(0.0);
    city.loyalty = city.loyalty.saturating_sub(8);
    let cname = city.name.clone();
    let (cx, cy) = (city.cx, city.cy);
    let _ = &cname;
    let nname = world
        .nation_any(nation)
        .map(|n| n.name.clone())
        .unwrap_or_default();
    world.push_event(
        2,
        format!("{nname}的游骑烧掠了{cname}的郊野（{burned}块田）"),
    );
    ops::add_decal(
        world,
        DecalKind::Scorch,
        cx as f32 * TILE as f32,
        cy as f32 * TILE as f32 - 30.0,
        0,
    );
    if let Some(a) = world.army_mut(aid) {
        a.objective = Objective::Hold;
        a.camping = false;
    }
}

fn settle_found(world: &mut World, aid: ArmyId, sx: f32, sy: f32) {
    let nation = world.army(aid).map(|a| a.nation).unwrap_or(0);
    let tx = (sx / TILE as f32) as i32;
    let ty = (sy / TILE as f32) as i32;
    if !world.walkable(tx, ty) || world.owner_at(tx, ty) != OWNER_NONE {
        if let Some(a) = world.army_mut(aid) {
            a.objective = Objective::Hold;
        }
        return;
    }
    let caps: Vec<(NationId, i32, i32)> = world
        .cities
        .iter()
        .map(|c| (c.nation, c.cx, c.cy))
        .collect();
    let id = crate::worldgen::found_city(world, nation, tx, ty, &caps);
    if id == 0 {
        if let Some(a) = world.army_mut(aid) {
            a.objective = Objective::Hold;
        }
        return;
    }
    ops::set_city_owner(world, id, nation);
    if let Some(a) = world.army_mut(aid) {
        a.objective = Objective::Garrison(id);
        a.camping = true;
        for &eid in a.ents.clone().iter() {
            if let Some(e) = world.ents.get_mut(eid) {
                e.home = id;
                e.state = U_GARRISON;
            }
        }
    }
    let cname = world.city(id).map(|c| c.name.clone()).unwrap_or_default();
    let nname = world
        .nation_any(nation)
        .map(|n| n.name.clone())
        .unwrap_or_default();
    world.push_event(1, format!("{nname}在旷野上建起了新城「{cname}」"));
    world.map_dirty = true;
}
