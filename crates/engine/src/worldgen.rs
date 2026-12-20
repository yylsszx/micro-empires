//! Procedural world generation: terrain, rivers, capitals with walled cities,
//! ancient roads between capitals, and wildlife.
//!
//! Everything draws from `World.rng` in a fixed order, so a seed always makes
//! the same world. Heights are a throwaway working array; only the classified
//! biomes and decor survive into the world.

use crate::consts::*;
use crate::names;
use crate::ops;
use crate::rng::{hash01, Rng};
use crate::world::*;

// ---------------------------------------------------------------- noise -----

fn value_noise(x: f32, y: f32, seed: u64) -> f32 {
    let xi = x.floor() as i32;
    let yi = y.floor() as i32;
    let fx = x - xi as f32;
    let fy = y - yi as f32;
    let sx = fx * fx * (3.0 - 2.0 * fx);
    let sy = fy * fy * (3.0 - 2.0 * fy);
    let h = |i: i32, j: i32| hash01(i, j, seed);
    let n00 = h(xi, yi);
    let n10 = h(xi + 1, yi);
    let n01 = h(xi, yi + 1);
    let n11 = h(xi + 1, yi + 1);
    let a = n00 + (n10 - n00) * sx;
    let b = n01 + (n11 - n01) * sx;
    a + (b - a) * sy
}

fn fbm(x: f32, y: f32, seed: u64, octaves: u32) -> f32 {
    let mut acc = 0.0;
    let mut amp = 0.5;
    let mut norm = 0.0;
    let mut fx = x;
    let mut fy = y;
    for _ in 0..octaves {
        acc += value_noise(fx, fy, seed) * amp;
        norm += amp;
        amp *= 0.5;
        fx *= 2.03;
        fy *= 1.97;
    }
    acc / norm
}

// ------------------------------------------------------------ parameters ----

impl WorldParams {
    /// Ready-made parameters: the first `n` nation presets with the given
    /// controllers (cycled if fewer controllers than nations).
    pub fn generate(seed: u64, size: u32, n: usize, controllers: &[CtrlKind]) -> WorldParams {
        let n = n.clamp(2, names::NATION_PRESETS.len().min(MAX_NATIONS - 1));
        let mut nations = Vec::with_capacity(n);
        for i in 0..n {
            let p = &names::NATION_PRESETS[i % names::NATION_PRESETS.len()];
            nations.push(NationSpec {
                name: p.name.to_string(),
                roof: p.roof.to_string(),
                banner: p.banner,
                ctrl: controllers.get(i).copied().unwrap_or(CtrlKind::Rules),
            });
        }
        WorldParams {
            seed,
            size: if MAP_SIZES.contains(&size) { size } else { 768 },
            name: format!("微光大陆-{}", seed % 10000),
            nations,
        }
    }
}

// ------------------------------------------------------------- generate -----

