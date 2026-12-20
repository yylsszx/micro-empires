//! Global tuning constants and stat tables.
//!
//! One tile is 8 world pixels. All distances inside the simulation are in
//! world pixels (f32); all map indices are tiles. Time advances in fixed
//! ticks: `DAY_TICKS` ticks make one in-game day, 90 days a season, 360 days
//! a year.

// ---------------------------------------------------------------- world ----

/// World pixels per tile.
pub const TILE: i32 = 8;
/// Map edge in tiles is one of these (chosen at world creation).
pub const MAP_SIZES: [u32; 3] = [512, 768, 1024];
/// Render/simulation chunk side, in tiles. 1024 / 32 = 32 chunks per axis.
pub const CHUNK: u32 = 32;
/// Neutral / rebel / unowned owner id.
pub const OWNER_NONE: u8 = 255;
/// Hard cap on live nations (excluding the rebel id).
pub const MAX_NATIONS: usize = 12;
/// Soft cap on simulated creatures (units + animals) per world.
pub const MAX_ENTITIES: usize = 30_000;
/// Projectile pool cap.
pub const MAX_PROJECTILES: usize = 4_000;
/// Terrain decor baked per chunk is capped, so chunks stay cheap to rebake.
pub const MAX_DECALS: usize = 512;

// ------------------------------------------------------------- calendar ----

pub const DAY_TICKS: u32 = 240;
pub const SEASON_DAYS: u32 = 90;
pub const YEAR_DAYS: u32 = 360;
pub const START_YEAR: u32 = 1;

pub fn season_of_day(day: u32) -> u32 {
    (day / SEASON_DAYS) % 4
}
pub const SEASON_NAMES: [&str; 4] = ["春", "夏", "秋", "冬"];

// ------------------------------------------------------------- creatures ----

/// Simulation kinds. Ordering is stable: saved games and the sprite table
/// (`web/art/sprites.json`, mirrored by `atlas_ids.rs`) index by these.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Kind {
    // units (fight, belong to armies)
    Sword = 0,
    Spear = 1,
    Archer = 2,
    Cavalry = 3,
    Ram = 4,
    Catapult = 5,
    Settler = 6,
    // animals (ambient ecology)
    Deer = 7,
    Wolf = 8,
    Sheep = 9,
    Cow = 10,
    Horse = 11,
    Chicken = 12,
    Bird = 13,
}

pub const KINDS: [Kind; 14] = [
    Kind::Sword,
    Kind::Spear,
    Kind::Archer,
    Kind::Cavalry,
    Kind::Ram,
    Kind::Catapult,
    Kind::Settler,
    Kind::Deer,
    Kind::Wolf,
    Kind::Sheep,
    Kind::Cow,
    Kind::Horse,
    Kind::Chicken,
    Kind::Bird,
];

pub const KIND_NAMES: [&str; 14] = [
    "剑士",
    "枪兵",
    "弓手",
    "骑兵",
    "冲车",
    "投石机",
    "拓荒队",
    "鹿",
    "狼",
    "羊",
    "牛",
    "马",
    "鸡",
    "鸟",
];

pub struct KindStat {
    pub kind: Kind,
    /// Hit points at full health.
    pub hp: i16,
    /// Damage per successful hit.
    pub atk: i16,
    /// Damage subtracted from incoming hits (floored at 1).
    pub def: i16,
    /// Attack reach in world pixels.
    pub range: f32,
    /// Ticks between attacks.
    pub atk_cd: u8,
    /// World pixels moved per tick at march speed 1.0.
    pub speed: f32,
    /// Morale at full spirit (0..100 scale used everywhere).
    pub morale: u8,
    /// Food consumed per day when fielded.
    pub food: f32,
    /// Gold cost of one recruit.
    pub gold: u16,
    /// Ticks of city production for one recruit.
    pub recruit: u16,
    /// Attack bonus multiplier versus these kinds (index = Kind as usize).
    pub vs: [f32; 14],
    /// True for kinds that fight in armies.
    pub unit: bool,
    /// Projectiles: 0 = melee arc, >0 = flight speed in px/tick (0 also for ram).
    pub proj_speed: f32,
}

const VS_NONE: [f32; 14] = [1.0; 14];

