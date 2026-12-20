//! Rendering data: terrain chunk baking, minimap, the per-frame sprite draw
//! list, hit selection and the panel JSON digests. Pixels only — the browser
//! turns them into canvases.

use crate::art::{animal_frame_name, nation_slot, unit_frame_name, ArtTable};
use crate::consts::*;
use crate::json::J;
use crate::rng::hash01;
use crate::world::*;

pub const CHUNK_PX: u32 = CHUNK * TILE as u32; // 256

// ------------------------------------------------------------ terrain ------

fn lerp(a: Rgb, b: Rgb, t: f32) -> Rgb {
    [
        (a[0] as f32 + (b[0] as f32 - a[0] as f32) * t) as u8,
        (a[1] as f32 + (b[1] as f32 - a[1] as f32) * t) as u8,
        (a[2] as f32 + (b[2] as f32 - a[2] as f32) * t) as u8,
    ]
}

fn biome_base(b: Biome, r: f32) -> Rgb {
    match b {
        Biome::Deep => lerp(OCEAN[0], OCEAN[1], r),
        Biome::Shelf => lerp(OCEAN[2], OCEAN[3], r),
        Biome::Fresh => lerp(FRESH_WATER[0], FRESH_WATER[1], r * 0.7),
        Biome::Beach => lerp(SAND[0], SAND[1], r),
        Biome::Grass => lerp(GRASS[1], GRASS[0], r),
        Biome::Forest => lerp(FOREST[1], FOREST[0], r),
        Biome::Savanna => lerp(SAVANNA, SAND[2], r * 0.7),
        Biome::Marsh => lerp(WETLAND, FOREST[1], r * 0.5),
        Biome::Desert => lerp(SAND[2], SAND[3], r),
        Biome::Rock => lerp(ROCK[1], ROCK[0], r),
        Biome::Mountain => lerp(ROCK[2], ROCK[3], r),
        Biome::Snow => lerp(SNOW[0], SNOW[1], r),
    }
}

fn farm_color(season: u32, r: f32) -> Rgb {
    match season {
        0 => lerp([120, 145, 78], [148, 169, 91], r), // spring green
        1 => lerp([116, 145, 78], [88, 124, 67], r),  // summer deep
        2 => lerp([201, 160, 84], [232, 170, 74], r), // autumn gold
        _ => lerp([183, 193, 192], [155, 164, 140], r), // winter pale
    }
}