pub fn generate(params: &WorldParams) -> World {
    let size = params.size;
    let n2 = (size * size) as usize;
    let mut world = World {
        params: params.clone(),
        size,
        tick_total: 0,
        day: 1,
        tick_in_day: 0,
        rng: Rng::seeded(params.seed),
        biome: vec![0u8; n2],
        owner: vec![OWNER_NONE; n2],
        struct_k: vec![0u8; n2],
        struct_i: vec![0u16; n2],
        decor: vec![0u8; n2],
        nations: Vec::new(),
        cities: Vec::new(),
        armies: Vec::new(),
        ents: EntPool::new(),
        projectiles: Vec::new(),
        decals: Vec::new(),
        diplo: Diplomacy::new(params.nations.len()),
        events: EventLog::new(),
        brains: Vec::new(),
        dirty_chunks: Vec::new(),
        map_dirty: true,
        tick_budget_used: 0,
        rebel_slot: 0,
        rebel_foe: 0,
        path_epoch: 1,
        llm_outbox: Vec::new(),
    };

    for spec in &params.nations {
        world.nations.push(Nation {
            id: world.nations.len() as NationId,
            name: spec.name.clone(),
            roof: spec.roof.clone(),
            banner: spec.banner,
            alive: true,
            capital: 0,
            gold: 260.0,
            ctrl: spec.ctrl,
            llm: LlmCfg::default_local(),
            army_seq: 0,
            dead_day: 0,
            festival_today: false,
        });
        world.brains.push(match spec.ctrl {
            CtrlKind::Neuro => Some(crate::brain::NeuroState::new(&mut world.rng)),
            _ => None,
        });
    }
    // The permanent rebel faction (see world::REBEL_ID).
    world.rebel_slot = world.nations.len() as u8;
    world.nations.push(Nation {
        id: REBEL_ID,
        name: "叛军".into(),
        roof: String::new(),
        banner: 41,
        alive: true,
        capital: 0,
        gold: 0.0,
        ctrl: CtrlKind::Rules,
        llm: LlmCfg::default_local(),
        army_seq: 0,
        dead_day: 0,
        festival_today: false,
    });
    world.brains.push(None);
    world.rebel_foe = 0;

    let heights = terrain(&mut world);
    rivers(&mut world, &heights);
    beaches(&mut world);
    decorate(&mut world);

    // Capitals.
    let mut caps: Vec<(NationId, i32, i32)> = Vec::new();
    for _ in 0..params.nations.len() {
        match place_capital(&world, &heights, &caps) {
            Some(p) => caps.push(p),
            None => caps.push((caps.len() as NationId, size as i32 / 2, size as i32 / 2)),
        }
    }

    // Cities + garrisons, then owner claims.
    let mut new_cities: Vec<(CityId, i32, i32)> = Vec::new();
    for &(nation, cx, cy) in &caps {
        let id = build_city(&mut world, nation, cx, cy, 3, true, &caps);
        new_cities.push((id, cx, cy));
        if let Some(n) = world.nations.get_mut(nation as usize) {
            n.capital = id;
        }
        ops::set_city_owner(&mut world, id, nation);
        ops::seed_garrison(&mut world, nation, id, 9);
    }

    // Ancient roads: minimum spanning tree over capitals, gate to gate.
    let edges = mst(&new_cities);
    for (a, b) in edges {
        road_between(&mut world, a, b);
    }

    wildlife(&mut world, &caps);

    world.push_event(
        0,
        format!(
            "《{}》苏醒了：{}个国度在废土上立起旗帜",
            world.params.name,
            world.nations.len()
        ),
    );
    let lines: Vec<String> = world
        .nations
        .iter()
        .map(|n| {
            let ctrl_name = match n.ctrl {
                CtrlKind::Rules => "本地规则",
                CtrlKind::Neuro => "自进化神经网络",
                CtrlKind::Llm => "LLM",
            };
            format!("{}由{}主导", n.name, ctrl_name)
        })
        .collect();
    for l in lines {
        world.push_event(0, l);
    }
    world
}

// -------------------------------------------------------------- terrain -----

fn terrain(world: &mut World) -> Vec<f32> {
    let size = world.size;
    let n2 = (size * size) as usize;
    let mut heights = vec![0.0f32; n2];
    let seed = world.params.seed;
    let s = size as f32;
    for ty in 0..size as i32 {
        for tx in 0..size as i32 {
            let i = (ty * size as i32 + tx) as usize;
            let nx = tx as f32 / s * 7.0;
            let ny = ty as f32 / s * 7.0;
            let h = fbm(nx, ny, seed, 5);
            // Pull edges under the sea so land never touches the border.
            let ex = (tx as f32 / s * 2.0 - 1.0).abs();
            let ey = (ty as f32 / s * 2.0 - 1.0).abs();
            let edge = ex.max(ey);
            let h = if edge > 0.94 {
                h * 0.25
            } else {
                h * (1.0 - (edge - 0.80).max(0.0) * 3.2)
            };
            heights[i] = h;
            let m = fbm(nx * 1.3 + 31.0, ny * 1.3 - 17.0, seed ^ 0x5eed, 4);
            let temp = 1.0 - (ty as f32 / s); // north cold, south hot
            let b: Biome = if h < 0.34 {
                if h < 0.24 {
                    Biome::Deep
                } else {
                    Biome::Shelf
                }
            } else if h > 0.76 {
                Biome::Mountain
            } else if h > 0.68 {
                Biome::Rock
            } else if temp < 0.16 {
                Biome::Snow
            } else if m < 0.34 && temp > 0.62 {
                Biome::Desert
            } else if m < 0.42 && temp > 0.45 {
                Biome::Savanna
            } else if m > 0.62 && h < 0.52 {
                Biome::Marsh
            } else if m > 0.52 {
                Biome::Forest
            } else {
                Biome::Grass
            };
            world.biome[i] = b as u8;
        }
    }
    heights
}