/// Every kind's combat/economy numbers in one table, indexed by `Kind as usize`.
pub const KIND_TABLE: [KindStat; 14] = [
    KindStat {
        kind: Kind::Sword,
        hp: 26,
        atk: 7,
        def: 3,
        range: 9.0,
        atk_cd: 14,
        speed: 0.55,
        morale: 70,
        food: 0.05,
        gold: 14,
        recruit: 260,
        vs: VS_NONE,
        unit: true,
        proj_speed: 0.0,
    },
    KindStat {
        kind: Kind::Spear,
        hp: 24,
        atk: 6,
        def: 5,
        range: 11.0,
        atk_cd: 16,
        speed: 0.5,
        morale: 65,
        food: 0.05,
        gold: 12,
        recruit: 240,
        vs: {
            let mut v = VS_NONE;
            v[Kind::Cavalry as usize] = 1.6;
            v[Kind::Sword as usize] = 0.85;
            v
        },
        unit: true,
        proj_speed: 0.0,
    },
    KindStat {
        kind: Kind::Archer,
        hp: 18,
        atk: 6,
        def: 1,
        range: 44.0,
        atk_cd: 26,
        speed: 0.5,
        morale: 55,
        food: 0.05,
        gold: 16,
        recruit: 300,
        vs: VS_NONE,
        unit: true,
        proj_speed: 3.2,
    },
    KindStat {
        kind: Kind::Cavalry,
        hp: 30,
        atk: 9,
        def: 3,
        range: 10.0,
        atk_cd: 12,
        speed: 1.05,
        morale: 75,
        food: 0.11,
        gold: 34,
        recruit: 520,
        vs: {
            let mut v = VS_NONE;
            v[Kind::Archer as usize] = 1.5;
            v[Kind::Sword as usize] = 1.15;
            v
        },
        unit: true,
        proj_speed: 0.0,
    },
    KindStat {
        kind: Kind::Ram,
        hp: 90,
        atk: 26,
        def: 8,
        range: 12.0,
        atk_cd: 60,
        speed: 0.28,
        morale: 90,
        food: 0.2,
        gold: 90,
        recruit: 900,
        vs: {
            let mut v = VS_NONE;
            // Rams are wall-breakers, poor against creatures.
            let mut i = 0;
            while i < 7 {
                v[i] = 0.4;
                i += 1;
            }
            v
        },
        unit: true,
        proj_speed: 0.0,
    },
    KindStat {
        kind: Kind::Catapult,
        hp: 60,
        atk: 34,
        def: 4,
        range: 78.0,
        atk_cd: 110,
        speed: 0.24,
        morale: 90,
        food: 0.24,
        gold: 120,
        recruit: 1200,
        vs: {
            let mut v = VS_NONE;
            let mut i = 0;
            while i < 7 {
                v[i] = 0.5;
                i += 1;
            }
            v
        },
        unit: true,
        proj_speed: 2.1,
    },
    KindStat {
        kind: Kind::Settler,
        hp: 30,
        atk: 2,
        def: 2,
        range: 8.0,
        atk_cd: 30,
        speed: 0.42,
        morale: 80,
        food: 0.08,
        gold: 60,
        recruit: 700,
        vs: VS_NONE,
        unit: true,
        proj_speed: 0.0,
    },
    KindStat {
        kind: Kind::Deer,
        hp: 10,
        atk: 1,
        def: 0,
        range: 6.0,
        atk_cd: 40,
        speed: 0.95,
        morale: 40,
        food: 0.02,
        gold: 0,
        recruit: 0,
        vs: VS_NONE,
        unit: false,
        proj_speed: 0.0,
    },
    KindStat {
        kind: Kind::Wolf,
        hp: 16,
        atk: 6,
        def: 1,
        range: 8.0,
        atk_cd: 20,
        speed: 0.85,
        morale: 60,
        food: 0.03,
        gold: 0,
        recruit: 0,
        vs: {
            let mut v = VS_NONE;
            v[Kind::Deer as usize] = 1.8;
            v
        },
        unit: false,
        proj_speed: 0.0,
    },
    KindStat {
        kind: Kind::Sheep,
        hp: 8,
        atk: 0,
        def: 0,
        range: 4.0,
        atk_cd: 60,
        speed: 0.3,
        morale: 30,
        food: 0.015,
        gold: 0,
        recruit: 0,
        vs: VS_NONE,
        unit: false,
        proj_speed: 0.0,
    },
    KindStat {
        kind: Kind::Cow,
        hp: 14,
        atk: 0,
        def: 1,
        range: 5.0,
        atk_cd: 60,
        speed: 0.25,
        morale: 30,
        food: 0.02,
        gold: 0,
        recruit: 0,
        vs: VS_NONE,
        unit: false,
        proj_speed: 0.0,
    },
    KindStat {
        kind: Kind::Horse,
        hp: 16,
        atk: 2,
        def: 1,
        range: 7.0,
        atk_cd: 30,
        speed: 1.2,
        morale: 50,
        food: 0.04,
        gold: 0,
        recruit: 0,
        vs: VS_NONE,
        unit: false,
        proj_speed: 0.0,
    },
    KindStat {
        kind: Kind::Chicken,
        hp: 4,
        atk: 0,
        def: 0,
        range: 3.0,
        atk_cd: 90,
        speed: 0.28,
        morale: 20,
        food: 0.005,
        gold: 0,
        recruit: 0,
        vs: VS_NONE,
        unit: false,
        proj_speed: 0.0,
    },
    KindStat {
        kind: Kind::Bird,
        hp: 2,
        atk: 0,
        def: 0,
        range: 3.0,
        atk_cd: 90,
        speed: 1.4,
        morale: 20,
        food: 0.002,
        gold: 0,
        recruit: 0,
        vs: VS_NONE,
        unit: false,
        proj_speed: 0.0,
    },
];

