//! The runtime sprite table: loaded from `web/art/sprites.json` (produced by
//! `scripts/thb-port/port.mjs`), palette-indexed, name-addressed.

use crate::consts::Rgb;
use crate::json::J;
use std::collections::HashMap;

pub struct ArtFrame {
    pub name: String,
    pub w: u16,
    pub h: u16,
    /// Anchor: pixel offset of the ground point (usually bottom-centre).
    pub ax: u16,
    pub ay: u16,
    /// Palette index + 1 per pixel; 0 = transparent.
    pub px: Vec<u8>,
}

pub struct ArtTable {
    pub palette: Vec<Rgb>,
    pub frames: Vec<ArtFrame>,
    by_name: HashMap<String, u32>,
}

fn parse_hex(s: &str) -> Rgb {
    let h = s.trim_start_matches('#');
    if h.len() != 6 {
        return [255, 0, 255];
    }
    let v = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).unwrap_or(255);
    [v(0), v(2), v(4)]
}

impl ArtTable {
    pub fn empty() -> ArtTable {
        ArtTable {
            palette: vec![[0, 0, 0]],
            frames: Vec::new(),
            by_name: HashMap::new(),
        }
    }

    pub fn from_json(v: &J) -> Result<ArtTable, String> {
        let mut palette: Vec<Rgb> = vec![[0, 0, 0]];
        if let Some(p) = v.get("palette").and_then(|x| x.as_arr()) {
            for c in p {
                if let Some(hex) = c.as_str() {
                    palette.push(parse_hex(hex));
                }
            }
        }
        let mut frames = Vec::new();
        let mut by_name = HashMap::new();
        if let Some(fs) = v.get("frames").and_then(|x| x.as_arr()) {
            for f in fs {
                let Some(name) = f.get("name").and_then(|x| x.as_str()) else {
                    continue;
                };
                let w = f
                    .get("w")
                    .and_then(|x| x.as_i64())
                    .unwrap_or(0)
                    .clamp(0, 512) as u16;
                let h = f
                    .get("h")
                    .and_then(|x| x.as_i64())
                    .unwrap_or(0)
                    .clamp(0, 512) as u16;
                let ax = f
                    .get("ax")
                    .and_then(|x| x.as_i64())
                    .unwrap_or(w as i64 / 2)
                    .clamp(0, w as i64) as u16;
                let ay = f
                    .get("ay")
                    .and_then(|x| x.as_i64())
                    .unwrap_or(h as i64)
                    .clamp(0, h as i64) as u16;
                let mut px = Vec::with_capacity(w as usize * h as usize);
                if let Some(arr) = f.get("px").and_then(|x| x.as_arr()) {
                    for p in arr {
                        let idx = p.as_i64().unwrap_or(0).clamp(0, 255) as u8;
                        px.push(idx);
                    }
                }
                if px.len() != w as usize * h as usize {
                    return Err(format!("frame {name}: px length mismatch"));
                }
                by_name.insert(name.to_string(), frames.len() as u32);
                frames.push(ArtFrame {
                    name: name.to_string(),
                    w,
                    h,
                    ax,
                    ay,
                    px,
                });
            }
        }
        if frames.is_empty() {
            return Err("no frames in art".into());
        }
        Ok(ArtTable {
            palette,
            frames,
            by_name,
        })
    }

    pub fn frame_id(&self, name: &str) -> Option<u32> {
        self.by_name.get(name).copied()
    }

    pub fn frame(&self, idx: u32) -> Option<&ArtFrame> {
        self.frames.get(idx as usize)
    }

