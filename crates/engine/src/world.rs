//! The world state: tiles, nations, cities, armies, the entity pool,
//! projectiles, decals, the event log and diplomacy.
//!
//! Everything the simulation touches lives here; `sim::tick` is the only
//! mutator. Structures are plain vectors indexed by stable ids so saves stay
//! cheap and iteration order (ascending id) stays deterministic.

use crate::consts::*;
use crate::names;
use crate::rng::Rng;

pub type NationId = u8;
pub type CityId = u16; // 1-based; 0 = null
pub type ArmyId = u16; // 1-based; 0 = null
pub type EntId = u32; // (gen << 20) | index; 0 = null

pub const NULL_ENT: EntId = 0;

// ------------------------------------------------------------- biomes ------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Biome {
    Deep = 0,
    Shelf = 1,
    Fresh = 2,
    Beach = 3,
    Grass = 4,
    Forest = 5,
    Savanna = 6,
    Marsh = 7,
    Desert = 8,
    Rock = 9,
    Mountain = 10,
    Snow = 11,
}

pub const BIOMES: [Biome; 12] = [
    Biome::Deep,
    Biome::Shelf,
    Biome::Fresh,
    Biome::Beach,
    Biome::Grass,
    Biome::Forest,
    Biome::Savanna,
    Biome::Marsh,
    Biome::Desert,
    Biome::Rock,
    Biome::Mountain,
    Biome::Snow,
];

impl Biome {
    pub fn idx(self) -> usize {
        self as usize
    }
    /// Blocks walkers (water, rock faces). Mountain is scenic + impassable.
    pub fn blocks(self) -> bool {
        matches!(
            self,
            Biome::Deep | Biome::Shelf | Biome::Fresh | Biome::Mountain
        )
    }
    /// Path cost multiplier; lower is faster.
    pub fn cost(self) -> f32 {
        match self {
            Biome::Deep | Biome::Shelf | Biome::Fresh | Biome::Mountain => f32::INFINITY,
            Biome::Beach => 1.2,
            Biome::Grass => 1.0,
            Biome::Forest => 1.35,
            Biome::Savanna => 1.05,
            Biome::Marsh => 2.0,
            Biome::Desert => 1.15,
            Biome::Rock => 1.4,
            Biome::Snow => 1.25,
        }
    }
    pub fn is_water(self) -> bool {
        matches!(self, Biome::Deep | Biome::Shelf | Biome::Fresh)
    }
}

/// Structure kinds living on the struct layer of the tile grid.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Struct {
    None = 0,
    Road = 1,
    Bridge = 2,
    Farm = 3,
    // wall family (struct_i = index into city.wall.segs)
    Wall = 10,
    Palisade = 11,
    Gate = 12,
    Tower = 13,
    Breach = 14,
    // building family (struct_i = city.buildings index)
    Bldg = 20,
}

impl Struct {
    pub fn blocks_walk(self) -> bool {
        matches!(
            self,
            Struct::Wall | Struct::Palisade | Struct::Tower | Struct::Bldg
        )
    }
}

// ------------------------------------------------------------- entities ----

/// Unit behaviour state.
pub const U_MARCH: u8 = 0;
pub const U_ENGAGE: u8 = 1;
pub const U_ROUT: u8 = 2;
pub const U_GARRISON: u8 = 3;
/// Animal behaviour state.
pub const A_WANDER: u8 = 0;
pub const A_GRAZE: u8 = 1;
pub const A_FLEE: u8 = 2;
pub const A_HUNT: u8 = 3;

#[derive(Clone, Debug)]
pub struct Ent {
    pub kind: Kind,
    pub gen: u32,
    pub alive: bool,
    pub x: f32,
    pub y: f32,
    pub hp: i16,
    pub morale: u8,
    pub dir: i8,
    pub anim: u8,
    pub anim_t: u8,
    pub cd: u8,
    pub cd_max: u8,
    pub target: EntId,
    pub army: ArmyId,
    pub home: CityId,
    pub state: u8,
    pub slot: u16, // formation index within the army; animals use it for herd rank
    pub ttl: u32,  // birds: despawn countdown; else 0
    pub fear: u16, // ticks of remaining panic (animals)
    pub wander_x: f32,
    pub wander_y: f32,
    pub wander_t: u16,
}

impl Ent {
    pub fn stat(&self) -> &'static KindStat {
        &KIND_TABLE[self.kind as usize]
    }
    pub fn is_unit(&self) -> bool {
        self.stat().unit
    }
}