fn rivers(world: &mut World, heights: &[f32]) {
    let size = world.size as i32;
    let seed = world.params.seed;
    let mut made = 0u32;
    'src: for ty in 2..size - 2 {
        for tx in 2..size - 2 {
            if made >= 24 {
                break 'src;
            }
            let i = (ty * size + tx) as usize;
            if heights[i] < 0.74 || (tx + ty * 3) % 29 != 0 {
                continue;
            }
            // Descend to the sea, carving fresh water.
            let (mut x, mut y) = (tx, ty);
            let mut steps = 0;
            while steps < 260 {
                steps += 1;
                let ci = (y * size + x) as usize;
                let b = BIOMES[world.biome[ci] as usize];
                if b.is_water() && b != Biome::Fresh {
                    break;
                }
                world.biome[ci] = Biome::Fresh as u8;
                let mut best = (x, y);
                let mut best_h = heights[ci];
                for dy in -1..=1 {
                    for dx in -1..=1 {
                        if dx == 0 && dy == 0 {
                            continue;
                        }
                        let (nx, ny) = (x + dx, y + dy);
                        if nx < 1 || ny < 1 || nx >= size - 1 || ny >= size - 1 {
                            continue;
                        }
                        let ni = (ny * size + nx) as usize;
                        if heights[ni] < best_h {
                            best_h = heights[ni];
                            best = (nx, ny);
                        }
                    }
                }
                if best == (x, y) {
                    // A pit: turn it into a pond and stop.
                    for dy in -1..=1 {
                        for dx in -1..=1 {
                            let ni = ((y + dy) * size + (x + dx)) as usize;
                            if !BIOMES[world.biome[ni] as usize].blocks()
                                || BIOMES[world.biome[ni] as usize] == Biome::Fresh
                            {
                                world.biome[ni] = Biome::Fresh as u8;
                            }
                        }
                    }
                    break;
                }
                (x, y) = best;
            }
            made += 1;
            let _ = seed;
        }
    }
}

fn beaches(world: &mut World) {
    let size = world.size as i32;
    let is_sea = |world: &World, x: i32, y: i32| -> bool {
        world
            .idx(x, y)
            .map(|i| {
                let b = BIOMES[world.biome[i] as usize];
                b == Biome::Deep || b == Biome::Shelf
            })
            .unwrap_or(false)
    };
    for ty in 0..size {
        for tx in 0..size {
            let i = (ty * size + tx) as usize;
            let b = BIOMES[world.biome[i] as usize];
            if !matches!(b, Biome::Grass | Biome::Savanna | Biome::Forest) {
                continue;
            }
            if is_sea(world, tx + 1, ty)
                || is_sea(world, tx - 1, ty)
                || is_sea(world, tx, ty + 1)
                || is_sea(world, tx, ty - 1)
            {
                world.biome[i] = Biome::Beach as u8;
            }
        }
    }
}

fn decorate(world: &mut World) {
    let size = world.size as i32;
    let seed = world.params.seed;
    for ty in 0..size {
        for tx in 0..size {
            let i = (ty * size + tx) as usize;
            if world.struct_k[i] != 0 {
                continue;
            }
            let r = hash01(tx, ty, seed ^ 0xd3c0);
            let b = BIOMES[world.biome[i] as usize];
            let d: u8 = match b {
                Biome::Forest => {
                    if r < 0.52 {
                        1
                    } else if r < 0.72 {
                        2
                    } else if r < 0.78 {
                        3
                    } else {
                        0
                    }
                }
                Biome::Grass => {
                    if r < 0.05 {
                        2
                    } else if r < 0.11 {
                        5
                    } else if r < 0.14 {
                        3
                    } else {
                        0
                    }
                }
                Biome::Savanna => {
                    if r < 0.10 {
                        3
                    } else if r < 0.12 {
                        2
                    } else {
                        0
                    }
                }
                Biome::Snow => {
                    if r < 0.07 {
                        1
                    } else {
                        0
                    }
                }
                Biome::Marsh => {
                    if r < 0.42 {
                        6
                    } else {
                        0
                    }
                }
                Biome::Rock => {
                    if r < 0.16 {
                        4
                    } else {
                        0
                    }
                }
                Biome::Desert => {
                    if r < 0.04 {
                        4
                    } else {
                        0
                    }
                }
                _ => 0,
            };
            world.decor[i] = d;
        }
    }
}

// ------------------------------------------------------------ capitals ------

fn place_capital(
    world: &World,
    heights: &[f32],
    chosen: &[(NationId, i32, i32)],
) -> Option<(NationId, i32, i32)> {
    let size = world.size as i32;
    let nation = chosen.len() as NationId;
    // Candidate pool on open, low grassland.
    let mut pool: Vec<(i32, i32)> = Vec::new();
    for ty in (6..size - 6).step_by(6) {
        for tx in (6..size - 6).step_by(6) {
            let i = (ty * size + tx) as usize;
            if world.biome[i] != Biome::Grass as u8 {
                continue;
            }
            if heights[i] < 0.44 || heights[i] > 0.64 {
                continue;
            }
            pool.push((tx, ty));
        }
    }
    if pool.is_empty() {
        return None;
    }
    let dist2 = |a: (i32, i32), b: (i32, i32)| -> f32 {
        let (dx, dy) = (a.0 - b.0, a.1 - b.1);
        (dx * dx + dy * dy) as f32
    };
    if chosen.is_empty() {
        // Interior-most candidate.
        let mut best = pool[0];
        let mut best_d = -1.0f32;
        for &p in &pool {
            let d =
                (p.0 as f32 - size as f32 * 0.5).powi(2) + (p.1 as f32 - size as f32 * 0.5).powi(2);
            let edge = (p.0).min(size - p.0).min(p.1).min(size - p.1) as f32;
            let score = edge * 8.0 - d * 0.02;
            if score > best_d {
                best_d = score;
                best = p;
            }
        }
        return Some((nation, best.0, best.1));
    }
    // Farthest point from those already placed.
    let mut best = pool[0];
    let mut best_d = -1.0f32;
    for &p in &pool {
        let mut d = f32::MAX;
        for &(_, cx, cy) in chosen {
            d = d.min(dist2(p, (cx, cy)));
        }
        // Slight preference for the map interior so nations ring the land.
        let edge = (p.0).min(size - p.0).min(p.1).min(size - p.1) as f32;
        let score = d + edge * edge * 0.05;
        if score > best_d {
            best_d = score;
            best = p;
        }
    }
    if best_d < 90.0 * 90.0 && chosen.len() >= 6 {
        return None; // map is packed
    }
    Some((nation, best.0, best.1))
}