// --------------------------------------------------------------- terrain ----
// Ground palette follows The Human Box's art direction (see
// docs/ART_DIRECTION.md upstream): earthy, muted, stepped sea bands, no neon.

/// [r, g, b] triples, 0..255.
pub type Rgb = [u8; 3];

pub const TERRA_INK: Rgb = [43, 33, 23];
pub const OCEAN: [Rgb; 5] = [
    [19, 43, 64],   // abyss
    [24, 59, 85],   // deep
    [28, 83, 105],  // open
    [36, 113, 127], // shelf
    [66, 151, 144], // shallows
];
pub const OCEAN_SURF: Rgb = [207, 231, 197];
pub const FRESH_WATER: [Rgb; 3] = [
    [40, 92, 105],   // deep
    [49, 118, 125],  // mid
    [104, 164, 144], // edge
];
pub const GRASS: [Rgb; 4] = [
    [88, 124, 67],  // lush
    [116, 145, 78], // base
    [148, 169, 91], // light
    [156, 148, 85], // dry
];
pub const FOREST: [Rgb; 3] = [
    [43, 76, 55],   // dark
    [65, 105, 63],  // mid
    [108, 143, 69], // light
];
pub const SAND: [Rgb; 4] = [
    [205, 181, 136], // light
    [169, 148, 112], // wet
    [199, 164, 104], // desert
    [168, 133, 78],  // dune
];
pub const ROCK: [Rgb; 4] = [
    [176, 164, 139], // lit
    [133, 123, 105], // mid
    [90, 81, 71],    // shade
    [60, 53, 46],    // deep
];
pub const SNOW: [Rgb; 2] = [
    [236, 238, 228], // lit
    [183, 193, 192], // shade
];
/// Single-tone biomes.
pub const SAVANNA: Rgb = [179, 156, 92];
pub const TUNDRA: Rgb = [155, 164, 140];
pub const WETLAND: Rgb = [95, 110, 72];
pub const BADLANDS: Rgb = [168, 97, 62];

/// Road dirt and bridge planks.
pub const ROAD: Rgb = [138, 113, 82];
pub const ROAD_EDGE: Rgb = [113, 90, 64];
pub const BRIDGE: Rgb = [122, 92, 62];

/// The 46-colour Apollo master palette (hex order from The Human Box's
/// `palette.ts`). Index 0 is unused; indices are 1..=46 and stored in
/// `Nation.banner` / sprite frames.
pub const APOLLO: [Rgb; 47] = [
    [0, 0, 0],
    [0x17, 0x20, 0x38],
    [0x21, 0x39, 0x50],
    [0x31, 0x56, 0x74],
    [0x47, 0x88, 0xa1],
    [0x7b, 0xc9, 0xd3],
    [0xc2, 0xeb, 0xe0],
    [0x19, 0x33, 0x2d],
    [0x23, 0x53, 0x44],
    [0x42, 0x78, 0x52],
    [0x78, 0xa4, 0x50],
    [0xb6, 0xd0, 0x6a],
    [0xd0, 0xda, 0x91],
    [0x4d, 0x2b, 0x32],
    [0x70, 0x40, 0x36],
    [0xa8, 0x6b, 0x4d],
    [0xce, 0x95, 0x67],
    [0xe8, 0xbe, 0x88],
    [0xf9, 0xe4, 0xb9],
    [0x34, 0x1c, 0x27],
    [0x60, 0x2c, 0x2c],
    [0x92, 0x49, 0x29],
    [0xc3, 0x72, 0x32],
    [0xed, 0xaa, 0x43],
    [0xff, 0xda, 0x7a],
    [0x24, 0x15, 0x27],
    [0x41, 0x1d, 0x31],
    [0x75, 0x24, 0x38],
    [0xa8, 0x36, 0x39],
    [0xe2, 0x60, 0x3e],
    [0xff, 0x99, 0x56],
    [0x1e, 0x1d, 0x39],
    [0x40, 0x27, 0x51],
    [0x7a, 0x36, 0x7b],
    [0xa2, 0x3e, 0x8c],
    [0xc6, 0x51, 0x97],
    [0xdf, 0x84, 0xa5],
    [0x09, 0x0a, 0x14],
    [0x10, 0x14, 0x1f],
    [0x15, 0x1d, 0x28],
    [0x20, 0x2e, 0x37],
    [0x39, 0x4a, 0x50],
    [0x52, 0x67, 0x71],
    [0x7f, 0x92, 0x96],
    [0xaf, 0xba, 0xb5],
    [0xd5, 0xd7, 0xca],
    [0xfb, 0xf4, 0xdf],
];

/// Nation banner colours mapped from Apollo indices.
pub fn banner_rgb(banner: u8) -> Rgb {
    APOLLO[(banner as usize).min(46)]
}