/// Bake one 32×32-tile chunk (256×256 RGBA) at `mode` 0 terrain / 1 political.
pub fn chunk_pixels(world: &World, art: &ArtTable, ccx: u32, ccy: u32, mode: u8, out: &mut [u8]) {
    debug_assert_eq!(out.len(), (CHUNK_PX * CHUNK_PX * 4) as usize);
    let _n = world.size;
    let base_t = (ccx * CHUNK) as i32;
    let base_u = (ccy * CHUNK) as i32;
    let season = season_of_day(world.day);
    // Pass 1: flat ground.
    for ty in 0..CHUNK as i32 {
        for tx in 0..CHUNK as i32 {
            let wtx = base_t + tx;
            let wty = base_u + ty;
            let Some(i) = world.idx(wtx, wty) else {
                continue;
            };
            let r = hash01(wtx, wty, world.params.seed ^ 0x71aa);
            let b = BIOMES[world.biome[i] as usize];
            let mut col = match world.struct_k[i] {
                1 => lerp(ROAD, ROAD_EDGE, r),      // road
                2 => lerp(BRIDGE, [96, 74, 50], r), // bridge
                3 => farm_color(season, r),         // farm plot
                _ => biome_base(b, r),
            };
            // Surf line: water tile touching land shows a light edge.
            if b.is_water() {
                let land = |x: i32, y: i32| {
                    world
                        .biome_at(x, y)
                        .map(|bb| !bb.is_water())
                        .unwrap_or(false)
                };
                if land(wtx + 1, wty)
                    || land(wtx - 1, wty)
                    || land(wtx, wty + 1)
                    || land(wtx, wty - 1)
                {
                    col = lerp(col, OCEAN_SURF, 0.55);
                }
            }
            // Political tint over owned ground (before structures).
            if mode == 1 && world.owner[i] != OWNER_NONE && world.owner[i] < 12 {
                let c = banner_rgb(
                    world
                        .nations
                        .iter()
                        .find(|n| n.id == world.owner[i])
                        .map(|n| n.banner)
                        .unwrap_or(41),
                );
                col = lerp(col, c, 0.34);
            }
            for py in 0..TILE {
                for px in 0..TILE {
                    let o = (((ty * TILE + py) * CHUNK_PX as i32) + (tx * TILE + px)) as usize * 4;
                    out[o] = col[0];
                    out[o + 1] = col[1];
                    out[o + 2] = col[2];
                    out[o + 3] = 255;
                }
            }
        }
    }
    // Pass 2: stamps (walls, buildings, trees) sorted by base y.
    let mut stamps: Vec<(i32, i32, u32)> = Vec::new(); // (world_px_x_at_anchor, anchor_y, frame)
    for ty in 0..CHUNK as i32 {
        for tx in 0..CHUNK as i32 {
            let wtx = base_t + tx;
            let wty = base_u + ty;
            let Some(i) = world.idx(wtx, wty) else {
                continue;
            };
            let ax = wtx as i32 * TILE + 4;
            let ay = wty as i32 * TILE + TILE - 1; // ground line at tile bottom
            let anchor = (ax, ay + 1);
            let owner = world.owner[i];
            match world.struct_k[i] {
                10 | 11 => {
                    let name = if world.struct_k[i] == 10 {
                        "wall_stone"
                    } else {
                        "wall_palisade"
                    };
                    if let Some(f) = art.frame_id(name) {
                        stamps.push((anchor.0, anchor.1, f));
                    }
                }
                12 => {
                    if let Some(f) = art.frame_id("wall_gate") {
                        stamps.push((anchor.0, anchor.1, f));
                    }
                }
                13 => {
                    if let Some(f) = art.frame_id("wall_tower") {
                        stamps.push((anchor.0, anchor.1, f));
                    }
                }
                14 => {
                    if let Some(f) = art.frame_id("wall_breach") {
                        stamps.push((anchor.0, anchor.1, f));
                    }
                }
                20 => {
                    // Only the top-left tile of a building stamps it.
                    let city_id = world.struct_i[i] / 64;
                    let bi = (world.struct_i[i] % 64) as usize;
                    if let Some(city) = world.city(city_id) {
                        if let Some(b) = city.buildings.get(bi) {
                            if b.tx == wtx && b.ty == wty {
                                let name = building_sprite_name(world, city, b);
                                if let Some(f) = art.frame_id(&name) {
                                    // Ground anchor at footprint bottom-centre.
                                    stamps.push((
                                        (b.tx + b.fw as i32 / 2) * TILE + 4,
                                        (b.ty + b.fh as i32) * TILE,
                                        f,
                                    ));
                                }
                            }
                        }
                    }
                }
                _ => {
                    if world.struct_k[i] == 0 && owner != OWNER_NONE {
                        // fallthrough decor below
                    }
                    let d = world.decor[i];
                    if world.struct_k[i] == 0 && d != 0 {
                        let name = match d {
                            1 => "tree_pine",
                            2 => "tree_oak",
                            3 => "shrub",
                            4 => "rock",
                            5 => "flowers",
                            6 => "reeds",
                            _ => "shrub",
                        };
                        // Trees stand at a jittered spot inside the tile.
                        let jx = ax as i32
                            + ((hash01(wtx, wty, world.params.seed ^ 0x7ee5) * 6.0) as i32)
                            - 3;
                        let jy = ay as i32
                            - ((hash01(wtx, wty, world.params.seed ^ 0x7ee6) * 3.0) as i32);
                        if let Some(f) = art.frame_id(name) {
                            stamps.push((jx, jy, f));
                        }
                    }
                }
            }
        }
    }
    stamps.sort_by_key(|(x, y, _)| (*y, *x));
    for (x, y, f) in stamps {
        art.paint(f, x, y, out, CHUNK_PX as i32, CHUNK_PX as i32);
    }
}