// -------------------------------------------------------------- cities ------

fn build_city(
    world: &mut World,
    nation: NationId,
    cx: i32,
    cy: i32,
    level: u8,
    capital: bool,
    caps: &[(NationId, i32, i32)],
) -> CityId {
    let size = world.size as i32;
    let id = world.cities.iter().map(|c| c.id).max().unwrap_or(0) + 1;
    let ring_r: u8 = if capital {
        13
    } else if level >= 2 {
        10
    } else {
        7
    };
    let name = if capital {
        names::capital_name(&mut world.rng)
    } else {
        names::city_name(&mut world.rng)
    };

    let mut city = City {
        id,
        nation,
        founder: nation,
        name,
        cx,
        cy,
        ring_r,
        pop: if capital {
            240 + world.rng.below(80)
        } else {
            70 + world.rng.below(40) * (level as u32)
        },
        food: if capital { 26.0 } else { 14.0 },
        loyalty: if capital { 72 } else { 64 },
        tax: 1,
        wall: Vec::new(),
        buildings: Vec::new(),
        farms: Vec::new(),
        prod: Vec::new(),
        siege: None,
        founded_day: world.day,
        level,
        rebel_clock: 0,
    };

    // --- wall ring -----------------------------------------------------
    // Gates face the two closest other capitals (roads follow the same edges).
    let mut gate_dirs: Vec<f32> = Vec::new();
    let mut with_pos: Vec<(f32, f32)> = caps
        .iter()
        .filter(|&&(n2, _, _)| n2 != nation)
        .map(|&(_, x, y)| {
            let dx = (x - cx) as f32 + 0.001;
            let dy = (y - cy) as f32 + 0.001;
            (dx * dx + dy * dy, (dy / dx).atan())
        })
        .collect();
    with_pos.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    if with_pos.len() >= 2 {
        for (_, ang) in with_pos.iter().take(2) {
            gate_dirs.push(*ang);
        }
    } else {
        gate_dirs.push(0.0);
        gate_dirs.push(std::f32::consts::PI);
    }

    let stone = capital || level >= 2;
    let base_hp: u16 = if stone { 210 + ring_r as u16 * 6 } else { 90 };
    let steps = ring_r as usize * 16;
    let mut seen: std::collections::HashSet<(i32, i32)> = std::collections::HashSet::new();
    let mut placed = 0usize;
    let mut gate_tiles: Vec<(i32, i32)> = Vec::new();
    for k in 0..steps {
        let ang = k as f32 / steps as f32 * std::f32::consts::TAU;
        let wob = (hash01(k as i32, ring_r as i32, world.params.seed) - 0.5) * 2.4;
        let r = ring_r as f32 + wob;
        let tx = cx + (ang.cos() * r).round() as i32;
        let ty = cy + (ang.sin() * r).round() as i32;
        if tx < 2 || ty < 2 || tx >= size - 2 || ty >= size - 2 {
            continue;
        }
        if !seen.insert((tx, ty)) {
            continue;
        }
        let i = (ty * size + tx) as usize;
        if BIOMES[world.biome[i] as usize].is_water() {
            continue; // the sea closes this side
        }
        // Keep a gate tile free of wall.
        let mut is_gate = false;
        for g in &gate_dirs {
            let gtx = cx + (g.cos() * (ring_r as f32 + 1.0)).round() as i32;
            let gty = cy + (g.sin() * (ring_r as f32 + 1.0)).round() as i32;
            let d = (tx - gtx) * (tx - gtx) + (ty - gty) * (ty - gty);
            if d <= 4 {
                is_gate = true;
                break;
            }
        }
        let mut kind = WallKind::Stone;
        let mut hp = base_hp;
        if is_gate && gate_tiles.len() < 2 {
            kind = WallKind::Gate;
            hp = base_hp * 2;
            gate_tiles.push((tx, ty));
        } else if !stone {
            kind = WallKind::Palisade;
        } else if placed % 7 == 3 {
            kind = WallKind::Tower;
            hp = (base_hp as f32 * 2.5) as u16;
        }
        placed += 1;
        let seg = WallSeg {
            tx,
            ty,
            kind,
            orig: kind,
            hp,
            hp_max: hp,
        };
        let seg_i = city.wall.len() as u16;
        city.wall.push(seg);
        world.struct_k[i] = match kind {
            WallKind::Stone => 10,
            WallKind::Palisade => 11,
            WallKind::Gate => 12,
            WallKind::Tower => 13,
            WallKind::Breach => 14,
        };
        world.struct_i[i] = seg_i;
        world.decor[i] = 0;
    }

    // --- interior buildings --------------------------------------------
    let want: Vec<(BldgKind, u8)> = {
        let mut v: Vec<(BldgKind, u8)> = Vec::new();
        // Landmark first so it gets the centre; houses fill the rest.
        if capital {
            v.push((BldgKind::Keep, 6));
            v.push((BldgKind::Temple, 5));
        } else {
            v.push((BldgKind::Keep, level));
        }
        v.push((BldgKind::Well, 1));
        if level >= 2 {
            v.push((BldgKind::Market, 4));
            v.push((BldgKind::Granary, 3));
        }
        v.push((BldgKind::Barn, 4));
        if level >= 2 {
            v.push((BldgKind::Stable, 3));
            if world.rng.chance(0.55) {
                v.push((BldgKind::Windmill, 3));
            }
        }
        let houses = match level {
            3 => 14,
            2 => 9,
            _ => 5,
        };
        for _ in 0..houses {
            v.push((BldgKind::House, 0));
        }
        v
    };

    let mut pending: Vec<(BldgKind, u8, u8, u8)> = Vec::new(); // kind, fw, fh, variant
    for (kind, fw) in want {
        let (fw2, fh2) = kind.footprint();
        let fw3 = if kind == BldgKind::Keep { fw } else { fw2 };
        let fh3 = if kind == BldgKind::Keep { fw } else { fh2 };
        pending.push((kind, fw3, fh3, world.rng.below(8) as u8));
    }
    for (kind, fw, fh, variant) in pending {
        try_place_bldg(world, &mut city, cx, cy, ring_r, kind, fw, fh, variant);
    }

    // --- farms ----------------------------------------------------------
    let farm_n = 12 + 10 * level as usize;
    let mut made = 0;
    let mut attempts = 0;
    while made < farm_n && attempts < farm_n * 12 {
        attempts += 1;
        let ang = world.rng.f32() * std::f32::consts::TAU;
        let rad = ring_r as f32 + 2.0 + world.rng.f32() * 8.0;
        let tx = cx + (ang.cos() * rad).round() as i32;
        let ty = cy + (ang.sin() * rad).round() as i32;
        if tx < 1 || ty < 1 || tx >= size - 1 || ty >= size - 1 {
            continue;
        }
        let i = (ty * size + tx) as usize;
        let b = BIOMES[world.biome[i] as usize];
        if !matches!(b, Biome::Grass | Biome::Savanna | Biome::Forest) {
            continue;
        }
        if world.struct_k[i] != 0 {
            continue;
        }
        world.struct_k[i] = 3;
        world.decor[i] = 0;
        city.farms.push((tx, ty));
        made += 1;
    }

    world.cities.push(city);
    id
}

