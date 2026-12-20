//! Shared world operations used by worldgen, the simulation and the
//! controllers: spawning, army lifecycle, city capture, tile ownership.

use crate::consts::*;
use crate::rng::hash2;
use crate::world::*;

/// Spawn one creature. `slot` is the formation index (units) or herd rank.
pub fn spawn_ent(
    world: &mut World,
    kind: Kind,
    x: f32,
    y: f32,
    army: ArmyId,
    home: CityId,
    state: u8,
    slot: u16,
) -> EntId {
    let st = &KIND_TABLE[kind as usize];
    let dir = if hash2(x as i32, y as i32, world.params.seed) & 1 == 0 {
        -1
    } else {
        1
    };
    let e = Ent {
        kind,
        gen: 1,
        alive: true,
        x,
        y,
        hp: st.hp,
        morale: st.morale,
        dir,
        anim: 0,
        anim_t: 0,
        cd: 0,
        cd_max: st.atk_cd,
        target: NULL_ENT,
        army,
        home,
        state,
        slot,
        ttl: 0,
        fear: 0,
        wander_x: x,
        wander_y: y,
        wander_t: 0,
    };
    let id = world.ents.alloc(e);
    if let Some(a) = world.army_mut(army) {
        a.ents.push(id);
    }
    id
}

/// New empty army anchored at a point.
pub fn create_army(
    world: &mut World,
    nation: NationId,
    x: f32,
    y: f32,
    objective: Objective,
) -> ArmyId {
    let id = world.armies.iter().map(|a| a.id).max().unwrap_or(0) + 1;
    let name = {
        if let Some(n) = world.nations.get_mut(nation as usize) {
            n.army_seq += 1;
            let nm = n.name.clone();
            crate::names::army_name(&nm, n.army_seq as usize)
        } else {
            "散军".to_string()
        }
    };
    let army = Army {
        id,
        nation,
        name,
        ents: Vec::new(),
        formation: 1,
        x,
        y,
        dest: (x, y),
        path: Vec::new(),
        path_i: 0,
        objective,
        stance: 1,
        camping: false,
        rations: 5.0,
        last_path_day: 0,
    };
    world.armies.push(army);
    id
}

/// Remove an army and detach (not kill) its members.
pub fn disband_army(world: &mut World, id: ArmyId, scatter: bool) {
    let mut taken: Vec<EntId> = Vec::new();
    if let Some(a) = world.army_mut(id) {
        taken = std::mem::take(&mut a.ents);
        a.objective = Objective::Hold;
    }
    for eid in taken {
        if let Some(e) = world.ents.get_mut(eid) {
            e.army = 0;
            if scatter {
                e.state = U_MARCH;
            }
        }
    }
    if let Some(a) = world.army_mut(id) {
        a.id = 0; // tombstone; vectors keep slots so ids stay stable
    }
}

/// Kill an entity: detach from army, leave a decal, return the snapshot.
pub fn kill_ent(world: &mut World, id: EntId) -> Option<Ent> {
    let snap = world.ents.kill(id)?;
    if let Some(a) = world.army_mut(snap.army) {
        if let Some(p) = a.ents.iter().position(|&e| e == id) {
            a.ents.remove(p);
        }
    }
    add_decal(
        world,
        if snap.is_unit() {
            DecalKind::CorpseUnit
        } else {
            DecalKind::CorpseAnimal
        },
        snap.x,
        snap.y,
        (snap.slot % 3) as u8,
    );
    // Blood under heavy hits.
    if snap.is_unit() {
        add_decal(
            world,
            DecalKind::Blood,
            snap.x + 3.0,
            snap.y + 1.0,
            (snap.slot % 2) as u8,
        );
    }
    Some(snap)
}

pub fn add_decal(world: &mut World, kind: DecalKind, x: f32, y: f32, variant: u8) {
    if world.decals.len() >= MAX_DECALS {
        world.decals.remove(0);
    }
    world.decals.push(Decal {
        kind,
        x,
        y,
        variant,
        born_tick: world.tick_total,
        ttl: match kind {
            DecalKind::CorpseUnit | DecalKind::CorpseAnimal => 6_000,
            DecalKind::Blood => 3_600,
            _ => 9_000,
        },
    });
}