fn building_sprite_name(world: &World, _city: &City, b: &Bldg) -> String {
    let _ = world;
    match b.kind {
        BldgKind::Keep => match b.fw {
            6 => "bldg_keep_l3".into(),
            5 => "bldg_keep_l2".into(),
            _ => "bldg_keep_l1".into(),
        },
        BldgKind::House => {
            let roof = world
                .nations
                .iter()
                .find(|n| n.id == _city.nation)
                .map(|n| n.roof.as_str())
                .unwrap_or("slate");
            format!("bldg_house_{roof}")
        }
        BldgKind::Temple => "bldg_temple".into(),
        BldgKind::Well => "bldg_well".into(),
        BldgKind::Market => "bldg_market".into(),
        BldgKind::Granary => "bldg_granary".into(),
        BldgKind::Barn => "bldg_barn".into(),
        BldgKind::Stable => "bldg_stable".into(),
        BldgKind::Windmill => "bldg_windmill".into(),
    }
}

// ------------------------------------------------------------- minimap -----

pub fn minimap_pixels(world: &World, mode: u8, out: &mut Vec<u8>) -> (u32, u32) {
    let side = ((world.size + 3) / 4) as u32; // 1 px per 4 tiles
    out.clear();
    out.resize((side * side * 4) as usize, 0);
    for py in 0..side {
        for px in 0..side {
            let mut col = OCEAN[1];
            let mut best_owner = OWNER_NONE;
            for dy in 0..4 {
                for dx in 0..4 {
                    let tx = px as i32 * 4 + dx as i32;
                    let ty = py as i32 * 4 + dy as i32;
                    let Some(i) = world.idx(tx, ty) else { continue };
                    let b = BIOMES[world.biome[i] as usize];
                    if !b.is_water() {
                        col = match b {
                            Biome::Beach => SAND[0],
                            Biome::Grass => GRASS[1],
                            Biome::Forest => FOREST[1],
                            Biome::Savanna => SAVANNA,
                            Biome::Marsh => WETLAND,
                            Biome::Desert => SAND[2],
                            Biome::Rock => ROCK[1],
                            Biome::Mountain => ROCK[2],
                            Biome::Snow => SNOW[0],
                            _ => GRASS[1],
                        };
                    }
                    if world.owner[i] != OWNER_NONE {
                        best_owner = world.owner[i];
                    }
                }
            }
            if mode == 1 && best_owner != OWNER_NONE {
                if let Some(n) = world.nations.iter().find(|n| n.id == best_owner) {
                    col = banner_rgb(n.banner);
                }
            }
            let o = (py * side + px) as usize * 4;
            out[o] = col[0];
            out[o + 1] = col[1];
            out[o + 2] = col[2];
            out[o + 3] = 255;
        }
    }
    (side, side)
}

// -------------------------------------------------------------- frame ------

pub struct View {
    pub x: f32,
    pub y: f32,
    pub zoom: u8, // 1, 2, 4
    pub w: u32,
    pub h: u32,
}

fn push_sprite(out: &mut Vec<i32>, frame: u32, x: i32, y: i32, flip: bool) {
    out.push(1);
    out.push((frame & 0xFFFF) as i32 | if flip { 0x10000 } else { 0 });
    out.push(x);
    out.push(y);
}