/// Place one building inside a city if a footprint fits after up to 40 tries.
fn try_place_bldg(
    world: &mut World,
    city: &mut City,
    cx: i32,
    cy: i32,
    ring_r: u8,
    kind: BldgKind,
    fw: u8,
    fh: u8,
    variant: u8,
) -> bool {
    let size = world.size as i32;
    for _ in 0..60 {
        let ang = world.rng.f32() * std::f32::consts::TAU;
        // Landmarks hug the centre, everything else spreads out.
        let (r_lo, r_hi) = match kind {
            BldgKind::Keep => (1.0f32, 4.0f32),
            BldgKind::Temple => (4.0, 8.0),
            _ => (3.0, (ring_r as f32 - 4.0 - fw as f32).max(2.0)),
        };
        let rad = r_lo + world.rng.f32() * (r_hi - r_lo + fw as f32 * 0.5);
        let tx = cx + (ang.cos() * rad).round() as i32 - (fw as i32 / 2);
        let ty = cy + (ang.sin() * rad).round() as i32 - (fh as i32 / 2);
        if tx < 1 || ty < 1 || tx + fw as i32 >= size - 1 || ty + fh as i32 >= size - 1 {
            continue;
        }
        let mut ok = true;
        for dy in 0..fh as i32 {
            for dx in 0..fw as i32 {
                let i = ((ty + dy) * size + (tx + dx)) as usize;
                if world.struct_k[i] != 0 && world.struct_k[i] != 3 {
                    ok = false;
                }
                let b = BIOMES[world.biome[i] as usize];
                if b.blocks() {
                    ok = false;
                }
            }
        }
        if !ok {
            continue;
        }
        let bi = city.buildings.len().min(63);
        city.buildings.push(Bldg {
            kind,
            tx,
            ty,
            fw,
            fh,
            variant,
        });
        for dy in 0..fh as i32 {
            for dx in 0..fw as i32 {
                let i = ((ty + dy) * size + (tx + dx)) as usize;
                world.struct_k[i] = 20;
                // City id in the high bits, building index in the low six.
                world.struct_i[i] = city.id * 64 + bi as u16;
                world.decor[i] = 0;
            }
        }
        return true;
    }
    false
}

