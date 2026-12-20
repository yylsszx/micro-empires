//! Combat: engagement acquisition, melee and ranged resolution, siege
//! engines against walls, tower fire, morale, routs and deaths.

use crate::consts::*;
use crate::ops;
use crate::world::*;

/// Hostility between two nations (rebels fight their risen-against owner).
pub fn hostile(world: &World, a: NationId, b: NationId) -> bool {
    if a == b {
        return false;
    }
    if world.is_rebel(a) || world.is_rebel(b) {
        let other = if world.is_rebel(a) { b } else { a };
        return other == world.rebel_foe || world.diplo.at_war(a, b);
    }
    world.diplo.at_war(a, b)
}

fn find_wall_target(
    world: &World,
    army_x: f32,
    army_y: f32,
    city_id: CityId,
    max_range: f32,
) -> Option<(CityId, u32)> {
    let c = world.city(city_id)?;
    let mut best: Option<(f32, u32)> = None;
    for (i, seg) in c.wall.iter().enumerate() {
        if seg.kind == WallKind::Breach {
            continue;
        }
        if seg.hp <= 0 {
            continue;
        }
        let sx = seg.tx as f32 * TILE as f32 + 4.0;
        let sy = seg.ty as f32 * TILE as f32 + 4.0;
        let d = ((sx - army_x) * (sx - army_x) + (sy - army_y) * (sy - army_y)).sqrt();
        if d > max_range {
            continue;
        }
        // Prefer gates (soft targets that open the line).
        let w = if seg.kind == WallKind::Gate { 0.7 } else { 1.0 };
        if best.map(|(bd, _)| d * w < bd).unwrap_or(true) {
            best = Some((d * w, i as u32));
        }
    }
    best.map(|(_, i)| (city_id, i))
}

pub fn damage_wall(world: &mut World, city_id: CityId, seg_i: u32, dmg: i16) {
    let Some(c) = world.city_mut(city_id) else {
        return;
    };
    let Some(seg) = c.wall.get_mut(seg_i as usize) else {
        return;
    };
    if seg.hp == 0 {
        return;
    }
    seg.hp = seg.hp.saturating_sub(dmg.max(1) as u16);
    let (tx, ty) = (seg.tx, seg.ty);
    let was_gate = seg.kind == WallKind::Gate;
    let hp = seg.hp;
    if hp == 0 {
        seg.kind = WallKind::Breach;
        if let Some(i) = world.idx(tx, ty) {
            world.struct_k[i] = 14;
        }
        world.path_epoch += 1;
        world.mark_chunk_at(tx, ty);
        world.map_dirty = true;
        let cname = world
            .city(city_id)
            .map(|c| c.name.clone())
            .unwrap_or_default();
        if was_gate {
            world.push_event(2, format!("{cname}的城门被撞开了"));
        } else {
            world.push_event(2, format!("{cname}的城墙塌出一段缺口"));
        }
    }
}

fn apply_hit(world: &mut World, tgt: EntId, raw: i16, src_kind: Kind) {
    let Some(t) = world.ents.get_mut(tgt) else {
        return;
    };
    if !t.alive {
        return;
    }
    let def = t.stat().def;
    let vs = t.stat().vs[src_kind as usize];
    let mut dmg = (raw as f32 * vs).round() as i16 - def;
    if dmg < 1 {
        dmg = 1;
    }
    t.hp -= dmg;
    t.morale = t.morale.saturating_sub((dmg as u16 * 3 / 2).min(12) as u8);
    let (tx, ty) = (t.x, t.y);
    let morale = t.morale;
    drop(t);
    if morale < 25 && world.ents.get(tgt).map(|e| e.is_unit()).unwrap_or(false) {
        if let Some(e) = world.ents.get_mut(tgt) {
            if e.state != U_ROUT {
                e.state = U_ROUT;
                e.target = NULL_ENT;
                let _ = (tx, ty);
            }
        }
    }
}

/// Which nation a unit fights for: its army's, else its home city's.
fn side_of(world: &World, e: &Ent) -> NationId {
    if e.army != 0 {
        if let Some(a) = world.army(e.army) {
            return a.nation;
        }
    }
    if e.home != 0 {
        if let Some(c) = world.city(e.home) {
            return c.nation;
        }
    }
    255
}