/// Claim every tile of a city's ground (inside the ring plus farms) for a
/// nation, and refresh the minimap.
pub fn set_city_owner(world: &mut World, city_id: CityId, nation: NationId) {
    let Some(c) = world.city(city_id) else { return };
    let (cx, cy, r) = (c.cx, c.cy, c.ring_r as i32 + 10);
    let farms = c.farms.clone();
    let rr = r * r;
    for ty in (cy - r).max(0)..(cy + r).min(world.size as i32 - 1) {
        for tx in (cx - r).max(0)..(cx + r).min(world.size as i32 - 1) {
            let dx = tx - cx;
            let dy = ty - cy;
            if dx * dx + dy * dy <= rr {
                if let Some(i) = world.idx(tx, ty) {
                    // Claim any non-sea tile; walls and buildings belong to
                    // whoever holds the city, so they flip with it.
                    let biome = world.biome[i];
                    if biome != Biome::Deep as u8 && biome != Biome::Shelf as u8 {
                        world.owner[i] = nation;
                    }
                }
            }
        }
    }
    for (tx, ty) in farms {
        if let Some(i) = world.idx(tx, ty) {
            world.owner[i] = nation;
        }
    }
    if let Some(c) = world.city_mut(city_id) {
        c.nation = nation;
        c.rebel_clock = 0;
    }
    world.map_dirty = true;
}

/// Flip a city to a conqueror. `sack` = fought street by street.
pub fn capture_city(world: &mut World, city_id: CityId, by: NationId, sack: bool) {
    let (name, old) = {
        let Some(c) = world.city(city_id) else { return };
        (c.name.clone(), c.nation)
    };
    set_city_owner(world, city_id, by);
    let Some(c) = world.city_mut(city_id) else {
        return;
    };
    c.loyalty = if sack { 30 } else { 45 };
    c.siege = None;
    c.prod.clear();
    if sack {
        c.pop = (c.pop as f32 * 0.72) as u32;
        c.food *= 0.4;
    }
    // A third of the walls become rubble in the storm.
    let n = c.wall.len();
    let hits = n / 3;
    for k in 0..hits {
        let i = (k * 3) % n.max(1);
        if let Some(seg) = c.wall.get_mut(i) {
            if seg.kind != WallKind::Breach {
                seg.kind = WallKind::Breach;
                seg.hp = 0;
            }
        }
    }
    let by_name = world
        .nation_any(by)
        .map(|n| n.name.clone())
        .unwrap_or_else(|| "?".into());
    let old_name = world
        .nation_any(old)
        .map(|n| n.name.clone())
        .unwrap_or_else(|| "?".into());
    world.push_event(
        3,
        format!(
            "{by_name}攻陷了{old_name}的{name}{}",
            if sack {
                "，巷战之后满目疮痍"
            } else {
                ""
            }
        ),
    );
    world.mark_city_chunk(city_id);
    // Dead nation check: no cities left and no armies -> fallen.
    check_nation_dead(world, old);
}

pub fn check_nation_dead(world: &mut World, nation: NationId) {
    if world.nations.get(nation as usize).map(|n| n.alive) != Some(true) {
        return;
    }
    let has_city = world.cities.iter().any(|c| c.nation == nation);
    let has_army = world
        .armies
        .iter()
        .any(|a| a.nation == nation && a.id != 0 && !a.ents.is_empty());
    if !has_city && !has_army {
        if let Some(n) = world.nations.get_mut(nation as usize) {
            n.alive = false;
            n.dead_day = world.day;
        }
        let name = world
            .nations
            .get(nation as usize)
            .map(|n| n.name.clone())
            .unwrap_or_default();
        world.push_event(3, format!("{name}灭亡了。它的历史到此为止"));
    }
}

/// Build a starter army for a capital.
pub fn seed_garrison(world: &mut World, nation: NationId, city: CityId, size: u8) -> ArmyId {
    let (cx, cy) = {
        let c = world.city(city).unwrap();
        (
            c.cx as f32 * TILE as f32 + 4.0,
            c.cy as f32 * TILE as f32 + 4.0,
        )
    };
    let aid = create_army(world, nation, cx, cy, Objective::Garrison(city));
    let recipe: [(Kind, u8); 4] = [
        (Kind::Sword, size.saturating_sub(3)),
        (Kind::Spear, 4),
        (Kind::Archer, 3),
        (Kind::Cavalry, 2),
    ];
    let mut slot = 0u16;
    for (kind, n) in recipe {
        for _ in 0..n {
            let (ox, oy) = formation_offset(1, slot as usize);
            spawn_ent(world, kind, cx + ox, cy + oy, aid, city, U_GARRISON, slot);
            slot += 1;
        }
    }
    if let Some(a) = world.army_mut(aid) {
        a.rations = 6.0;
    }
    aid
}