// --------------------------------------------------------------- roads ------

fn mst(cities: &[(CityId, i32, i32)]) -> Vec<(usize, usize)> {
    let n = cities.len();
    if n < 2 {
        return Vec::new();
    }
    let mut in_tree = vec![false; n];
    in_tree[0] = true;
    let mut edges = Vec::new();
    for _ in 1..n {
        let mut best: Option<(f32, usize, usize)> = None;
        for a in 0..n {
            if !in_tree[a] {
                continue;
            }
            for b in 0..n {
                if in_tree[b] {
                    continue;
                }
                let dx = cities[a].1 - cities[b].1;
                let dy = cities[a].2 - cities[b].2;
                let d = (dx * dx + dy * dy) as f32;
                if best.is_none() || d < best.unwrap().0 {
                    best = Some((d, a, b));
                }
            }
        }
        if let Some((_, a, b)) = best {
            in_tree[b] = true;
            edges.push((a, b));
        } else {
            break;
        }
    }
    edges
}

/// Dirt road from the gate of city `a` to the gate of city `b`, bridging
/// rivers, sidestepping open sea.
fn road_between(world: &mut World, a: usize, b: usize) {
    let (aca, acb) = (world.cities[a].clone(), world.cities[b].clone());
    let nearest_gate = |c: &City, from: (i32, i32)| -> (i32, i32) {
        let mut best = (c.cx, c.cy);
        let mut bd = i32::MAX;
        for s in &c.wall {
            if s.kind != WallKind::Gate {
                continue;
            }
            let d = (s.tx - from.0) * (s.tx - from.0) + (s.ty - from.1) * (s.ty - from.1);
            if d < bd {
                bd = d;
                best = (s.tx, s.ty);
            }
        }
        best
    };
    let ga = nearest_gate(&aca, (acb.cx, acb.cy));
    let gb = nearest_gate(&acb, (aca.cx, aca.cy));
    let mut x = ga.0;
    let mut y = ga.1;
    let cap = (ga.0 - gb.0).abs() + (ga.1 - gb.1).abs() + 80;
    let mut steps = 0;
    while steps < cap {
        steps += 1;
        if (x - gb.0).abs() <= 1 && (y - gb.1).abs() <= 1 {
            break;
        }
        let dx = (gb.0 - x).signum();
        let dy = (gb.1 - y).signum();
        // Organic wobble: sometimes take the secondary axis first.
        let take_x = if dx != 0 && dy != 0 {
            hash01(x, y, world.params.seed ^ 0x20ad) < 0.5
        } else {
            dx != 0
        };
        let (mut nx, mut ny) = if take_x { (x + dx, y) } else { (x, y + dy) };
        if nx == x && ny == y {
            break;
        }
        let i = match world.idx(nx, ny) {
            Some(i) => i,
            None => break,
        };
        let b = BIOMES[world.biome[i] as usize];
        if b == Biome::Deep || b == Biome::Shelf {
            // Sidestep along the shore.
            let perp = if take_x { (0, 1) } else { (1, 0) };
            let mut found = false;
            for s in 1..=14i32 {
                for sgn in [-1, 1] {
                    nx = x + perp.0 * s * sgn;
                    ny = y + perp.1 * s * sgn;
                    if let Some(j) = world.idx(nx, ny) {
                        let bb = BIOMES[world.biome[j] as usize];
                        if !bb.is_water() && world.struct_k[j] == 0 {
                            found = true;
                            break;
                        }
                    }
                }
                if found {
                    break;
                }
            }
            if !found {
                return; // give up this road; the world will manage
            }
        } else if b == Biome::Fresh {
            if world.struct_k[i] == 0 {
                world.struct_k[i] = 2; // bridge
                world.decor[i] = 0;
            }
            x = nx;
            y = ny;
            continue;
        } else if world.struct_k[i] == 0 {
            world.struct_k[i] = 1; // road
            world.decor[i] = 0;
        }
        x = nx;
        y = ny;
    }
}