fn nearby_allies_shock(world: &mut World, x: f32, y: f32, nation: NationId, radius: f32) {
    let r2 = radius * radius;
    let ids: Vec<(EntId, f32, f32)> = world
        .ents
        .slots
        .iter()
        .enumerate()
        .filter(|(_, s)| s.alive && s.is_unit() && s.morale > 30)
        .map(|(i, s)| {
            let s: &Ent = s;
            let _ = s;
            (((s.gen as u32) << 20) | i as u32, s.x, s.y)
        })
        .collect();
    let mut shocked = 0;
    for (id, ex, ey) in ids {
        if shocked >= 8 {
            break;
        }
        let side = world.ents.get(id).map(|e| side_of(world, e)).unwrap_or(255);
        if side != nation {
            continue;
        }
        if (ex - x) * (ex - x) + (ey - y) * (ey - y) < r2 {
            if let Some(e) = world.ents.get_mut(id) {
                e.morale = e.morale.saturating_sub(4);
                if e.morale < 25 && e.state != U_ROUT {
                    e.state = U_ROUT;
                    e.target = NULL_ENT;
                }
            }
            shocked += 1;
        }
    }
}

pub fn tick_combat(world: &mut World) {
    // --- engagement acquisition (staggered by slot) -------------------------
    let phase = (world.tick_total % 4) as u32;
    let cand: Vec<EntId> = world
        .ents
        .slots
        .iter()
        .enumerate()
        .filter(|(i, s)| {
            s.alive
                && ((*i as u32) & 3) == phase
                && (s.is_unit()
                    && (s.state == U_MARCH || s.state == U_GARRISON)
                    && s.target == NULL_ENT
                    || !s.is_unit() && (s.state == A_WANDER || s.state == A_GRAZE))
        })
        .map(|(i, s)| ((s.gen as u32) << 20) | i as u32)
        .collect();
    for id in cand {
        let Some(me) = world.ents.get(id) else {
            continue;
        };
        let (mx, my) = (me.x, me.y);
        if me.is_unit() {
            // Units look for enemy units within stance-dependent aggro range.
            let army_stance = world.army(me.army).map(|a| a.stance).unwrap_or(1);
            let range = match army_stance {
                0 => 28.0,
                2 => 72.0,
                _ => 44.0,
            } + if me.kind == Kind::Cavalry { 24.0 } else { 0.0 };
            let mut best: Option<(f32, EntId)> = None;
            let ids: Vec<EntId> = world
                .ents
                .slots
                .iter()
                .enumerate()
                .filter(|(_, s)| s.alive && s.is_unit() && s.state != U_ROUT)
                .map(|(i, s)| ((s.gen as u32) << 20) | i as u32)
                .collect();
            for oid in ids {
                let Some(o) = world.ents.get(oid) else {
                    continue;
                };
                if !hostile(world, me_nation(world, me), o_nation(world, o)) {
                    continue;
                }
                if o.kind == Kind::Settler && me.kind != Kind::Cavalry {
                    continue; // settlers are escorted prizes, not blockers
                }
                let d = ((o.x - mx) * (o.x - mx) + (o.y - my) * (o.y - my)).sqrt();
                if d > range {
                    continue;
                }
                // Prefer already-routing enemies (pursuit) and closer ones.
                let bias = if o.state == U_ROUT { 0.6 } else { 1.0 };
                if best.map(|(bd, _)| d * bias < bd).unwrap_or(true) {
                    best = Some((d * bias, oid));
                }
            }
            if let Some((_, oid)) = best {
                if let Some(e) = world.ents.get_mut(id) {
                    e.target = oid;
                    e.state = U_ENGAGE;
                }
            }
        } else {
            // Animals: wolves hunt deer & stragglers at night; prey flees wolves.
            match me.kind {
                Kind::Wolf => {
                    let mut best: Option<(f32, EntId)> = None;
                    let ids: Vec<EntId> = world
                        .ents
                        .slots
                        .iter()
                        .enumerate()
                        .filter(|(_, s)| {
                            s.alive && (s.kind == Kind::Deer || (s.is_unit() && s.state == U_ROUT))
                        })
                        .map(|(i, s)| ((s.gen as u32) << 20) | i as u32)
                        .collect();
                    for oid in ids {
                        let Some(o) = world.ents.get(oid) else {
                            continue;
                        };
                        let d = ((o.x - mx) * (o.x - mx) + (o.y - my) * (o.y - my)).sqrt();
                        if d > 60.0 {
                            continue;
                        }
                        if best.map(|(bd, _)| d < bd).unwrap_or(true) {
                            best = Some((d, oid));
                        }
                    }
                    if let Some((_, oid)) = best {
                        if let Some(e) = world.ents.get_mut(id) {
                            e.target = oid;
                            e.state = A_HUNT;
                        }
                    }
                }
                Kind::Deer | Kind::Sheep | Kind::Chicken | Kind::Cow => {
                    let mut threat: Option<(f32, f32)> = None;
                    let ids: Vec<EntId> = world
                        .ents
                        .slots
                        .iter()
                        .enumerate()
                        .filter(|(_, s)| s.alive && s.kind == Kind::Wolf)
                        .map(|(i, s)| ((s.gen as u32) << 20) | i as u32)
                        .collect();
                    for oid in ids {
                        let Some(o) = world.ents.get(oid) else {
                            continue;
                        };
                        let d = ((o.x - mx) * (o.x - mx) + (o.y - my) * (o.y - my)).sqrt();
                        if d < 56.0 {
                            threat = Some((o.x, o.y));
                            break;
                        }
                    }
                    if let Some((wx, wy)) = threat {
                        let dx = mx - wx;
                        let dy = my - wy;
                        let d = (dx * dx + dy * dy).sqrt().max(1.0);
                        if let Some(e) = world.ents.get_mut(id) {
                            e.state = A_FLEE;
                            e.fear = 140;
                            e.wander_x = mx + dx / d * 90.0;
                            e.wander_y = my + dy / d * 90.0;
                        }
                    }
                }
                _ => {}
            }
        }
    }

    // --- attacks & projectiles ---------------------------------------------
    let fighters: Vec<EntId> = world
        .ents
        .slots
        .iter()
        .enumerate()
        .filter(|(_, s)| s.alive && s.is_unit() && s.state == U_ENGAGE && s.cd == 0)
        .map(|(i, s)| ((s.gen as u32) << 20) | i as u32)
        .collect();
    for id in fighters {
        let Some(me) = world.ents.get(id) else {
            continue;
        };
        let (mx, my) = (me.x, me.y);
        let stat = me.stat();
        let army_id = me.army;
        let kind = me.kind;
        // Siege engines with a wall objective shoot walls, not people.
        let wall_shot = match (kind, world.army(army_id).map(|a| a.objective)) {
            (Kind::Catapult, Some(Objective::AttackCity(c)))
            | (Kind::Ram, Some(Objective::AttackCity(c))) => find_wall_target(
                world,
                mx,
                my,
                c,
                if kind == Kind::Catapult { 96.0 } else { 18.0 },
            ),
            _ => None,
        };
        if let Some((city, seg_i)) = wall_shot {
            let seg = world
                .city(city)
                .and_then(|c| c.wall.get(seg_i as usize))
                .cloned();
            if let Some(seg) = seg {
                let sx = seg.tx as f32 * TILE as f32 + 4.0;
                let sy = seg.ty as f32 * TILE as f32 + 4.0;
                if kind == Kind::Catapult {
                    world.projectiles.push(Proj {
                        kind: ProjKind::Rock,
                        src: (mx, my - 6.0),
                        dst: (sx, sy),
                        t: 0.0,
                        speed: stat.proj_speed,
                        arc: 26.0,
                        dmg: stat.atk,
                        from: me_nation(world, me),
                        target_ent: NULL_ENT,
                        target_wall: Some((city, seg_i)),
                    });
                } else {
                    // Rams knock at the gates.
                    damage_wall(world, city, seg_i, stat.atk);
                }
                if let Some(e) = world.ents.get_mut(id) {
                    e.cd = e.cd_max;
                    e.anim = 4;
                }
            }
            continue;
        }
        let tgt = me.target;
        let Some(t) = world.ents.get(tgt) else {
            if let Some(e) = world.ents.get_mut(id) {
                e.target = NULL_ENT;
                e.state = U_MARCH;
            }
            continue;
        };
        let (tx, ty) = (t.x, t.y);
        drop(t);
        let d = ((tx - mx) * (tx - mx) + (ty - my) * (ty - my)).sqrt();
        if d > stat.range * 1.25 {
            // Drift closer.
            if let Some(e) = world.ents.get_mut(id) {
                let dx = tx - mx;
                let dy = ty - my;
                let dd = (dx * dx + dy * dy).sqrt().max(1.0);
                let sp = e.stat().speed;
                e.x += dx / dd * sp;
                e.y += dy / dd * sp;
                if dx.abs() > 0.6 {
                    e.dir = if dx > 0.0 { 1 } else { -1 };
                }
                e.anim_t += 1;
                if e.anim_t >= 6 {
                    e.anim_t = 0;
                    e.anim = (e.anim + 1) & 3;
                }
            }
            continue;
        }
        if stat.proj_speed > 0.0 {
            let pk = if kind == Kind::Catapult {
                ProjKind::Rock
            } else {
                ProjKind::Arrow
            };
            world.projectiles.push(Proj {
                kind: pk,
                src: (mx, my - 4.0),
                dst: (tx, ty),
                t: 0.0,
                speed: stat.proj_speed,
                arc: (d * 0.35).min(20.0),
                dmg: stat.atk,
                from: me_nation(world, me),
                target_ent: tgt,
                target_wall: None,
            });
        } else {
            apply_hit(world, tgt, stat.atk, kind);
        }
        if let Some(e) = world.ents.get_mut(id) {
            e.cd = e.cd_max;
            e.anim = 4;
            e.anim_t = 0;
        }
    }

    // --- projectiles advance -------------------------------------------------
    let mut landed: Vec<usize> = Vec::new();
    for (pi, p) in world.projectiles.iter_mut().enumerate() {
        let len = ((p.dst.0 - p.src.0).powi(2) + (p.dst.1 - p.src.1).powi(2))
            .sqrt()
            .max(1.0);
        p.t += p.speed / len;
        if p.t >= 1.0 {
            landed.push(pi);
        }
    }
    for pi in landed.into_iter().rev() {
        let p = world.projectiles.swap_remove(pi);
        // Dust where a rock lands.
        if p.kind == ProjKind::Rock {
            ops::add_decal(world, DecalKind::Scorch, p.dst.0, p.dst.1, 2);
        }
        if let Some((city, seg_i)) = p.target_wall {
            damage_wall(world, city, seg_i, p.dmg);
            continue;
        }
        if p.target_ent != NULL_ENT {
            if let Some(t) = world.ents.get(p.target_ent) {
                let miss = ((t.x - p.dst.0) * (t.x - p.dst.0) + (t.y - p.dst.1) * (t.y - p.dst.1))
                    .sqrt()
                    > 10.0;
                if !miss {
                    apply_hit(world, p.target_ent, p.dmg, Kind::Archer);
                }
            }
        }
    }

    // --- tower fire during sieges -------------------------------------------
    for cid in 0..world.cities.len() as u16 {
        let Some(c) = world.cities.get_mut(cid as usize) else {
            continue;
        };
        let Some(siege) = c.siege.as_mut() else {
            continue;
        };
        if siege.tower_cd > 0 {
            siege.tower_cd -= 1;
            continue;
        }
        siege.tower_cd = 80;
        let city_id = c.id;
        let (cx, cy) = (c.cx, c.cy);
        let wall = c.wall.clone();
        let besieger = siege.besieger;
        // Find an enemy in reach of any intact tower.
        let mut fired = false;
        for seg in &wall {
            if seg.kind != WallKind::Tower || seg.hp == 0 {
                continue;
            }
            let sx = seg.tx as f32 * TILE as f32 + 4.0;
            let sy = seg.ty as f32 * TILE as f32 + 4.0;
            let ids: Vec<EntId> = world
                .ents
                .slots
                .iter()
                .enumerate()
                .filter(|(_, s)| s.alive && s.is_unit())
                .map(|(i, s)| ((s.gen as u32) << 20) | i as u32)
                .collect();
            for oid in ids {
                let Some(o) = world.ents.get(oid) else {
                    continue;
                };
                if !hostile(
                    world,
                    world.city(city_id).map(|c| c.nation).unwrap_or(255),
                    o_nation(world, o),
                ) {
                    continue;
                }
                let d = ((o.x - sx) * (o.x - sx) + (o.y - sy) * (o.y - sy)).sqrt();
                if d > 46.0 {
                    continue;
                }
                world.projectiles.push(Proj {
                    kind: ProjKind::Arrow,
                    src: (sx, sy - 10.0),
                    dst: (o.x, o.y),
                    t: 0.0,
                    speed: 3.2,
                    arc: 8.0,
                    dmg: 6,
                    from: world.city(city_id).map(|c| c.nation).unwrap_or(255),
                    target_ent: oid,
                    target_wall: None,
                });
                fired = true;
                break;
            }
            if fired {
                break;
            }
        }
        let _ = (cx, cy, besieger);
    }

    // --- morale decay, routs, deaths -----------------------------------------
    let mut deaths: Vec<(EntId, NationId, f32, f32)> = Vec::new();
    for i in 0..world.ents.slots.len() {
        let (id, alive, hp, _morale, state) = {
            let s = &world.ents.slots[i];
            (
                ((s.gen as u32) << 20) | i as u32,
                s.alive,
                s.hp,
                s.morale,
                s.state,
            )
        };
        if !alive {
            continue;
        }
        if hp <= 0 {
            let (x, y, nation) = match world.ents.get(id) {
                Some(e) => (e.x, e.y, me_nation(world, e)),
                None => (0.0, 0.0, 255),
            };
            deaths.push((id, nation, x, y));
            continue;
        }
        // Rout recovery: no enemies near, spirit slowly returns.
        if state == U_ROUT {
            let (home, ex, ey) = match world.ents.get(id) {
                Some(e) => (e.home, e.x, e.y),
                None => continue,
            };
            let Some(e) = world.ents.get_mut(id) else {
                continue;
            };
            e.morale = (e.morale as u16 + 1).min(100) as u8;
            if e.morale >= 55 {
                e.state = U_MARCH;
                e.target = NULL_ENT;
            }
            drop(e);
            // Flee toward home city.
            if let Some(c) = world.city(home) {
                let tx = c.cx as f32 * TILE as f32 + 4.0;
                let ty = c.cy as f32 * TILE as f32 + 4.0;
                let dx = tx - ex;
                let dy = ty - ey;
                let d = (dx * dx + dy * dy).sqrt().max(1.0);
                let sp = world.ents.get(id).map(|e| e.stat().speed).unwrap_or(0.5) * 1.2;
                if let Some(e) = world.ents.get_mut(id) {
                    e.x += dx / d * sp;
                    e.y += dy / d * sp;
                    if d < 40.0 {
                        e.state = U_GARRISON;
                    }
                }
            }
        }
    }
    for (id, nation, x, y) in deaths {
        let kind = world.ents.get(id).map(|e| e.kind).unwrap_or(Kind::Sword);
        let was_army = world.ents.get(id).map(|e| e.army).unwrap_or(0);
        let _ = was_army;
        if let Some(_snap) = ops::kill_ent(world, id) {
            nearby_allies_shock(world, x, y, nation, 26.0);
            let _ = kind;
        }
    }

    // Cooldowns tick for everyone at the end.
    for s in world.ents.slots.iter_mut() {
        if s.alive && s.cd > 0 {
            s.cd -= 1;
            if s.cd == 0 && s.anim == 4 {
                s.anim = 0;
            }
        }
    }
}

fn me_nation(world: &World, e: &Ent) -> NationId {
    if e.army != 0 {
        if let Some(a) = world.army(e.army) {
            return a.nation;
        }
    }
    if let Some(c) = world.city(e.home) {
        return c.nation;
    }
    255
}

fn o_nation(world: &World, e: &Ent) -> NationId {
    me_nation(world, e)
}