pub struct EntPool {
    pub slots: Vec<Ent>,
    pub free: Vec<u32>,
    pub n_alive: usize,
}

impl EntPool {
    pub fn new() -> EntPool {
        EntPool {
            slots: Vec::with_capacity(4096),
            free: Vec::new(),
            n_alive: 0,
        }
    }

    pub fn alloc(&mut self, e: Ent) -> EntId {
        let idx = match self.free.pop() {
            Some(i) => {
                let s = &mut self.slots[i as usize];
                // The slot's gen survives the kill that freed it, so ids of
                // the dead entity never resolve again.
                let g = s.gen;
                *s = e;
                s.gen = g;
                (g as u32) << 20 | i
            }
            None => {
                let i = self.slots.len() as u32;
                debug_assert!(i < (1 << 20), "entity index overflow");
                let mut e = e;
                e.gen = 1;
                self.slots.push(e);
                (1u32) << 20 | i
            }
        };
        self.n_alive += 1;
        idx
    }

    pub fn get(&self, id: EntId) -> Option<&Ent> {
        if id == NULL_ENT {
            return None;
        }
        let idx = (id & 0xF_FFFF) as usize;
        let s = self.slots.get(idx)?;
        if s.alive && (s.gen as u32) << 20 | idx as u32 == id {
            Some(s)
        } else {
            None
        }
    }

    pub fn get_mut(&mut self, id: EntId) -> Option<&mut Ent> {
        if id == NULL_ENT {
            return None;
        }
        let idx = (id & 0xF_FFFF) as usize;
        // split borrow: validate then mutate
        let ok = {
            let s = self.slots.get(idx)?;
            s.alive && (s.gen as u32) << 20 | idx as u32 == id
        };
        if ok {
            self.slots.get_mut(idx)
        } else {
            None
        }
    }

    /// Marks the entity dead and recycles the slot on a later alloc.
    pub fn kill(&mut self, id: EntId) -> Option<Ent> {
        let idx = (id & 0xF_FFFF) as usize;
        if idx >= self.slots.len() {
            return None;
        }
        let s = &mut self.slots[idx];
        if !s.alive || (s.gen as u32) << 20 | idx as u32 != id {
            return None;
        }
        s.alive = false;
        s.gen += 1; // invalidates every outstanding id of this slot
        self.n_alive -= 1;
        self.free.push(idx as u32);
        let mut copy = s.clone();
        copy.alive = true; // the returned snapshot describes what died
        Some(copy)
    }

    pub fn clear(&mut self) {
        self.slots.clear();
        self.free.clear();
        self.n_alive = 0;
    }
}

// -------------------------------------------------------------- armies -----

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Objective {
    Hold,
    MoveTo(f32, f32),
    AttackCity(CityId),
    Raid(CityId),
    Garrison(CityId),
    Merge(ArmyId),
    FoundCity(f32, f32),
}

#[derive(Clone, Debug)]
pub struct Army {
    pub id: ArmyId,
    pub nation: NationId,
    pub name: String,
    pub ents: Vec<EntId>,
    pub formation: u8, // 0 column, 1 wedge, 2 line
    pub x: f32,
    pub y: f32,
    pub dest: (f32, f32),
    pub path: Vec<(f32, f32)>,
    pub path_i: usize,
    pub objective: Objective,
    pub stance: u8, // 0 defensive, 1 balanced, 2 aggressive
    pub camping: bool,
    pub rations: f32, // days of carried food, 0..8
    pub last_path_day: u32,
}

impl Army {
    pub fn power(&self, world: &World) -> f32 {
        let mut p = 0.0;
        for &id in &self.ents {
            if let Some(e) = world.ents.get(id) {
                p += (e.hp as f32) * (e.stat().atk as f32) * 0.1;
            }
        }
        p
    }
    pub fn count(&self, world: &World, kind: Kind) -> usize {
        self.ents
            .iter()
            .filter(|&&id| world.ents.get(id).map(|e| e.kind) == Some(kind))
            .count()
    }
}

// -------------------------------------------------------------- cities -----

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WallKind {
    Stone = 0,
    Palisade = 1,
    Gate = 2,
    Tower = 3,
    Breach = 4,
}

