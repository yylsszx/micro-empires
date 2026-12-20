//! Versioned binary saves plus the state fingerprint used by determinism
//! tests. Format: header, then length-prefixed sections; every read is
//! bounds-checked and a bad file fails with an error, never a panic.

use crate::brain::Brain;
use crate::consts::*;
use crate::world::*;

const MAGIC: &[u8; 4] = b"MEMP";

struct Wtr {
    b: Vec<u8>,
}
impl Wtr {
    fn new() -> Wtr {
        Wtr {
            b: Vec::with_capacity(1 << 20),
        }
    }
    fn u8(&mut self, v: u8) {
        self.b.push(v);
    }
    fn u16(&mut self, v: u16) {
        self.b.extend_from_slice(&v.to_le_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.b.extend_from_slice(&v.to_le_bytes());
    }
    fn i32(&mut self, v: i32) {
        self.b.extend_from_slice(&v.to_le_bytes());
    }
    fn f32(&mut self, v: f32) {
        self.b.extend_from_slice(&v.to_le_bytes());
    }
    fn u64(&mut self, v: u64) {
        self.b.extend_from_slice(&v.to_le_bytes());
    }
    fn raw(&mut self, v: &[u8]) {
        self.u32(v.len() as u32);
        self.b.extend_from_slice(v);
    }
    fn s(&mut self, v: &str) {
        self.raw(v.as_bytes());
    }
}

struct Rdr<'a> {
    b: &'a [u8],
    p: usize,
}
impl<'a> Rdr<'a> {
    fn new(b: &'a [u8]) -> Rdr<'a> {
        Rdr { b, p: 0 }
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        if self.p + n > self.b.len() {
            return Err(format!(
                "save truncated at {} (need {} of {})",
                self.p,
                n,
                self.b.len()
            ));
        }
        let s = &self.b[self.p..self.p + n];
        self.p += n;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, String> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn i32(&mut self) -> Result<i32, String> {
        Ok(i32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn f32(&mut self) -> Result<f32, String> {
        Ok(f32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn u64(&mut self) -> Result<u64, String> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn raw(&mut self) -> Result<Vec<u8>, String> {
        let n = self.u32()? as usize;
        Ok(self.take(n)?.to_vec())
    }
    fn s(&mut self) -> Result<String, String> {
        let v = self.raw()?;
        String::from_utf8(v).map_err(|_| "bad utf8 in save".to_string())
    }
}

fn save_params(w: &mut Wtr, p: &WorldParams) {
    w.u64(p.seed);
    w.u32(p.size);
    w.s(&p.name);
    w.u32(p.nations.len() as u32);
    for n in &p.nations {
        w.s(&n.name);
        w.s(&n.roof);
        w.u8(n.banner);
        w.u8(n.ctrl as u8);
    }
}

fn load_params(r: &mut Rdr) -> Result<WorldParams, String> {
    let seed = r.u64()?;
    let size = r.u32()?;
    let name = r.s()?;
    let n = r.u32()? as usize;
    if n > MAX_NATIONS {
        return Err("nation count out of range".into());
    }
    let mut nations = Vec::with_capacity(n);
    for _ in 0..n {
        let name = r.s()?;
        let roof = r.s()?;
        let banner = r.u8()?;
        let ctrl = match r.u8()? {
            1 => CtrlKind::Neuro,
            2 => CtrlKind::Llm,
            _ => CtrlKind::Rules,
        };
        nations.push(NationSpec {
            name,
            roof,
            banner,
            ctrl,
        });
    }
    Ok(WorldParams {
        seed,
        size,
        name,
        nations,
    })
}

pub fn save(world: &World) -> Vec<u8> {
    let mut w = Wtr::new();
    w.b.extend_from_slice(MAGIC);
    w.u16(crate::VERSION as u16);
    save_params(&mut w, &world.params);
    // Time.
    w.u64(world.tick_total);
    w.u32(world.day);
    w.u32(world.tick_in_day);
    let mut w2 = Wtr {
        b: std::mem::take(&mut w.b),
    };
    for lane in world.rng.state() {
        w2.u64(lane);
    }
    // Grids.
    w2.raw(&world.biome);
    w2.raw(&world.owner);
    w2.raw(&world.struct_k);
    w2.raw(&u16s_to_bytes(&world.struct_i));
    w2.raw(&world.decor);
    w2.u32(world.path_epoch);
    w2.u8(world.rebel_slot);
    w2.u8(world.rebel_foe);
    // Nations.
    w2.u32(world.nations.len() as u32);
    for n in &world.nations {
        w2.u8(n.id);
        w2.s(&n.name);
        w2.s(&n.roof);
        w2.u8(n.banner);
        w2.u8(if n.alive { 1 } else { 0 });
        w2.u16(n.capital);
        w2.f32(n.gold);
        w2.u8(n.ctrl as u8);
        w2.u16(n.army_seq);
        w2.u32(n.dead_day);
        w2.u8(if n.festival_today { 1 } else { 0 });
        // llm cfg without the key
        w2.u8(n.llm.mode);
        w2.s(&n.llm.url);
        w2.s(&n.llm.model);
        w2.f32(n.llm.temperature);
        w2.u8(n.llm.calls_per_day);
        w2.u8(n.llm.timeout_secs);
        w2.u32(n.llm.sent);
        w2.u32(n.llm.ok);
        w2.u32(n.llm.errors);
        w2.u32(n.llm.last_latency_ms);
        w2.u32(n.llm.pending_since_day);
        w2.s(&n.llm.last_error);
        w2.u32(n.llm.log.len() as u32);
        for (d, note, ok) in &n.llm.log {
            w2.u32(*d);
            w2.s(note);
            w2.u8(if *ok { 1 } else { 0 });
        }
    }
    // Diplomacy.
    for a in 0..MAX_NATIONS {
        for b in 0..MAX_NATIONS {
            w2.u8(world.diplo.rel[a][b]);
        }
    }
    for a in 0..MAX_NATIONS {
        for b in 0..MAX_NATIONS {
            w2.u32(world.diplo.treaty_until[a][b]);
        }
    }
    for a in 0..MAX_NATIONS {
        for b in 0..MAX_NATIONS {
            w2.u32(world.diplo.war_days[a][b]);
        }
    }
    w2.u32(world.diplo.offers.len() as u32);
    for (f, t, d) in &world.diplo.offers {
        w2.u8(*f);
        w2.u8(*t);
        w2.u32(*d);
    }
    w2.u32(world.diplo.peace_offers.len() as u32);
    for (f, t, d) in &world.diplo.peace_offers {
        w2.u8(*f);
        w2.u8(*t);
        w2.u32(*d);
    }
    // Cities.
    w2.u32(world.cities.len() as u32);
    for c in &world.cities {
        w2.u16(c.id);
        w2.u8(c.nation);
        w2.u8(c.founder);
        w2.s(&c.name);
        w2.i32(c.cx);
        w2.i32(c.cy);
        w2.u8(c.ring_r);
        w2.u32(c.pop);
        w2.f32(c.food);
        w2.u8(c.loyalty);
        w2.u8(c.tax);
        w2.u32(c.founded_day);
        w2.u8(c.level);
        w2.u8(c.rebel_clock);
        w2.u8(c.wall.len() as u8);
        for s in &c.wall {
            w2.i32(s.tx);
            w2.i32(s.ty);
            w2.u8(s.kind as u8);
            w2.u8(s.orig as u8);
            w2.u16(s.hp);
            w2.u16(s.hp_max);
        }
        w2.u8(c.buildings.len().min(64) as u8);
        for b in c.buildings.iter().take(64) {
            w2.u8(b.kind as u8);
            w2.i32(b.tx);
            w2.i32(b.ty);
            w2.u8(b.fw);
            w2.u8(b.fh);
            w2.u8(b.variant);
        }
        w2.u16(c.farms.len() as u16);
        for (tx, ty) in &c.farms {
            w2.i32(*tx);
            w2.i32(*ty);
        }
        w2.u8(c.prod.len() as u8);
        for it in &c.prod {
            w2.u8(it.kind as u8);
            w2.u16(it.remaining);
            w2.u16(it.total);
        }
        // siege: tag first, then its payload — the reader reads in that order.
        let mut siege_extra = Wtr::new();
        let siege_tag = match &c.siege {
            None => 0u8,
            Some(s) => {
                siege_extra.u8(s.besieger);
                siege_extra.u32(s.since_day);
                siege_extra.u8(s.tower_cd);
                1u8
            }
        };
        w2.u8(siege_tag);
        w2.b.extend_from_slice(&siege_extra.b);
    }
    // Armies.
    w2.u32(world.armies.len() as u32);
    for a in &world.armies {
        w2.u16(a.id);
        w2.u8(a.nation);
        w2.s(&a.name);
        w2.u16(a.ents.len() as u16);
        for e in &a.ents {
            w2.u32(*e);
        }
        w2.u8(a.formation);
        w2.f32(a.x);
        w2.f32(a.y);
        w2.f32(a.dest.0);
        w2.f32(a.dest.1);
        w2.u16(a.path.len() as u16);
        for (x, y) in &a.path {
            w2.f32(*x);
            w2.f32(*y);
        }
        w2.u16(a.path_i as u16);
        // objective: code first, then arm payload — reader order.
        let mut obj_extra = Wtr::new();
        let obj_code: u8 = match a.objective {
            Objective::Hold => 0,
            Objective::MoveTo(x, y) => {
                obj_extra.f32(x);
                obj_extra.f32(y);
                1
            }
            Objective::AttackCity(c) => {
                obj_extra.u16(c);
                2
            }
            Objective::Raid(c) => {
                obj_extra.u16(c);
                3
            }
            Objective::Garrison(c) => {
                obj_extra.u16(c);
                4
            }
            Objective::Merge(o) => {
                obj_extra.u16(o);
                5
            }
            Objective::FoundCity(x, y) => {
                obj_extra.f32(x);
                obj_extra.f32(y);
                6
            }
        };
        w2.u8(obj_code);
        w2.b.extend_from_slice(&obj_extra.b);
        w2.u8(a.stance);
        w2.u8(if a.camping { 1 } else { 0 });
        w2.f32(a.rations);
        w2.u32(a.last_path_day);
    }
    // Entities.
    w2.u32(world.ents.slots.len() as u32);
    for s in &world.ents.slots {
        w2.u8(if s.alive { 1 } else { 0 });
        w2.u8(s.kind as u8);
        w2.u32(s.gen);
        w2.f32(s.x);
        w2.f32(s.y);
        w2.i16_(s.hp);
        w2.u8(s.morale);
        w2.i8(s.dir);
        w2.u8(s.anim);
        w2.u8(s.anim_t);
        w2.u8(s.cd);
        w2.u8(s.cd_max);
        w2.u32(s.target);
        w2.u16(s.army);
        w2.u16(s.home);
        w2.u8(s.state);
        w2.u16(s.slot);
        w2.u32(s.ttl);
        w2.u16(s.fear);
        w2.f32(s.wander_x);
        w2.f32(s.wander_y);
        w2.u16(s.wander_t);
    }
    w2.u32(world.ents.free.len() as u32);
    for f in &world.ents.free {
        w2.u32(*f);
    }
    // Projectiles.
    w2.u32(world.projectiles.len() as u32);
    for p in &world.projectiles {
        w2.u8(p.kind as u8);
        w2.f32(p.src.0);
        w2.f32(p.src.1);
        w2.f32(p.dst.0);
        w2.f32(p.dst.1);
        w2.f32(p.t);
        w2.f32(p.speed);
        w2.f32(p.arc);
        w2.i16_(p.dmg);
        w2.u8(p.from);
        w2.u32(p.target_ent);
        w2.u8(if p.target_wall.is_some() { 1 } else { 0 });
        if let Some((c, i)) = p.target_wall {
            w2.u16(c);
            w2.u32(i);
        }
    }
    // Decals.
    w2.u32(world.decals.len() as u32);
    for d in &world.decals {
        w2.u8(d.kind as u8);
        w2.f32(d.x);
        w2.f32(d.y);
        w2.u8(d.variant);
        w2.u64(d.born_tick);
        w2.u32(d.ttl);
    }
    // Brains.
    for st in &world.brains {
        match st {
            None => w2.u8(0),
            Some(st) => {
                w2.u8(1);
                w2.raw(&bytemap(&st.incumbent.w));
                match &st.candidate {
                    None => w2.u8(0),
                    Some(c) => {
                        w2.u8(1);
                        w2.raw(&bytemap(&c.w));
                    }
                }
                w2.u8(if st.fielded { 1 } else { 0 });
                w2.f32(st.sigma);
                w2.u32(st.generation);
                w2.u32(st.accepts);
                w2.u32(st.rejects);
                w2.u32(st.reject_streak);
                w2.f32(st.last_fitness);
                w2.f32(st.best_fitness);
                w2.u32(st.history.len() as u32);
                for h in &st.history {
                    w2.f32(*h);
                }
                let b = st.base;
                w2.u32(b.territory);
                w2.u32(b.cities);
                w2.f32(b.gold);
                w2.f32(b.food);
                w2.u32(b.pop);
                w2.u16(b.battles_won);
                w2.u16(b.battles_lost);
                w2.u32(b.day);
                w2.u32(st.fitness_day);
            }
        }
    }
    // Events (last 128).
    let keep = world.events.ring.len().min(128);
    w2.u32(keep as u32);
    for e in &world.events.ring[world.events.ring.len() - keep..] {
        w2.u64(e.seq);
        w2.u32(e.day);
        w2.u8(e.sev);
        w2.s(&e.text);
    }
    w2.u64(world.events.next_seq);
    w2.u64(world.events.since);
    // Outbox is transient; do not save.
    w2.b
}

fn u16s_to_bytes(v: &[u16]) -> Vec<u8> {
    let mut out = Vec::with_capacity(v.len() * 2);
    for x in v {
        out.extend_from_slice(&x.to_le_bytes());
    }
    out
}
fn bytes_to_u16s(b: &[u8]) -> Vec<u16> {
    b.chunks_exact(2)
        .map(|c| u16::from_le_bytes(c.try_into().unwrap()))
        .collect()
}

fn bytemap(w: &[f32]) -> Vec<u8> {
    let mut v = Vec::with_capacity(w.len() * 4);
    for f in w {
        v.extend_from_slice(&f.to_le_bytes());
    }
    v
}

fn floats(b: &[u8]) -> Vec<f32> {
    b.chunks_exact(4)
        .map(|c| f32::from_le_bytes(c.try_into().unwrap()))
        .collect()
}

trait I16Ext {
    fn i16_(&mut self, v: i16);
    fn i8(&mut self, v: i8);
}
impl I16Ext for Wtr {
    fn i16_(&mut self, v: i16) {
        self.b.extend_from_slice(&v.to_le_bytes());
    }
    fn i8(&mut self, v: i8) {
        self.b.push(v as u8);
    }
}

pub fn load(bytes: &[u8]) -> Result<World, String> {
    if bytes.len() < 8 || &bytes[0..4] != MAGIC {
        return Err("not a MicroEmpires save".into());
    }
    let mut r = Rdr::new(bytes);
    r.p = 4;
    let ver = r.u16()?;
    if ver as u32 != crate::VERSION {
        return Err(format!("save version {ver} unsupported"));
    }
    let params = load_params(&mut r)?;
    // Rebuild derived state by regenerating the shell, then overwrite.
    let mut world = crate::worldgen::generate_empty_shell(&params);
    world.params = params;
    world.tick_total = r.u64()?;
    world.day = r.u32()?;
    world.tick_in_day = r.u32()?;
    let mut lanes = [0u64; 4];
    for lane in lanes.iter_mut() {
        *lane = r.u64()?;
    }
    world.rng.set_state(lanes);
    world.biome = r.raw()?;
    world.owner = r.raw()?;
    world.struct_k = r.raw()?;
    world.struct_i = bytes_to_u16s(&r.raw()?);
    for v in world.struct_i.iter_mut() {
        if *v == u16::MAX {
            *v = 0;
        }
    }
    world.decor = r.raw()?;
    world.path_epoch = r.u32()?;
    world.rebel_slot = r.u8()?;
    world.rebel_foe = r.u8()?;
    // Nations.
    let n_nations = r.u32()? as usize;
    if n_nations > MAX_NATIONS + 1 {
        return Err("nation table too large".into());
    }
    world.nations.clear();
    for _ in 0..n_nations {
        let id = r.u8()?;
        let name = r.s()?;
        let roof = r.s()?;
        let banner = r.u8()?;
        let alive = r.u8()? == 1;
        let capital = r.u16()?;
        let gold = r.f32()?;
        let ctrl = match r.u8()? {
            1 => CtrlKind::Neuro,
            2 => CtrlKind::Llm,
            _ => CtrlKind::Rules,
        };
        let army_seq = r.u16()?;
        let dead_day = r.u32()?;
        let festival_today = r.u8()? == 1;
        let mut llm = LlmCfg::default_local();
        llm.mode = r.u8()?;
        llm.url = r.s()?;
        llm.model = r.s()?;
        llm.temperature = r.f32()?;
        llm.calls_per_day = r.u8()?;
        llm.timeout_secs = r.u8()?;
        llm.sent = r.u32()?;
        llm.ok = r.u32()?;
        llm.errors = r.u32()?;
        llm.last_latency_ms = r.u32()?;
        llm.pending_since_day = r.u32()?;
        llm.last_error = r.s()?;
        let n_log = r.u32()? as usize;
        for _ in 0..n_log {
            let d = r.u32()?;
            let note = r.s()?;
            let ok = r.u8()? == 1;
            llm.log.push((d, note, ok));
        }
        world.nations.push(Nation {
            id,
            name,
            roof,
            banner,
            alive,
            capital,
            gold,
            ctrl,
            llm,
            army_seq,
            dead_day,
            festival_today,
        });
    }
    // Diplomacy.
    for a in 0..MAX_NATIONS {
        for b in 0..MAX_NATIONS {
            world.diplo.rel[a][b] = r.u8()?;
        }
    }
    for a in 0..MAX_NATIONS {
        for b in 0..MAX_NATIONS {
            world.diplo.treaty_until[a][b] = r.u32()?;
        }
    }
    for a in 0..MAX_NATIONS {
        for b in 0..MAX_NATIONS {
            world.diplo.war_days[a][b] = r.u32()?;
        }
    }
    let n_off = r.u32()? as usize;
    for _ in 0..n_off {
        let f = r.u8()?;
        let t = r.u8()?;
        let d = r.u32()?;
        world.diplo.offers.push((f, t, d));
    }
    let n_po = r.u32()? as usize;
    for _ in 0..n_po {
        let f = r.u8()?;
        let t = r.u8()?;
        let d = r.u32()?;
        world.diplo.peace_offers.push((f, t, d));
    }
    // Cities.
    let n_cities = r.u32()? as usize;
    if n_cities > 512 {
        return Err("city table too large".into());
    }
    for _ in 0..n_cities {
        let id = r.u16()?;
        let nation = r.u8()?;
        let founder = r.u8()?;
        let name = r.s()?;
        let cx = r.i32()?;
        let cy = r.i32()?;
        let ring_r = r.u8()?;
        let pop = r.u32()?;
        let food = r.f32()?;
        let loyalty = r.u8()?;
        let tax = r.u8()?;
        let founded_day = r.u32()?;
        let level = r.u8()?;
        let rebel_clock = r.u8()?;
        let n_wall = r.u8()? as usize;
        let mut wall = Vec::with_capacity(n_wall);
        for _ in 0..n_wall {
            let tx = r.i32()?;
            let ty = r.i32()?;
            let kind = wall_kind(r.u8()?);
            let orig = wall_kind(r.u8()?);
            let hp = r.u16()?;
            let hp_max = r.u16()?;
            wall.push(WallSeg {
                tx,
                ty,
                kind,
                orig,
                hp,
                hp_max,
            });
        }
        let n_b = r.u8()? as usize;
        if n_b > 64 {
            return Err("building table too large".into());
        }
        let mut buildings = Vec::with_capacity(n_b);
        for _ in 0..n_b {
            let kind = bldg_kind(r.u8()?);
            let tx = r.i32()?;
            let ty = r.i32()?;
            let fw = r.u8()?;
            let fh = r.u8()?;
            let variant = r.u8()?;
            buildings.push(Bldg {
                kind,
                tx,
                ty,
                fw,
                fh,
                variant,
            });
        }
        let n_f = r.u16()? as usize;
        let mut farms = Vec::with_capacity(n_f.min(512));
        for _ in 0..n_f.min(512) {
            let tx = r.i32()?;
            let ty = r.i32()?;
            farms.push((tx, ty));
        }
        let n_p = r.u8()? as usize;
        let mut prod = Vec::with_capacity(n_p.min(32));
        for _ in 0..n_p.min(32) {
            let kind = kind_of(r.u8()?);
            let remaining = r.u16()?;
            let total = r.u16()?;
            prod.push(ProdItem {
                kind,
                remaining,
                total,
            });
        }
        let siege = if r.u8()? == 1 {
            let besieger = r.u8()?;
            let since_day = r.u32()?;
            Some(Siege {
                besieger,
                since_day,
                tower_cd: r.u8()?,
            })
        } else {
            None
        };
        world.cities.push(City {
            id,
            nation,
            founder,
            name,
            cx,
            cy,
            ring_r,
            pop,
            food,
            loyalty,
            tax,
            wall,
            buildings,
            farms,
            prod,
            siege,
            founded_day,
            level,
            rebel_clock,
        });
    }
    // Armies.
    let n_a = r.u32()? as usize;
    if n_a > 512 {
        return Err("army table too large".into());
    }
    for _ in 0..n_a {
        let id = r.u16()?;
        let nation = r.u8()?;
        let name = r.s()?;
        let n_e = r.u16()? as usize;
        let mut ents = Vec::with_capacity(n_e.min(4096));
        for _ in 0..n_e.min(4096) {
            ents.push(r.u32()?);
        }
        let formation = r.u8()?;
        let x = r.f32()?;
        let y = r.f32()?;
        let dx = r.f32()?;
        let dy = r.f32()?;
        let n_path = r.u16()? as usize;
        let mut path = Vec::with_capacity(n_path.min(256));
        for _ in 0..n_path.min(256) {
            let px = r.f32()?;
            let py = r.f32()?;
            path.push((px, py));
        }
        let path_i = r.u16()? as usize;
        let objc = r.u8()?;
        let objective = match objc {
            1 => Objective::MoveTo(r.f32()?, r.f32()?),
            2 => Objective::AttackCity(r.u16()?),
            3 => Objective::Raid(r.u16()?),
            4 => Objective::Garrison(r.u16()?),
            5 => Objective::Merge(r.u16()?),
            6 => Objective::FoundCity(r.f32()?, r.f32()?),
            _ => Objective::Hold,
        };
        let stance = r.u8()?;
        let camping = r.u8()? == 1;
        let rations = r.f32()?;
        let last_path_day = r.u32()?;
        world.armies.push(Army {
            id,
            nation,
            name,
            ents,
            formation,
            x,
            y,
            dest: (dx, dy),
            path,
            path_i,
            objective,
            stance,
            camping,
            rations,
            last_path_day,
        });
    }
    // Entities.
    let n_slots = r.u32()? as usize;
    if n_slots > 200_000 {
        return Err("entity table too large".into());
    }
    world.ents.slots.clear();
    world.ents.free.clear();
    for _ in 0..n_slots {
        let alive = r.u8()? == 1;
        let kind = kind_of(r.u8()?);
        let gen = r.u32()?;
        let x = r.f32()?;
        let y = r.f32()?;
        let hp = r.i16()?;
        let morale = r.u8()?;
        let dir = r.i8()?;
        let anim = r.u8()?;
        let anim_t = r.u8()?;
        let cd = r.u8()?;
        let cd_max = r.u8()?;
        let target = r.u32()?;
        let army = r.u16()?;
        let home = r.u16()?;
        let state = r.u8()?;
        let slot = r.u16()?;
        let ttl = r.u32()?;
        let fear = r.u16()?;
        let wander_x = r.f32()?;
        let wander_y = r.f32()?;
        let wander_t = r.u16()?;
        world.ents.slots.push(Ent {
            kind,
            gen,
            alive,
            x,
            y,
            hp,
            morale,
            dir,
            anim,
            anim_t,
            cd,
            cd_max,
            target,
            army,
            home,
            state,
            slot,
            ttl,
            fear,
            wander_x,
            wander_y,
            wander_t,
        });
    }
    let n_free = r.u32()? as usize;
    for _ in 0..n_free.min(400_000) {
        world.ents.free.push(r.u32()?);
    }
    world.ents.n_alive = world.ents.slots.iter().filter(|s| s.alive).count();
    // Projectiles.
    let n_proj = r.u32()? as usize;
    for _ in 0..n_proj.min(4096) {
        let kind = match r.u8()? {
            1 => ProjKind::Bolt,
            2 => ProjKind::Rock,
            _ => ProjKind::Arrow,
        };
        let src = (r.f32()?, r.f32()?);
        let dst = (r.f32()?, r.f32()?);
        let t = r.f32()?;
        let speed = r.f32()?;
        let arc = r.f32()?;
        let dmg = r.i16()?;
        let from = r.u8()?;
        let target_ent = r.u32()?;
        let has_wall = r.u8()? == 1;
        let target_wall = if has_wall {
            Some((r.u16()?, r.u32()?))
        } else {
            None
        };
        world.projectiles.push(Proj {
            kind,
            src,
            dst,
            t,
            speed,
            arc,
            dmg,
            from,
            target_ent,
            target_wall,
        });
    }
    // Decals.
    let n_dec = r.u32()? as usize;
    for _ in 0..n_dec.min(2048) {
        let kind = match r.u8()? {
            1 => DecalKind::CorpseAnimal,
            2 => DecalKind::Blood,
            3 => DecalKind::Scorch,
            4 => DecalKind::Rubble,
            _ => DecalKind::CorpseUnit,
        };
        let x = r.f32()?;
        let y = r.f32()?;
        let variant = r.u8()?;
        let born_tick = r.u64()?;
        let ttl = r.u32()?;
        world.decals.push(Decal {
            kind,
            x,
            y,
            variant,
            born_tick,
            ttl,
        });
    }
    // Brains.
    world.brains.clear();
    for _ in 0..world.nations.len() {
        if r.u8()? == 0 {
            world.brains.push(None);
            continue;
        }
        let incumbent = Brain {
            w: floats(&r.raw()?),
        };
        let candidate = if r.u8()? == 1 {
            Some(Brain {
                w: floats(&r.raw()?),
            })
        } else {
            None
        };
        let fielded = r.u8()? == 1;
        let sigma = r.f32()?;
        let generation = r.u32()?;
        let accepts = r.u32()?;
        let rejects = r.u32()?;
        let reject_streak = r.u32()?;
        let last_fitness = r.f32()?;
        let best_fitness = r.f32()?;
        let n_h = r.u32()? as usize;
        let mut history = Vec::with_capacity(n_h.min(1024));
        for _ in 0..n_h.min(1024) {
            history.push(r.f32()?);
        }
        let territory = r.u32()?;
        let cities = r.u32()?;
        let gold = r.f32()?;
        let food = r.f32()?;
        let pop = r.u32()?;
        let battles_won = r.u16()?;
        let battles_lost = r.u16()?;
        let day = r.u32()?;
        let fitness_day = r.u32()?;
        world.brains.push(Some(crate::brain::NeuroState {
            incumbent,
            candidate,
            fielded,
            sigma,
            generation,
            accepts,
            rejects,
            reject_streak,
            last_fitness,
            best_fitness,
            history,
            base: crate::brain::EvalBase {
                territory,
                cities,
                gold,
                food,
                pop,
                battles_won,
                battles_lost,
                day,
            },
            fitness_day,
        }));
    }
    // Events.
    let n_ev = r.u32()? as usize;
    for _ in 0..n_ev.min(512) {
        let seq = r.u64()?;
        let day = r.u32()?;
        let sev = r.u8()?;
        let text = r.s()?;
        world.events.ring.push(GameEvent {
            seq,
            day,
            sev,
            text,
        });
    }
    world.events.next_seq = r.u64()?;
    world.events.since = r.u64()?;
    if r.p != r.b.len() {
        return Err("trailing bytes in save".into());
    }
    world.dirty_chunks.clear();
    for i in 0..(world.size / CHUNK) * (world.size / CHUNK) {
        world.dirty_chunks.push(i);
    }
    world.map_dirty = true;
    Ok(world)
}

trait RdrI16 {
    fn i16(&mut self) -> Result<i16, String>;
    fn i8(&mut self) -> Result<i8, String>;
}
impl RdrI16 for Rdr<'_> {
    fn i16(&mut self) -> Result<i16, String> {
        Ok(i16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn i8(&mut self) -> Result<i8, String> {
        Ok(self.take(1)?[0] as i8)
    }
}

fn wall_kind(v: u8) -> WallKind {
    match v {
        1 => WallKind::Palisade,
        2 => WallKind::Gate,
        3 => WallKind::Tower,
        4 => WallKind::Breach,
        _ => WallKind::Stone,
    }
}
fn bldg_kind(v: u8) -> BldgKind {
    match v {
        1 => BldgKind::House,
        2 => BldgKind::Temple,
        3 => BldgKind::Well,
        4 => BldgKind::Market,
        5 => BldgKind::Granary,
        6 => BldgKind::Barn,
        7 => BldgKind::Stable,
        8 => BldgKind::Windmill,
        _ => BldgKind::Keep,
    }
}
fn kind_of(v: u8) -> Kind {
    KINDS.get(v as usize).copied().unwrap_or(Kind::Sword)
}

/// A 64-bit digest of the live state — the determinism test's ground truth.
pub fn fingerprint(world: &World) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    let mix = |h: &mut u64, bytes: &[u8]| {
        for &b in bytes {
            *h ^= b as u64;
            *h = h.wrapping_mul(0x100000001b3);
        }
    };
    mix(&mut h, &world.day.to_le_bytes());
    mix(&mut h, &world.tick_in_day.to_le_bytes());
    for lane in world.rng.state() {
        mix(&mut h, &lane.to_le_bytes());
    }
    for s in world.ents.slots.iter() {
        if !s.alive {
            continue;
        }
        mix(&mut h, &[s.kind as u8, s.morale, s.state, s.cd]);
        mix(&mut h, &s.x.to_le_bytes());
        mix(&mut h, &s.y.to_le_bytes());
        mix(&mut h, &s.hp.to_le_bytes());
    }
    for a in world.armies.iter() {
        if a.id == 0 {
            continue;
        }
        mix(&mut h, &a.x.to_le_bytes());
        mix(&mut h, &a.y.to_le_bytes());
        mix(&mut h, &(a.ents.len() as u32).to_le_bytes());
        mix(&mut h, &[a.objective_code()]);
    }
    for c in world.cities.iter() {
        mix(&mut h, &[c.nation, c.loyalty, c.tax]);
        mix(&mut h, &c.food.to_le_bytes());
        mix(&mut h, &c.pop.to_le_bytes());
        mix(&mut h, &c.wall_hp_bytes());
    }
    for n in world.nations.iter() {
        mix(&mut h, &n.gold.to_le_bytes());
        mix(&mut h, &[if n.alive { 1 } else { 0 }]);
    }
    for a in 0..MAX_NATIONS {
        mix(&mut h, &world.diplo.rel[a][..]);
    }
    h
}

trait FpArmy {
    fn objective_code(&self) -> u8;
}
impl FpArmy for Army {
    fn objective_code(&self) -> u8 {
        match self.objective {
            Objective::Hold => 0,
            Objective::MoveTo(..) => 1,
            Objective::AttackCity(_) => 2,
            Objective::Raid(_) => 3,
            Objective::Garrison(_) => 4,
            Objective::Merge(_) => 5,
            Objective::FoundCity(..) => 6,
        }
    }
}
trait FpCity {
    fn wall_hp_bytes(&self) -> [u8; 2];
}
impl FpCity for City {
    fn wall_hp_bytes(&self) -> [u8; 2] {
        let t: u32 = self.wall.iter().map(|s| s.hp as u32).sum();
        [t as u8, (t >> 8) as u8]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim;
    use crate::worldgen;

    #[test]
    fn save_load_roundtrip() {
        let p = WorldParams::generate(
            31337,
            512,
            3,
            &[CtrlKind::Rules, CtrlKind::Neuro, CtrlKind::Llm],
        );
        let mut w = worldgen::generate(&p);
        for _ in 0..800 {
            sim::tick(&mut w);
        }
        let bytes = save(&w);
        let mut w2 = load(&bytes).unwrap();
        // Same state after load...
        assert_eq!(fingerprint(&w), fingerprint(&w2));
        // ...and identical futures.
        for _ in 0..400 {
            sim::tick(&mut w);
            sim::tick(&mut w2);
        }
        assert_eq!(
            fingerprint(&w),
            fingerprint(&w2),
            "future diverged after load"
        );
    }

    #[test]
    fn rejects_garbage() {
        assert!(load(b"JUNK").is_err());
        assert!(load(b"MEMP\x01\x00truncated").is_err());
    }
}