/// Found a fresh level-1 city on open land. Returns 0 if the spot is refused
/// (too close to another city or not open).
pub fn found_city(
    world: &mut World,
    nation: NationId,
    tx: i32,
    ty: i32,
    caps: &[(NationId, i32, i32)],
) -> CityId {
    for c in &world.cities {
        let d = (c.cx - tx) * (c.cx - tx) + (c.cy - ty) * (c.cy - ty);
        if d < 20 * 20 {
            return 0;
        }
    }
    if !world.walkable(tx, ty) {
        return 0;
    }
    if let Some(i) = world.idx(tx, ty) {
        if world.owner[i] != OWNER_NONE {
            return 0;
        }
    }
    // Gate direction: toward the nearest same-nation city.
    let same: Vec<(NationId, i32, i32)> = caps
        .iter()
        .filter(|&&(n, _, _)| n == nation)
        .copied()
        .collect();
    let caps_all: Vec<(NationId, i32, i32)> = caps.to_vec();
    let id = build_city(world, nation, tx, ty, 1, false, &caps_all);
    if id == 0 {
        return 0;
    }
    // Road toward the closest friendly city.
    let mut best: Option<usize> = None;
    let mut bd = i32::MAX;
    for (k, c) in world.cities.iter().enumerate() {
        if c.id == id || c.nation != nation {
            continue;
        }
        let d = (c.cx - tx) * (c.cx - tx) + (c.cy - ty) * (c.cy - ty);
        if d < bd {
            bd = d;
            best = Some(k);
        }
    }
    if let Some(k) = best {
        road_between(world, k, (world.cities.len() - 1).max(0));
    }
    let _ = same;
    id
}

/// An empty world shell of the right dimensions: what `saveload::load`
/// starts from before overwriting every array from the save bytes.
pub fn generate_empty_shell(params: &WorldParams) -> World {
    let size = params.size;
    let n2 = (size * size) as usize;
    World {
        params: params.clone(),
        size,
        tick_total: 0,
        day: 1,
        tick_in_day: 0,
        rng: Rng::seeded(params.seed),
        biome: vec![0u8; n2],
        owner: vec![OWNER_NONE; n2],
        struct_k: vec![0u8; n2],
        struct_i: vec![0u16; n2],
        decor: vec![0u8; n2],
        nations: Vec::new(),
        cities: Vec::new(),
        armies: Vec::new(),
        ents: EntPool::new(),
        projectiles: Vec::new(),
        decals: Vec::new(),
        diplo: Diplomacy::new(MAX_NATIONS),
        events: EventLog::new(),
        brains: Vec::new(),
        dirty_chunks: Vec::new(),
        map_dirty: true,
        tick_budget_used: 0,
        rebel_slot: 0,
        rebel_foe: 0,
        path_epoch: 1,
        llm_outbox: Vec::new(),
    }
}

// ------------------------------------------------------------- wildlife -----