    /// Blit frame `idx` with its ground anchor at (x, y) into an RGBA buffer.
    pub fn paint(&self, idx: u32, x: i32, y: i32, buf: &mut [u8], bw: i32, bh: i32) {
        let Some(f) = self.frames.get(idx as usize) else {
            return;
        };
        let x0 = x - f.ax as i32;
        let y0 = y - f.ay as i32;
        for row in 0..f.h as i32 {
            let ty = y0 + row;
            if ty < 0 || ty >= bh {
                continue;
            }
            for col in 0..f.w as i32 {
                let p = f.px[row as usize * f.w as usize + col as usize];
                if p == 0 {
                    continue;
                }
                let tx = x0 + col;
                if tx < 0 || tx >= bw {
                    continue;
                }
                let c = self.palette[p as usize % self.palette.len()];
                let o = (ty * bw + tx) as usize * 4;
                buf[o] = c[0];
                buf[o + 1] = c[1];
                buf[o + 2] = c[2];
                buf[o + 3] = 255;
            }
        }
    }

    /// Palette lookup for minimaps and UI (nation banner colours).
    pub fn rgb(&self, idx: u8) -> Rgb {
        self.palette[idx as usize % self.palette.len()]
    }
}

/// Which per-nation sprite variant slot a nation uses (10 presets + grey).
pub fn nation_slot(nid: u8, n_real: u8) -> u8 {
    if nid >= n_real || nid == crate::world::REBEL_ID {
        10
    } else {
        nid.min(9)
    }
}

/// Canonical sprite name for a unit in a given walk/attack frame.
pub fn unit_frame_name(slot: u8, kind: crate::consts::Kind, frame: u8) -> String {
    let k = match kind {
        crate::consts::Kind::Sword => "sword",
        crate::consts::Kind::Spear => "spear",
        crate::consts::Kind::Archer => "archer",
        crate::consts::Kind::Cavalry => "cav",
        crate::consts::Kind::Ram => "ram",
        crate::consts::Kind::Catapult => "catapult",
        crate::consts::Kind::Settler => "settler",
        _ => "sword",
    };
    format!("u{slot}_{k}_{frame}")
}

pub fn animal_frame_name(kind: crate::consts::Kind, frame: u8) -> String {
    let k = match kind {
        crate::consts::Kind::Deer => "deer",
        crate::consts::Kind::Wolf => "wolf",
        crate::consts::Kind::Sheep => "sheep",
        crate::consts::Kind::Cow => "cow",
        crate::consts::Kind::Horse => "horse",
        crate::consts::Kind::Chicken => "chicken",
        crate::consts::Kind::Bird => "bird",
        _ => "deer",
    };
    let lim = if kind == crate::consts::Kind::Bird {
        1
    } else {
        3
    };
    format!("{k}_{}", frame.min(lim))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_from_json_and_paint() {
        let src = r##"{
            "palette": ["#123456", "#abcdef"],
            "frames": [
                {"name":"dot","w":2,"h":2,"ax":1,"ay":2,"px":[0,1,2,0]}
            ]
        }"##;
        let v = crate::json::parse(src.as_bytes()).unwrap();
        let art = ArtTable::from_json(&v).unwrap();
        assert_eq!(art.frame_id("dot"), Some(0));
        let mut buf = [0u8; 4 * 4 * 4];
        art.paint(0, 1, 2, &mut buf, 4, 4);
        // px layout: [trans, #123456, #abcdef, trans] at (0,0),(1,0),(0,1),(1,1)
        let o = (0 * 4 + 1) * 4; // (1,0)
        assert_eq!(&buf[o..o + 3], &[0x12, 0x34, 0x56]);
        let o2 = (1 * 4 + 0) * 4; // (0,1)
        assert_eq!(&buf[o2..o2 + 3], &[0xab, 0xcd, 0xef]);
        let o3 = (1 * 4 + 1) * 4; // (1,1) transparent
        assert_eq!(buf[o3 + 3], 0);
    }

    #[test]
    fn bad_px_rejected() {
        let src = r##"{"palette":["#000000"],"frames":[{"name":"x","w":2,"h":2,"ax":0,"ay":0,"px":[0,1]}]}"##;
        let v = crate::json::parse(src.as_bytes()).unwrap();
        assert!(ArtTable::from_json(&v).is_err());
    }

    #[test]
    fn slots_map_rebels_to_grey() {
        assert_eq!(nation_slot(0, 8), 0);
        assert_eq!(nation_slot(9, 8), 10);
        assert_eq!(nation_slot(254, 8), 10);
    }
}