/// Build the per-frame draw list in view coordinates. Record: [op, a, b, c].
pub fn frame(world: &World, art: &ArtTable, view: &View, out: &mut Vec<i32>) {
    out.clear();
    let n_real = world
        .nations
        .iter()
        .filter(|n| !world.is_rebel(n.id))
        .count() as u8;
    let z = view.zoom as i32;
    let to_view = |wx: f32, wy: f32| -> (i32, i32) {
        (
            ((wx - view.x) * z as f32) as i32,
            ((wy - view.y) * z as f32) as i32,
        )
    };
    let in_view = |x: i32, y: i32| -> bool {
        x > -64 && y > -80 && x < (view.w as i32) * z + 64 && y < (view.h as i32) * z + 80
    };
    let vw = (view.w as f32) * z as f32 / 1.0 + 80.0;
    let vh = (view.h as f32) * z as f32 / 1.0 + 80.0;

    // --- decals (blood, scorch) under everything --------------------------
    let d_ids: Vec<Decal> = world
        .decals
        .iter()
        .filter(|d| {
            d.x > view.x - 40.0 && d.x < view.x + vw && d.y > view.y - 40.0 && d.y < view.y + vh
        })
        .cloned()
        .collect();
    for d in d_ids {
        let name = match d.kind {
            DecalKind::CorpseUnit => "corpse_unit",
            DecalKind::CorpseAnimal => "corpse_animal",
            DecalKind::Blood => {
                if d.variant == 0 {
                    "blood0"
                } else {
                    "blood1"
                }
            }
            DecalKind::Scorch => "scorch",
            DecalKind::Rubble => "scorch",
        };
        if let Some(f) = art.frame_id(name) {
            let (vx, vy) = to_view(d.x, d.y);
            if in_view(vx, vy) {
                push_sprite(out, f, vx, vy, false);
            }
        }
    }

    // --- creatures ---------------------------------------------------------
    for i in 0..world.ents.slots.len() {
        let s = &world.ents.slots[i];
        if !s.alive {
            continue;
        }
        if s.x < view.x - 40.0 || s.x > view.x + vw || s.y < view.y - 40.0 || s.y > view.y + vh {
            continue;
        }
        let (vx, vy) = to_view(s.x, s.y);
        let frame_name = if s.is_unit() {
            let slot = nation_slot(side_of_render(world, s), n_real);
            let f = if s.state == U_ENGAGE && s.anim == 4 {
                4
            } else {
                s.anim & 3
            };
            unit_frame_name(slot, s.kind, f)
        } else {
            animal_frame_name(s.kind, s.anim.min(if s.kind == Kind::Bird { 1 } else { 3 }))
        };
        if let Some(fid) = art.frame_id(&frame_name) {
            push_sprite(out, fid, vx, vy, s.dir < 0);
        }
    }

    // --- villagers (synthetic street life, deterministic) ------------------
    for c in &world.cities {
        if c.pop < 60 || c.siege.is_some() {
            continue;
        }
        let (px, py) = world.plaza_of(c);
        if px < view.x - 40.0 || px > view.x + vw || py < view.y - 40.0 || py > view.y + vh {
            continue;
        }
        let n_v = ((c.pop / 90) as u32).min(4);
        for k in 0..n_v {
            let h = hash01(c.id as i32, k as i32, world.params.seed ^ 0x51f1);
            let drift = (world.tick_total / 48) as i32;
            let ang = (h * std::f32::consts::TAU + drift as f32 * 0.13) % std::f32::consts::TAU;
            let rad = 10.0 + ((h * 91.0) % 1.0) * (c.ring_r as f32 - 4.0).max(1.0) * 6.0;
            let wx = px + ang.cos() * rad;
            let wy = py + ang.sin() * rad;
            if !world.walkable((wx / TILE as f32) as i32, (wy / TILE as f32) as i32) {
                continue;
            }
            let (vx, vy) = to_view(wx, wy);
            if !in_view(vx, vy) {
                continue;
            }
            let female = (h * 7.0) as i32 % 2 == 0;
            let walk = ((world.tick_total / 12 + k as u64) % 4) as u8;
            let name = if female {
                format!("vill_f_{walk}")
            } else {
                format!("vill_m_{walk}")
            };
            if let Some(f) = art.frame_id(&name) {
                push_sprite(out, f, vx, vy, (h * 3.0) as i32 % 2 == 0);
            }
        }
    }

    // --- projectiles -------------------------------------------------------
    for p in &world.projectiles {
        let t = p.t.min(1.0);
        let x = p.src.0 + (p.dst.0 - p.src.0) * t;
        let y = p.src.1 + (p.dst.1 - p.src.1) * t - p.arc * (4.0 * t * (1.0 - t)); // arc up
        if x < view.x - 20.0 || x > view.x + vw || y < view.y - 20.0 || y > view.y + vh {
            continue;
        }
        let (vx, vy) = to_view(x, y);
        let name = match p.kind {
            ProjKind::Arrow => "arrow",
            ProjKind::Bolt => "arrow",
            ProjKind::Rock => "rock_shot",
        };
        if let Some(f) = art.frame_id(name) {
            push_sprite(out, f, vx, vy, p.dst.0 < p.src.0);
        }
    }

    // --- army banners + campfires -----------------------------------------
    for a in &world.armies {
        if a.id == 0 || a.ents.is_empty() {
            continue;
        }
        if a.x < view.x - 60.0 || a.x > view.x + vw || a.y < view.y - 60.0 || a.y > view.y + vh {
            continue;
        }
        let (vx, vy) = to_view(a.x, a.y);
        let slot = nation_slot(a.nation, n_real);
        if let Some(f) = art.frame_id(&format!("banner_{slot}")) {
            push_sprite(out, f, vx, vy + 2, false);
        }
        if a.camping && night_phase(world) > 0.35 {
            let f = art
                .frame_id(&format!("campfire{}", (world.tick_total / 20) % 3))
                .or_else(|| art.frame_id("campfire0"));
            if let Some(f) = f {
                let (fx, fy) = to_view(a.x + 14.0, a.y + 6.0);
                if in_view(fx, fy) {
                    push_sprite(out, f, fx, fy, false);
                }
            }
        }
    }

    // --- city labels (op 2) -------------------------------------------------
    for c in &world.cities {
        let lx = c.cx as f32 * TILE as f32 + 4.0;
        let ly = (c.cy - c.ring_r as i32 - 1) as f32 * TILE as f32;
        if lx < view.x - 60.0 || lx > view.x + vw || ly < view.y - 60.0 || ly > view.y + vh {
            continue;
        }
        let (vx, vy) = to_view(lx, ly);
        out.push(2);
        out.push(c.id as i32);
        out.push(vx);
        out.push(vy);
    }
}