#[derive(Clone, Debug)]
pub struct WallSeg {
    pub tx: i32,
    pub ty: i32,
    pub kind: WallKind,
    /// What the segment was before a breach, so masons can rebuild it.
    pub orig: WallKind,
    pub hp: u16,
    pub hp_max: u16,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BldgKind {
    Keep = 0,
    House = 1,
    Temple = 2,
    Well = 3,
    Market = 4,
    Granary = 5,
    Barn = 6,
    Stable = 7,
    Windmill = 8,
}

#[derive(Clone, Debug)]
pub struct Bldg {
    pub kind: BldgKind,
    pub tx: i32, // top-left tile of the footprint
    pub ty: i32,
    pub fw: u8, // footprint in tiles
    pub fh: u8,
    pub variant: u8,
}

impl BldgKind {
    pub fn footprint(self) -> (u8, u8) {
        match self {
            BldgKind::Keep => (6, 6),
            BldgKind::House => (2, 2),
            BldgKind::Temple => (5, 5),
            BldgKind::Well => (1, 1),
            BldgKind::Market => (4, 3),
            BldgKind::Granary => (3, 3),
            BldgKind::Barn => (4, 3),
            BldgKind::Stable => (3, 2),
            BldgKind::Windmill => (3, 3),
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            BldgKind::Keep => "主楼",
            BldgKind::House => "民居",
            BldgKind::Temple => "神庙",
            BldgKind::Well => "水井",
            BldgKind::Market => "市集",
            BldgKind::Granary => "粮仓",
            BldgKind::Barn => "谷仓",
            BldgKind::Stable => "马厩",
            BldgKind::Windmill => "风车",
        }
    }
}

#[derive(Clone, Debug)]
pub struct ProdItem {
    pub kind: Kind,
    pub remaining: u16,
    pub total: u16,
}

#[derive(Clone, Debug)]
pub struct Siege {
    pub besieger: NationId,
    pub since_day: u32,
    /// Ticks until the next automatic arrow from a tower.
    pub tower_cd: u8,
}

#[derive(Clone, Debug)]
pub struct City {
    pub id: CityId,
    pub nation: NationId,
    pub founder: NationId,
    pub name: String,
    pub cx: i32,
    pub cy: i32,
    pub ring_r: u8, // wall ring radius in tiles
    pub pop: u32,
    pub food: f32, // days of stored food for pop + garrison
    pub loyalty: u8,
    pub tax: u8, // 0 low, 1 normal, 2 high
    pub wall: Vec<WallSeg>,
    pub buildings: Vec<Bldg>,
    pub farms: Vec<(i32, i32)>,
    pub prod: Vec<ProdItem>,
    pub siege: Option<Siege>,
    pub founded_day: u32,
    pub level: u8, // 1 hamlet .. 3 great city (capital)
    pub rebel_clock: u8,
}

impl City {
    pub fn wall_hp_frac(&self) -> f32 {
        if self.wall.is_empty() {
            return 0.0;
        }
        let mut hp = 0u32;
        let mut mx = 0u32;
        for s in &self.wall {
            // Breaches keep their max; showing them as damage is intended.
            hp += s.hp as u32;
            mx += s.hp_max as u32;
        }
        if mx == 0 {
            0.0
        } else {
            hp as f32 / mx as f32
        }
    }
    pub fn intact_gates(&self) -> usize {
        self.wall
            .iter()
            .filter(|s| s.kind == WallKind::Gate && s.hp > 0)
            .count()
    }
    pub fn breaches(&self) -> usize {
        self.wall
            .iter()
            .filter(|s| s.kind == WallKind::Breach)
            .count()
    }
    pub fn tile_dist2(&self, tx: i32, ty: i32) -> i32 {
        let dx = tx - self.cx;
        let dy = ty - self.cy;
        dx * dx + dy * dy
    }
    pub fn inside_ring(&self, tx: i32, ty: i32) -> bool {
        self.tile_dist2(tx, ty) < (self.ring_r as i32) * (self.ring_r as i32)
    }
}

// ------------------------------------------------------------- nations -----

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CtrlKind {
    Rules = 0,
    Neuro = 1,
    Llm = 2,
}

/// Per-nation LLM wiring. The API key is runtime-only state supplied by the
/// browser; it is never written into saves.
#[derive(Clone, Debug)]
pub struct LlmCfg {
    pub mode: u8, // 0 = simulated locally, 1 = real endpoint
    pub url: String,
    pub model: String,
    pub key: String,
    pub temperature: f32,
    pub calls_per_day: u8, // decision attempts per in-game day (cap 3)
    pub timeout_secs: u8,
    pub sent: u32,
    pub ok: u32,
    pub errors: u32,
    pub last_latency_ms: u32,
    pub pending_since_day: u32, // 0 = none pending
    pub pending_payload: String,
    pub last_error: String,
    pub log: Vec<(u32, String, bool)>, // (day, note, ok?) ring
}

impl LlmCfg {
    pub fn default_local() -> LlmCfg {
        LlmCfg {
            mode: 0,
            url: String::new(),
            model: String::new(),
            key: String::new(),
            temperature: 0.4,
            calls_per_day: 1,
            timeout_secs: 20,
            sent: 0,
            ok: 0,
            errors: 0,
            last_latency_ms: 0,
            pending_since_day: 0,
            pending_payload: String::new(),
            last_error: String::new(),
            log: Vec::new(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Nation {
    pub id: NationId,
    pub name: String,
    pub roof: String, // "slate" etc; drives home roof tint
    pub banner: u8,   // Apollo palette index for flags
    pub alive: bool,
    pub capital: CityId,
    pub gold: f32,
    pub ctrl: CtrlKind,
    pub llm: LlmCfg,
    pub army_seq: u16,
    pub dead_day: u32,
    /// Controller asked for a festival on the next day tick.
    pub festival_today: bool,
}

// ------------------------------------------------------------ diplomacy ----

/// Relation levels between a pair of nations.
pub const REL_PEACE: u8 = 0;
pub const REL_WAR: u8 = 1;
pub const REL_ALLY: u8 = 2;

#[derive(Clone)]
pub struct Diplomacy {
    /// rel[a][b]; only a < b is authoritative, but both halves are kept in sync.
    pub rel: [[u8; MAX_NATIONS]; MAX_NATIONS],
    /// peace treaties block re-declaring war until this day (per pair).
    pub treaty_until: [[u32; MAX_NATIONS]; MAX_NATIONS],
    /// days at war, per pair (counts toward exhaustion).
    pub war_days: [[u32; MAX_NATIONS]; MAX_NATIONS],
    /// alliance offers waiting for an answer: (from, to, day)
    pub offers: Vec<(NationId, NationId, u32)>,
    /// peace proposals waiting for an answer: (from, to, day)
    pub peace_offers: Vec<(NationId, NationId, u32)>,
}

impl Diplomacy {
    pub fn new(_n: usize) -> Diplomacy {
        Diplomacy {
            rel: [[0; MAX_NATIONS]; MAX_NATIONS],
            treaty_until: [[0; MAX_NATIONS]; MAX_NATIONS],
            war_days: [[0; MAX_NATIONS]; MAX_NATIONS],
            offers: Vec::new(),
            peace_offers: Vec::new(),
        }
    }
    fn ok(&self, a: NationId, b: NationId) -> bool {
        (a as usize) < MAX_NATIONS && (b as usize) < MAX_NATIONS
    }
    pub fn rel(&self, a: NationId, b: NationId) -> u8 {
        if !self.ok(a, b) {
            return REL_PEACE; // the rebel faction's wars are virtual (hostile())
        }
        self.rel[a as usize][b as usize]
    }
    pub fn set_rel(&mut self, a: NationId, b: NationId, v: u8) {
        if !self.ok(a, b) {
            return;
        }
        self.rel[a as usize][b as usize] = v;
        self.rel[b as usize][a as usize] = v;
        if v != REL_WAR {
            self.war_days[a as usize][b as usize] = 0;
            self.war_days[b as usize][a as usize] = 0;
        }
    }
    pub fn treaty(&self, a: NationId, b: NationId) -> u32 {
        if !self.ok(a, b) {
            return 0;
        }
        self.treaty_until[a as usize][b as usize]
    }
    pub fn set_treaty(&mut self, a: NationId, b: NationId, until: u32) {
        if !self.ok(a, b) {
            return;
        }
        self.treaty_until[a as usize][b as usize] = until;
        self.treaty_until[b as usize][a as usize] = until;
    }
    pub fn war_days_of(&self, a: NationId, b: NationId) -> u32 {
        if !self.ok(a, b) {
            return 0;
        }
        self.war_days[a as usize][b as usize]
    }
    pub fn at_war(&self, a: NationId, b: NationId) -> bool {
        a != b && self.rel(a, b) == REL_WAR
    }
}

// -------------------------------------------------------------- events -----

#[derive(Clone, Debug)]
pub struct GameEvent {
    pub seq: u64,
    pub day: u32,
    pub sev: u8, // 0 info, 1 good, 2 warn, 3 bad
    pub text: String,
}

pub struct EventLog {
    pub ring: Vec<GameEvent>,
    pub cap: usize,
    pub next_seq: u64,
    pub since: u64, // seq already delivered to the UI
}

impl EventLog {
    pub fn new() -> EventLog {
        EventLog {
            ring: Vec::with_capacity(512),
            cap: 512,
            next_seq: 1,
            since: 0,
        }
    }
    pub fn push(&mut self, day: u32, sev: u8, text: String) {
        let seq = self.next_seq;
        self.next_seq += 1;
        self.ring.push(GameEvent {
            seq,
            day,
            sev,
            text,
        });
        if self.ring.len() > self.cap {
            self.ring.remove(0);
        }
    }
    pub fn clear(&mut self) {
        self.ring.clear();
        self.next_seq = 1;
        self.since = 0;
    }
}

// --------------------------------------------------------- projectiles -----

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum ProjKind {
    Arrow = 0,
    Bolt = 1,
    Rock = 2,
}

#[derive(Clone, Debug)]
pub struct Proj {
    pub kind: ProjKind,
    pub src: (f32, f32),
    pub dst: (f32, f32),
    pub t: f32,     // 0..1 along the arc
    pub speed: f32, // px per tick along the ground line
    pub arc: f32,   // apex height in px
    pub dmg: i16,
    pub from: NationId,
    pub target_ent: EntId,
    pub target_wall: Option<(CityId, u32)>, // (city, seg index)
}

// --------------------------------------------------------------- decals ----

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum DecalKind {
    CorpseUnit = 0,
    CorpseAnimal = 1,
    Blood = 2,
    Scorch = 3,
    Rubble = 4,
}

#[derive(Clone, Debug)]
pub struct Decal {
    pub kind: DecalKind,
    pub x: f32,
    pub y: f32,
    pub variant: u8,
    pub born_tick: u64, // world tick counter at creation
    pub ttl: u32,
}

// -------------------------------------------------------------- world ------

#[derive(Clone, Debug)]
pub struct WorldParams {
    pub seed: u64,
    pub size: u32,
    pub name: String,
    pub nations: Vec<NationSpec>,
}

#[derive(Clone, Debug)]
pub struct NationSpec {
    /// Index into names::NATION_PRESETS when generated; may carry a custom name.
    pub name: String,
    pub roof: String,
    pub banner: u8,
    pub ctrl: CtrlKind,
}

/// The one permanent extra faction: revolts. It owns no cities until a
/// rebellion succeeds; its grey banners rise inside unhappy ones.
pub const REBEL_ID: NationId = 254;

pub struct World {
    pub params: WorldParams,
    pub size: u32, // tiles per side
    pub tick_total: u64,
    pub day: u32,
    pub tick_in_day: u32,
    pub rng: Rng,
    pub biome: Vec<u8>,
    pub owner: Vec<u8>,
    pub struct_k: Vec<u8>,
    pub struct_i: Vec<u16>,
    pub decor: Vec<u8>, // baked-chunk decoration seeds (tree/shrub) — value 0 none
    pub nations: Vec<Nation>,
    pub cities: Vec<City>,
    pub armies: Vec<Army>,
    pub ents: EntPool,
    pub projectiles: Vec<Proj>,
    pub decals: Vec<Decal>,
    pub diplo: Diplomacy,
    pub events: EventLog,
    /// Brains of neuro nations, indexed by nation id (empty for others).
    pub brains: Vec<Option<crate::brain::NeuroState>>,
    /// Set of chunk indices needing a rebake (both modes); render clears it.
    pub dirty_chunks: Vec<u32>,
    pub map_dirty: bool,
    pub tick_budget_used: u32,
    /// Nation id of the permanent rebel faction entry (see REBEL_ID).
    pub rebel_slot: u8,
    /// The nation the current rebellion rose against (0 = none active).
    pub rebel_foe: u8,
    /// Bumped whenever walls/roads change so path caches rebuild.
    pub path_epoch: u32,
    /// LLM requests waiting for the browser to run them: (nation, payload).
    pub llm_outbox: Vec<(NationId, String)>,
}

impl World {
    /// True if this nation id is the rebel faction.
    pub fn is_rebel(&self, n: NationId) -> bool {
        n == REBEL_ID || (self.rebel_slot != 0 && n == self.rebel_slot)
    }
}

impl World {
    pub fn w(&self) -> i32 {
        self.size as i32
    }
    pub fn idx(&self, tx: i32, ty: i32) -> Option<usize> {
        if tx < 0 || ty < 0 || tx >= self.size as i32 || ty >= self.size as i32 {
            None
        } else {
            Some(ty as usize * self.size as usize + tx as usize)
        }
    }
    pub fn biome_at(&self, tx: i32, ty: i32) -> Option<Biome> {
        self.idx(tx, ty)
            .and_then(|i| BIOMES.get(self.biome[i] as usize).copied())
    }
    pub fn owner_at(&self, tx: i32, ty: i32) -> u8 {
        self.idx(tx, ty)
            .map(|i| self.owner[i])
            .unwrap_or(OWNER_NONE)
    }
    pub fn struct_at(&self, tx: i32, ty: i32) -> (u8, u16) {
        match self.idx(tx, ty) {
            Some(i) => (self.struct_k[i], self.struct_i[i]),
            None => (0, 0),
        }
    }

    /// Walkable for creatures: not water/mountain, not blocked by structure.
    pub fn walkable(&self, tx: i32, ty: i32) -> bool {
        let (sk, _si) = self.struct_at(tx, ty);
        if sk != 0 && Struct::from(sk).blocks_walk() {
            return false;
        }
        match self.biome_at(tx, ty) {
            Some(b) => !b.blocks(),
            None => false,
        }
    }

    pub fn city(&self, id: CityId) -> Option<&City> {
        if id == 0 {
            return None;
        }
        self.cities.get((id - 1) as usize).filter(|c| c.id == id)
    }
    pub fn city_mut(&mut self, id: CityId) -> Option<&mut City> {
        if id == 0 {
            return None;
        }
        let ok = self.cities.get((id - 1) as usize).map(|c| c.id == id);
        if ok == Some(true) {
            self.cities.get_mut((id - 1) as usize)
        } else {
            None
        }
    }
    pub fn army(&self, id: ArmyId) -> Option<&Army> {
        if id == 0 {
            return None;
        }
        self.armies.get((id - 1) as usize).filter(|a| a.id == id)
    }
    pub fn army_mut(&mut self, id: ArmyId) -> Option<&mut Army> {
        if id == 0 {
            return None;
        }
        let ok = self.armies.get((id - 1) as usize).map(|a| a.id == id);
        if ok == Some(true) {
            self.armies.get_mut((id - 1) as usize)
        } else {
            None
        }
    }
    pub fn nation(&self, id: NationId) -> Option<&Nation> {
        self.nations.get(id as usize).filter(|n| n.alive)
    }
    pub fn nation_any(&self, id: NationId) -> Option<&Nation> {
        self.nations.get(id as usize)
    }

    pub fn in_world(&self, x: f32, y: f32) -> bool {
        let m = 4.0;
        x >= m
            && y >= m
            && x < self.size as f32 * TILE as f32 - m
            && y < self.size as f32 * TILE as f32 - m
    }

    pub fn push_event(&mut self, sev: u8, text: String) {
        self.events.push(self.day, sev, text);
    }

    /// The nearest open ground to a city's centre: units muster and stroll
    /// there. The keep usually sits on the exact centre, so spiral out.
    pub fn plaza_of(&self, city: &City) -> (f32, f32) {
        let (cx, cy) = (city.cx, city.cy);
        for r in 0..=12i32 {
            if r == 0 {
                if self.walkable(cx, cy) {
                    return (cx as f32 * TILE as f32 + 4.0, cy as f32 * TILE as f32 + 4.0);
                }
                continue;
            }
            let n = (r * 8).max(8);
            for k in 0..n {
                let ang = k as f32 / n as f32 * std::f32::consts::TAU;
                let tx = cx + (ang.cos() * r as f32).round() as i32;
                let ty = cy + (ang.sin() * r as f32).round() as i32;
                if self.walkable(tx, ty) {
                    return (tx as f32 * TILE as f32 + 4.0, ty as f32 * TILE as f32 + 4.0);
                }
            }
        }
        (cx as f32 * TILE as f32 + 4.0, cy as f32 * TILE as f32 + 4.0)
    }

    pub fn mark_chunk_at(&mut self, tx: i32, ty: i32) {
        let c = CHUNK as i32;
        let cx = (tx / c).max(0) as u32;
        let cy = (ty / c).max(0) as u32;
        let n = self.size / CHUNK;
        if cx < n && cy < n {
            let i = cy * n + cx;
            if !self.dirty_chunks.contains(&i) {
                self.dirty_chunks.push(i);
            }
        }
    }
    pub fn mark_city_chunk(&mut self, city_id: CityId) {
        let Some((cx, cy, r)) = self
            .city(city_id)
            .map(|c| (c.cx, c.cy, c.ring_r as i32 + 14))
        else {
            return;
        };
        for dy in (-r..=r).step_by(8) {
            for dx in (-r..=r).step_by(8) {
                self.mark_chunk_at(cx + dx, cy + dy);
            }
        }
        self.mark_chunk_at(cx, cy);
    }
}

impl Struct {
    pub fn from(v: u8) -> Struct {
        match v {
            1 => Struct::Road,
            2 => Struct::Bridge,
            3 => Struct::Farm,
            10 => Struct::Wall,
            11 => Struct::Palisade,
            12 => Struct::Gate,
            13 => Struct::Tower,
            14 => Struct::Breach,
            20 => Struct::Bldg,
            _ => Struct::None,
        }
    }
}

/// Formation slot offset for index `i` under formation `f`, in world px.
/// Slot 0 is the leader and sits at the anchor.
pub fn formation_offset(f: u8, i: usize) -> (f32, f32) {
    if i == 0 {
        return (0.0, 0.0);
    }
    let i = i as f32;
    match f {
        0 => (0.0, i * 6.0), // column: behind the leader
        2 => (
            (i - (i / 9.0).floor() * 9.0) * 9.0 - 36.0,
            (i / 9.0).floor() * 8.0 + 8.0,
        ), // wide line
        _ => {
            // wedge: two files fanning out behind the leader
            let side = if (i % 2.0) as i32 == 0 { -1.0 } else { 1.0 };
            let rank = ((i + 1.0) / 2.0).floor();
            (side * (rank * 7.0 + 3.0), rank * 6.0)
        }
    }
}

pub fn army_of_ordinal(world: &World, nation: NationId) -> String {
    let n = world
        .nation_any(nation)
        .map(|n| n.name.clone())
        .unwrap_or_else(|| "无名".into());
    let ord = world
        .nation_any(nation)
        .map(|n| n.army_seq + 1)
        .unwrap_or(1);
    names::army_name(&n, ord as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pool_lifecycle() {
        let mut p = EntPool::new();
        let mut e = Ent {
            kind: Kind::Sword,
            gen: 1,
            alive: true,
            x: 0.0,
            y: 0.0,
            hp: 10,
            morale: 70,
            dir: 1,
            anim: 0,
            anim_t: 0,
            cd: 0,
            cd_max: 14,
            target: NULL_ENT,
            army: 0,
            home: 0,
            state: U_MARCH,
            slot: 0,
            ttl: 0,
            fear: 0,
            wander_x: 0.0,
            wander_y: 0.0,
            wander_t: 0,
        };
        let a = p.alloc(e.clone());
        let b = p.alloc(e.clone());
        assert_ne!(a, b);
        assert!(p.get(a).is_some());
        assert!(p.get(b).is_some());
        assert!(p.kill(a).is_some());
        assert!(p.get(a).is_none(), "dead id must resolve to None");
        assert!(p.get_mut(a).is_none());
        // a stale id that matches a recycled slot's old gen must not resolve.
        let c = p.alloc(e.clone());
        assert!(c != a, "slot reuses index but new gen makes a new id");
        assert!(p.get(c).is_some());
        assert!(p.get(a).is_none());
        assert_eq!(p.n_alive, 2);
    }

    #[test]
    fn formation_slots_spread() {
        assert_eq!(formation_offset(0, 0), (0.0, 0.0));
        let (x, y) = formation_offset(1, 5);
        assert!(x != 0.0 && y > 0.0);
        let (lx, ly) = formation_offset(2, 12);
        assert!(ly > 0.0 && lx.abs() <= 40.0);
    }

    #[test]
    fn biomes_consistent() {
        assert!(Biome::Deep.blocks());
        assert!(!Biome::Grass.blocks());
        assert!(Biome::Fresh.is_water());
        assert!(Struct::Wall.blocks_walk());
        assert!(!Struct::Road.blocks_walk());
    }
}