fn wildlife(world: &mut World, caps: &[(NationId, i32, i32)]) {
    let size = world.size as i32;
    let ok_spot = |world: &World, tx: i32, ty: i32, min_city: i32| -> bool {
        if tx < 4 || ty < 4 || tx >= size - 4 || ty >= size - 4 {
            return false;
        }
        let Some(i) = world.idx(tx, ty) else {
            return false;
        };
        let b = BIOMES[world.biome[i] as usize];
        if b.blocks() || world.struct_k[i] != 0 {
            return false;
        }
        for &(_, cx, cy) in caps {
            let d = (tx - cx) * (tx - cx) + (ty - cy) * (ty - cy);
            if d < min_city * min_city {
                return false;
            }
        }
        true
    };
    // Deer herds.
    let mut herds = 0;
    let mut attempts = 0;
    while herds < 14 && attempts < 900 {
        attempts += 1;
        let tx = world.rng.below(size as u32 - 8) as i32 + 4;
        let ty = world.rng.below(size as u32 - 8) as i32 + 4;
        if !ok_spot(world, tx, ty, 28) {
            continue;
        }
        let n = 3 + world.rng.below(4);
        for k in 0..n {
            let ox = world.rng.f32_sym() * 10.0;
            let oy = world.rng.f32_sym() * 10.0;
            let x = tx as f32 * TILE as f32 + 4.0 + ox;
            let y = ty as f32 * TILE as f32 + 4.0 + oy;
            ops::spawn_ent(world, Kind::Deer, x, y, 0, 0, A_WANDER, k as u16 + 1);
        }
        herds += 1;
    }
    // Wolf packs, deeper in the woods.
    let mut packs = 0;
    let mut attempts = 0;
    while packs < 7 && attempts < 900 {
        attempts += 1;
        let tx = world.rng.below(size as u32 - 8) as i32 + 4;
        let ty = world.rng.below(size as u32 - 8) as i32 + 4;
        let Some(i) = world.idx(tx, ty) else { continue };
        if BIOMES[world.biome[i] as usize] != Biome::Forest {
            continue;
        }
        if !ok_spot(world, tx, ty, 34) {
            continue;
        }
        let n = 2 + world.rng.below(3);
        for k in 0..n {
            let x = tx as f32 * TILE as f32 + 4.0 + world.rng.f32_sym() * 8.0;
            let y = ty as f32 * TILE as f32 + 4.0 + world.rng.f32_sym() * 8.0;
            ops::spawn_ent(world, Kind::Wolf, x, y, 0, 0, A_WANDER, k as u16 + 1);
        }
        packs += 1;
    }
    // Farm animals around each capital.
    for &(_, cx, cy) in caps {
        let anchor = |world: &mut World, cx: i32, cy: i32, r_min: f32, r_max: f32| -> (f32, f32) {
            for _ in 0..40 {
                let ang = world.rng.f32() * std::f32::consts::TAU;
                let rad = r_min + world.rng.f32() * (r_max - r_min);
                let tx = cx + (ang.cos() * rad).round() as i32;
                let ty = cy + (ang.sin() * rad).round() as i32;
                if let Some(i) = world.idx(tx, ty) {
                    if !BIOMES[world.biome[i] as usize].blocks() && world.struct_k[i] == 0 {
                        return (tx as f32 * TILE as f32 + 4.0, ty as f32 * TILE as f32 + 4.0);
                    }
                }
            }
            (cx as f32 * TILE as f32, cy as f32 * TILE as f32)
        };
        for k in 0..3 {
            let (x, y) = anchor(world, cx, cy, 14.0, 22.0);
            ops::spawn_ent(world, Kind::Sheep, x, y, 0, 0, A_GRAZE, k as u16 + 1);
        }
        for k in 0..2 {
            let (x, y) = anchor(world, cx, cy, 14.0, 22.0);
            ops::spawn_ent(world, Kind::Cow, x, y, 0, 0, A_GRAZE, k as u16 + 1);
        }
        for k in 0..2 {
            let (x, y) = anchor(world, cx, cy, 10.0, 18.0);
            ops::spawn_ent(world, Kind::Horse, x, y, 0, 0, A_WANDER, k as u16 + 1);
        }
        for k in 0..4 {
            let (x, y) = anchor(world, cx, cy, 3.0, 9.0);
            ops::spawn_ent(world, Kind::Chicken, x, y, 0, 0, A_WANDER, k as u16 + 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk(n: usize) -> World {
        let params = WorldParams::generate(
            20261221,
            768,
            n,
            &[CtrlKind::Rules, CtrlKind::Neuro, CtrlKind::Llm],
        );
        generate(&params)
    }

    #[test]
    fn generation_is_deterministic() {
        let a = mk(4);
        let b = mk(4);
        assert_eq!(a.biome, b.biome);
        assert_eq!(a.struct_k, b.struct_k);
        assert_eq!(a.decor, b.decor);
        assert_eq!(a.cities.len(), b.cities.len());
        for (ca, cb) in a.cities.iter().zip(b.cities.iter()) {
            assert_eq!(ca.cx, cb.cx);
            assert_eq!(ca.cy, cb.cy);
            assert_eq!(ca.wall.len(), cb.wall.len());
        }
    }

    #[test]
    fn capitals_land_and_walled() {
        let w = mk(6);
        assert_eq!(w.cities.len(), 6);
        for c in &w.cities {
            let b = w.biome_at(c.cx, c.cy).unwrap();
            assert!(!b.is_water(), "capital in water");
            assert!(c.wall.len() >= 12, "walls too few: {}", c.wall.len());
            assert!(c.buildings.iter().any(|b| b.kind == BldgKind::Keep));
            assert!(c.farms.len() >= 8);
        }
    }

    #[test]
    fn garrisons_and_wildlife_exist() {
        let w = mk(3);
        assert_eq!(w.armies.len(), 3);
        let deer = w
            .ents
            .slots
            .iter()
            .filter(|e| e.alive && e.kind == Kind::Deer)
            .count();
        let wolves = w
            .ents
            .slots
            .iter()
            .filter(|e| e.alive && e.kind == Kind::Wolf)
            .count();
        assert!(deer >= 20, "deer={deer}");
        assert!(wolves >= 4, "wolves={wolves}");
    }

    #[test]
    fn different_seeds_differ() {
        let pa = WorldParams::generate(1, 768, 3, &[CtrlKind::Rules]);
        let pb = WorldParams::generate(2, 768, 3, &[CtrlKind::Rules]);
        let wa = generate(&pa);
        let wb = generate(&pb);
        assert_ne!(wa.biome, wb.biome);
    }
}
