//! Chinese naming: nation presets (name, roof tint, banner colours) and
//! deterministic name generators for cities and armies.

use crate::rng::Rng;

/// A nation's fixed identity, chosen at world creation.
pub struct NationPreset {
    pub name: &'static str,
    /// Roof ramp name understood by the sprite pipeline ("tile", "slate",
    /// "moss", "straw", "plum", "copper").
    pub roof: &'static str,
    /// Banner colour: an Apollo palette index 1..46.
    pub banner: u8,
}

/// Ten named presets, ordered so the first N are used when a world asks for
/// fewer nations.
pub const NATION_PRESETS: [NationPreset; 10] = [
    NationPreset {
        name: "玄岚",
        roof: "slate",
        banner: 3,
    }, // blue2
    NationPreset {
        name: "赤焱",
        roof: "tile",
        banner: 29,
    }, // red4
    NationPreset {
        name: "苍梧",
        roof: "moss",
        banner: 10,
    }, // green3
    NationPreset {
        name: "白泽",
        roof: "straw",
        banner: 44,
    }, // grey7
    NationPreset {
        name: "丹霞",
        roof: "copper",
        banner: 23,
    }, // gold3
    NationPreset {
        name: "青丘",
        roof: "plum",
        banner: 11,
    }, // green4
    NationPreset {
        name: "紫渊",
        roof: "tile",
        banner: 33,
    }, // plum3
    NationPreset {
        name: "幽篁",
        roof: "moss",
        banner: 8,
    }, // green2
    NationPreset {
        name: "流沙",
        roof: "straw",
        banner: 22,
    }, // gold2
    NationPreset {
        name: "雪原",
        roof: "slate",
        banner: 4,
    }, // blue3
];

const CITY_PREFIX: [&str; 27] = [
    "云", "霜", "烈", "苍", "丹", "青", "赤", "白", "金", "雪", "风", "雷", "星", "海", "岩", "松",
    "竹", "兰", "梅", "月", "天", "玄", "龙", "凤", "山", "河", "原",
];
const CITY_SUFFIX: [&str; 10] = ["阳", "州", "城", "关", "塞", "渡", "郡", "亭", "京", "里"];

/// A city name: one nature word + one settlement word, e.g. 霜风关.
pub fn city_name(rng: &mut Rng) -> String {
    let p = CITY_PREFIX[rng.usize_below(CITY_PREFIX.len())];
    let s = CITY_SUFFIX[rng.usize_below(CITY_SUFFIX.len())];
    format!("{p}{s}")
}

/// Capital variant, always ends 京 for instant recognition on the map.
pub fn capital_name(rng: &mut Rng) -> String {
    let p = CITY_PREFIX[rng.usize_below(CITY_PREFIX.len())];
    format!("{p}京")
}

const ARMY_ORDINALS: [&str; 12] = [
    "一", "二", "三", "四", "五", "六", "七", "八", "九", "十", "十一", "十二",
];

/// An army name: e.g. 玄岚·第三军 (ordinal is 1-based, capped at 12).
pub fn army_name(nation: &str, ordinal_1_based: usize) -> String {
    let o = ARMY_ORDINALS[ordinal_1_based.saturating_sub(1).min(11)];
    format!("{nation}·第{o}军")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_deterministic() {
        let mut a = Rng::seeded(1);
        let mut b = Rng::seeded(1);
        for _ in 0..50 {
            assert_eq!(city_name(&mut a), city_name(&mut b));
            assert_eq!(capital_name(&mut a), capital_name(&mut b));
        }
    }

    #[test]
    fn army_ordinal_clamps() {
        assert_eq!(army_name("玄岚", 1), "玄岚·第一军");
        assert_eq!(army_name("玄岚", 99), "玄岚·第十二军");
    }

    #[test]
    fn presets_are_unique_named() {
        let mut names: Vec<&str> = NATION_PRESETS.iter().map(|p| p.name).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), NATION_PRESETS.len());
    }
}