fn side_of_render(world: &World, e: &Ent) -> u8 {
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

pub fn night_phase(world: &World) -> f32 {
    crate::movement::night_factor(world)
}

// -------------------------------------------------------------- select -----

pub fn select(world: &World, x: f32, y: f32) -> J {
    // Nearest creature within 12 px.
    let mut best_ent: Option<(f32, u32)> = None;
    for i in 0..world.ents.slots.len() {
        let s = &world.ents.slots[i];
        if !s.alive {
            continue;
        }
        let d = ((s.x - x) * (s.x - x) + (s.y - y) * (s.y - y)).sqrt();
        if d < 14.0 && best_ent.map(|(bd, _)| d < bd).unwrap_or(true) {
            best_ent = Some((d, ((s.gen as u32) << 20) | i as u32));
        }
    }
    if let Some((_, id)) = best_ent {
        let Some(e) = world.ents.get(id) else {
            unreachable!()
        };
        return J::obj(vec![
            ("type", J::str("ent")),
            ("id", J::int(id as i64)),
            ("kind", J::int(e.kind as u8 as i64)),
            ("kind_name", J::str(KIND_NAMES[e.kind as usize])),
            ("hp", J::int(e.hp)),
            ("morale", J::int(e.morale)),
            ("army", J::int(e.army as i64)),
            (
                "army_name",
                J::str(
                    world
                        .army(e.army)
                        .map(|a| a.name.clone())
                        .unwrap_or_default(),
                ),
            ),
        ]);
    }
    // Army banner?
    let mut best_army: Option<(f32, ArmyId)> = None;
    for a in &world.armies {
        if a.id == 0 || a.ents.is_empty() {
            continue;
        }
        let d = ((a.x - x) * (a.x - x) + (a.y - y) * (a.y - y)).sqrt();
        if d < 22.0 && best_army.map(|(bd, _)| d < bd).unwrap_or(true) {
            best_army = Some((d, a.id));
        }
    }
    if let Some((_, aid)) = best_army {
        return army_json(world, aid);
    }
    // City ring?
    for c in &world.cities {
        if c.inside_ring((x / TILE as f32) as i32, (y / TILE as f32) as i32) {
            return city_json(world, c.id);
        }
    }
    J::obj(vec![("type", J::str("none"))])
}

// --------------------------------------------------------------- panels ----

pub fn city_json(world: &World, id: CityId) -> J {
    let Some(c) = world.city(id) else {
        return J::obj(vec![("type", J::str("none"))]);
    };
    let nation = world
        .nations
        .iter()
        .find(|n| n.id == c.nation)
        .map(|n| n.name.clone())
        .unwrap_or_else(|| "叛军".into());
    let garrison = world
        .ents
        .slots
        .iter()
        .filter(|s| s.alive && s.home == c.id && s.is_unit())
        .count();
    let prod: Vec<J> = c
        .prod
        .iter()
        .map(|it| {
            J::obj(vec![
                ("kind_name", J::str(KIND_NAMES[it.kind as usize])),
                ("remaining", J::int(it.remaining)),
                ("total", J::int(it.total)),
            ])
        })
        .collect();
    let mut fields = vec![
        ("type", J::str("city")),
        ("id", J::int(c.id)),
        ("name", J::str(c.name.clone())),
        ("nation", J::str(nation)),
        ("nation_id", J::int(c.nation)),
        ("pop", J::int(c.pop)),
        ("food_days", J::num((c.food * 10.0).round() / 10.0)),
        ("loyalty", J::int(c.loyalty)),
        ("tax", J::int(c.tax)),
        (
            "walls",
            J::num((c.wall_hp_frac() * 1000.0).round() / 1000.0),
        ),
        ("breaches", J::int(c.breaches() as i64)),
        ("garrison", J::int(garrison as i64)),
        ("farms", J::int(c.farms.len() as i64)),
        ("sieged", J::Bool(c.siege.is_some())),
        ("level", J::int(c.level)),
        (
            "capital",
            J::Bool(world.nations.iter().any(|n| n.alive && n.capital == c.id)),
        ),
    ];
    if !prod.is_empty() {
        fields.push(("prod", J::arr(prod)));
    }
    if let Some(s) = &c.siege {
        fields.push(("siege_since", J::int(world.day.saturating_sub(s.since_day))));
    }
    J::obj(fields)
}

pub fn army_json(world: &World, id: ArmyId) -> J {
    let Some(a) = world.army(id) else {
        return J::obj(vec![("type", J::str("none"))]);
    };
    let nation = world
        .nations
        .iter()
        .find(|n| n.id == a.nation)
        .map(|n| n.name.clone())
        .unwrap_or_else(|| "叛军".into());
    let mut mix: Vec<J> = Vec::new();
    for k in KINDS.iter().take(7) {
        let n = a.count(world, *k);
        if n > 0 {
            mix.push(J::obj(vec![
                ("name", J::str(KIND_NAMES[*k as usize])),
                ("n", J::int(n as i64)),
            ]));
        }
    }
    let hp: i64 = a
        .ents
        .iter()
        .filter_map(|&e| world.ents.get(e).map(|e| e.hp as i64))
        .sum();
    let obj_zh: String = match a.objective {
        Objective::Hold => "驻守待命".to_string(),
        Objective::MoveTo(..) => "行军".to_string(),
        Objective::AttackCity(c) => format!(
            "围攻{}",
            world.city(c).map(|c| c.name.clone()).unwrap_or_default()
        ),
        Objective::Raid(c) => format!(
            "袭扰{}",
            world.city(c).map(|c| c.name.clone()).unwrap_or_default()
        ),
        Objective::Garrison(c) => format!(
            "进驻{}",
            world.city(c).map(|c| c.name.clone()).unwrap_or_default()
        ),
        Objective::Merge(o) => format!(
            "与{}会合",
            world.army(o).map(|x| x.name.clone()).unwrap_or_default()
        ),
        Objective::FoundCity(..) => "寻找新城址".to_string(),
    };
    J::obj(vec![
        ("type", J::str("army")),
        ("id", J::int(a.id)),
        ("name", J::str(a.name.clone())),
        ("nation", J::str(nation)),
        ("nation_id", J::int(a.nation)),
        ("size", J::int(a.ents.len() as i64)),
        ("hp", J::int(hp)),
        ("rations", J::num((a.rations * 10.0).round() / 10.0)),
        ("task", J::str(obj_zh)),
        ("camping", J::Bool(a.camping)),
        (
            "stance",
            J::str(match a.stance {
                0 => "防守",
                2 => "激进",
                _ => "均衡",
            }),
        ),
        ("mix", J::arr(mix)),
    ])
}

pub fn nation_json(world: &World, id: NationId) -> J {
    let Some(n) = world.nations.iter().find(|n| n.id == id) else {
        return J::obj(vec![("type", J::str("none"))]);
    };
    let cities: Vec<J> = world
        .cities
        .iter()
        .filter(|c| c.nation == id)
        .map(|c| {
            J::obj(vec![
                ("id", J::int(c.id)),
                ("name", J::str(c.name.clone())),
                ("pop", J::int(c.pop)),
                ("loyalty", J::int(c.loyalty)),
            ])
        })
        .collect();
    let armies: Vec<J> = world
        .armies
        .iter()
        .filter(|a| a.id != 0 && a.nation == id && !a.ents.is_empty())
        .map(|a| {
            J::obj(vec![
                ("id", J::int(a.id)),
                ("name", J::str(a.name.clone())),
                ("size", J::int(a.ents.len() as i64)),
            ])
        })
        .collect();
    let mut relations: Vec<J> = Vec::new();
    for o in &world.nations {
        if o.id == id || !o.alive || world.is_rebel(o.id) {
            continue;
        }
        let rel = match world.diplo.rel(id, o.id) {
            REL_WAR => "战争",
            REL_ALLY => "同盟",
            _ => "和平",
        };
        relations.push(J::obj(vec![
            ("name", J::str(o.name.clone())),
            ("rel", J::str(rel)),
            ("war_days", J::int(world.diplo.war_days_of(id, o.id))),
        ]));
    }
    let ctrl_zh = match n.ctrl {
        CtrlKind::Rules => "本地规则",
        CtrlKind::Neuro => "自进化神经网络",
        CtrlKind::Llm => "LLM",
    };
    let mut fields = vec![
        ("type", J::str("nation")),
        ("id", J::int(n.id)),
        ("name", J::str(n.name.clone())),
        ("alive", J::Bool(n.alive)),
        ("gold", J::num((n.gold * 10.0).round() / 10.0)),
        ("ctrl", J::str(ctrl_zh)),
        ("ctrl_kind", J::int(n.ctrl as u8)),
        ("cities", J::arr(cities)),
        ("armies", J::arr(armies)),
        ("relations", J::arr(relations)),
    ];
    // Neuro details.
    if let Some(idx) = world.nations.iter().position(|x| x.id == id) {
        if let Some(Some(st)) = world.brains.get(idx).map(|b| b.as_ref()) {
            fields.push((
                "brain",
                J::obj(vec![
                    ("generation", J::int(st.generation as i64)),
                    ("sigma", J::num((st.sigma * 1000.0).round() / 1000.0)),
                    ("accepts", J::int(st.accepts as i64)),
                    ("rejects", J::int(st.rejects as i64)),
                    (
                        "last_fitness",
                        J::num((st.last_fitness * 1000.0).round() / 1000.0),
                    ),
                    (
                        "best_fitness",
                        J::num((st.best_fitness * 1000.0).round() / 1000.0),
                    ),
                    ("evaluating", J::Bool(st.fielded)),
                    (
                        "history",
                        J::arr(st.history.iter().map(|h| J::num(*h)).collect()),
                    ),
                ]),
            ));
        }
    }
    // LLM details.
    if n.ctrl == CtrlKind::Llm {
        let log: Vec<J> = n
            .llm
            .log
            .iter()
            .rev()
            .take(12)
            .map(|(d, note, ok)| {
                J::obj(vec![
                    ("day", J::int(*d)),
                    ("note", J::str(note.clone())),
                    ("ok", J::Bool(*ok)),
                ])
            })
            .collect();
        fields.push((
            "llm",
            J::obj(vec![
                ("mode", J::int(n.llm.mode)),
                ("url", J::str(n.llm.url.clone())),
                ("model", J::str(n.llm.model.clone())),
                ("temperature", J::num(n.llm.temperature)),
                ("calls_per_day", J::int(n.llm.calls_per_day)),
                ("timeout", J::int(n.llm.timeout_secs)),
                ("sent", J::int(n.llm.sent)),
                ("ok", J::int(n.llm.ok)),
                ("errors", J::int(n.llm.errors)),
                ("latency_ms", J::int(n.llm.last_latency_ms)),
                ("pending", J::Bool(n.llm.pending_since_day != 0)),
                ("last_error", J::str(n.llm.last_error.clone())),
                ("log", J::arr(log)),
            ]),
        ));
    }
    J::obj(fields)
}

pub fn world_json(world: &World) -> J {
    let nations: Vec<J> = world
        .nations
        .iter()
        .filter(|n| !world.is_rebel(n.id))
        .map(|n| {
            J::obj(vec![
                ("id", J::int(n.id)),
                ("name", J::str(n.name.clone())),
                ("banner", J::int(n.banner)),
                ("roof", J::str(n.roof.clone())),
                ("ctrl", J::int(n.ctrl as u8)),
                ("alive", J::Bool(n.alive)),
                ("gold", J::num((n.gold * 10.0).round() / 10.0)),
            ])
        })
        .collect();
    let cities: Vec<J> = world
        .cities
        .iter()
        .map(|c| {
            J::obj(vec![
                ("id", J::int(c.id)),
                ("nation", J::int(c.nation)),
                ("name", J::str(c.name.clone())),
                ("cx", J::int(c.cx)),
                ("cy", J::int(c.cy)),
                ("ring_r", J::int(c.ring_r)),
            ])
        })
        .collect();
    let armies: Vec<J> = world
        .armies
        .iter()
        .filter(|a| a.id != 0 && !a.ents.is_empty())
        .map(|a| {
            J::obj(vec![
                ("id", J::int(a.id)),
                ("nation", J::int(a.nation)),
                ("name", J::str(a.name.clone())),
                ("x", J::int(a.x as i64)),
                ("y", J::int(a.y as i64)),
                ("size", J::int(a.ents.len() as i64)),
            ])
        })
        .collect();
    J::obj(vec![
        ("version", J::int(crate::VERSION)),
        ("seed", J::int(world.params.seed as i64)),
        ("size", J::int(world.size as i64)),
        ("name", J::str(world.params.name.clone())),
        ("day", J::int(world.day)),
        (
            "season",
            J::str(SEASON_NAMES[season_of_day(world.day) as usize]),
        ),
        ("tick_in_day", J::int(world.tick_in_day)),
        ("nations", J::arr(nations)),
        ("cities", J::arr(cities)),
        ("armies", J::arr(armies)),
    ])
}

pub fn stats_json(world: &World) -> J {
    let mut units = 0usize;
    let mut animals = 0usize;
    for s in world.ents.slots.iter() {
        if !s.alive {
            continue;
        }
        if s.is_unit() {
            units += 1;
        } else {
            animals += 1;
        }
    }
    J::obj(vec![
        ("day", J::int(world.day)),
        ("tick", J::int(world.tick_total as i64)),
        ("tick_in_day", J::int(world.tick_in_day)),
        ("units", J::int(units as i64)),
        ("animals", J::int(animals as i64)),
        ("projectiles", J::int(world.projectiles.len() as i64)),
        ("decals", J::int(world.decals.len() as i64)),
        ("cities", J::int(world.cities.len() as i64)),
        (
            "armies",
            J::int(
                world
                    .armies
                    .iter()
                    .filter(|a| a.id != 0 && !a.ents.is_empty())
                    .count() as i64,
            ),
        ),
    ])
}
