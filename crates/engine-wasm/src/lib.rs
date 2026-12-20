//! The WebAssembly C-ABI surface. All blobs pass through one shared inbox
//! (JS writes bytes at `w_inbox_ptr`, then calls `w_inbox_*`); every query
//! answer lands in one outbox read back with `w_outbox_ptr/len` right after
//! the call. Single-threaded by contract.

use engine::art::ArtTable;
use engine::json::{parse, write, J};
use engine::render;
use engine::world::{CtrlKind, World};
use std::cell::RefCell;

struct Host {
    world: Option<World>,
    art: ArtTable,
    inbox: Vec<u8>,
    out: Vec<u8>,
    // Frame scratch.
    draw: Vec<i32>,
    mini: Vec<u8>,
    chunk: Vec<u8>,
    last_chunk: (u32, u32, u8),
}

thread_local! {
    static H: RefCell<Host> = RefCell::new(Host {
        world: None,
        art: ArtTable::empty(),
        inbox: Vec::with_capacity(1 << 24),
        out: Vec::with_capacity(1 << 18),
        draw: Vec::with_capacity(1 << 14),
        mini: Vec::with_capacity(256 * 256 * 4),
        chunk: vec![0u8; 256 * 256 * 4],
        last_chunk: (u32::MAX, u32::MAX, 255),
    });
}

fn with<R>(f: impl FnOnce(&mut Host) -> R) -> R {
    H.with(|h| f(&mut h.borrow_mut()))
}

fn set_out(bytes: &[u8]) {
    with(|h| {
        h.out.clear();
        h.out.extend_from_slice(bytes);
    });
}

#[no_mangle]
pub extern "C" fn w_version() -> u32 {
    engine::VERSION
}

#[no_mangle]
pub extern "C" fn w_inbox_ptr() -> *mut u8 {
    with(|h| {
        // A fixed 16 MiB window the JS side writes into; length always covers
        // it so `[..len]` slicing is safe for any len ≤ 16 MiB (covers 1024²
        // saves plus the art table with headroom).
        if h.inbox.len() != 1 << 24 {
            h.inbox.clear();
            h.inbox.resize(1 << 24, 0);
        }
        h.inbox.as_mut_ptr()
    })
}

#[no_mangle]
pub extern "C" fn w_outbox_ptr() -> *const u8 {
    with(|h| h.out.as_ptr())
}

#[no_mangle]
pub extern "C" fn w_outbox_len() -> u32 {
    with(|h| h.out.len() as u32)
}

/// Binary save placed at the inbox.
#[no_mangle]
pub extern "C" fn w_load(len: u32) -> u32 {
    let bytes = with(|h| {
        if len as usize > h.inbox.len() {
            Vec::new()
        } else {
            h.inbox[..len as usize].to_vec()
        }
    });
    if bytes.is_empty() {
        set_out(
            br#"{"ok":false,"error":"save larger than inbox"}"#
                .to_vec()
                .as_slice(),
        );
        return 1;
    }
    match engine::saveload::load(&bytes) {
        Ok(w) => {
            with(|h| {
                h.world = Some(w);
                h.out.clear();
                h.out
                    .extend_from_slice(&engine::saveload::save(h.world.as_ref().unwrap()));
            });
            0
        }
        Err(e) => {
            set_out(format!("{{\"ok\":false,\"error\":{}}}", escape(&e)).as_bytes());
            1
        }
    }
}

#[no_mangle]
pub extern "C" fn w_save_len() -> u32 {
    with(|h| match h.world.as_ref() {
        Some(w) => {
            let bytes = engine::saveload::save(w);
            h.out.clear();
            h.out.extend_from_slice(&bytes);
            h.out.len() as u32
        }
        None => 0,
    })
}

fn escape(s: &str) -> String {
    let j = J::str(s);
    write(&j)
}

/// One JSON command. Returns 0 ok, 1 error (message in outbox).
#[no_mangle]
pub extern "C" fn w_command(len: u32) -> u32 {
    let bytes = with(|h| h.inbox[..(len as usize).min(h.inbox.len())].to_vec());
    let cmd = match parse(&bytes) {
        Ok(v) => v,
        Err(e) => {
            set_out(format!("{{\"ok\":false,\"error\":\"bad json @{:?}\"}}", e.at).as_bytes());
            return 1;
        }
    };
    let op = cmd
        .get("op")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    match op.as_str() {
        "new_game" => {
            let seed = cmd.get("seed").and_then(|x| x.as_i64()).unwrap_or(20261221) as u64;
            let size = cmd.get("size").and_then(|x| x.as_i64()).unwrap_or(1024) as u32;
            let n = cmd
                .get("nations")
                .and_then(|x| x.as_arr())
                .map(|a| a.len())
                .unwrap_or(6)
                .clamp(2, 10);
            let mut ctrls = Vec::new();
            for i in 0..n {
                let c = cmd
                    .get("nations")
                    .and_then(|x| x.as_arr())
                    .and_then(|a| a.get(i))
                    .and_then(|x| x.get("ctrl"))
                    .and_then(|x| x.as_i64())
                    .unwrap_or(0);
                ctrls.push(match c {
                    1 => CtrlKind::Neuro,
                    2 => CtrlKind::Llm,
                    _ => CtrlKind::Rules,
                });
            }
            let mut params = engine::world::WorldParams::generate(seed, size, n, &ctrls);
            if let Some(name) = cmd.get("name").and_then(|x| x.as_str()) {
                params.name = name.to_string();
            }
            let w = engine::worldgen::generate(&params);
            with(|h| {
                h.world = Some(w);
            });
            set_out(br#"{"ok":true}"#);
            0
        }
        "load_art" => {
            // The inbox holds sprites.json plus an "op" marker.
            let v = match parse(&bytes) {
                Ok(v) => v,
                Err(e) => {
                    set_out(
                        format!("{{\"ok\":false,\"error\":\"art json @{:?}\"}}", e.at).as_bytes(),
                    );
                    return 1;
                }
            };
            match ArtTable::from_json(&v) {
                Ok(art) => {
                    with(|h| h.art = art);
                    set_out(br#"{"ok":true}"#);
                    0
                }
                Err(e) => {
                    set_out(format!("{{\"ok\":false,\"error\":{}}}", escape(&e)).as_bytes());
                    1
                }
            }
        }
        "set_controller" => {
            let nation = cmd.get("nation").and_then(|x| x.as_i64()).unwrap_or(-1) as u8;
            let kind = cmd.get("kind").and_then(|x| x.as_i64()).unwrap_or(0);
            with(|h| {
                if let Some(w) = h.world.as_mut() {
                    if let Some(n) = w.nations.iter_mut().find(|n| n.id == nation) {
                        n.ctrl = match kind {
                            1 => CtrlKind::Neuro,
                            2 => CtrlKind::Llm,
                            _ => CtrlKind::Rules,
                        };
                        if n.ctrl == CtrlKind::Neuro {
                            let idx = w.nations.iter().position(|x| x.id == nation).unwrap_or(0);
                            if w.brains.get(idx).map(|b| b.is_none()) != Some(false) {
                                if w.brains.len() <= idx {
                                    w.brains.resize(idx + 1, None);
                                }
                                w.brains[idx] = Some(engine::brain::NeuroState::new(&mut w.rng));
                            }
                        }
                    }
                }
            });
            set_out(br#"{"ok":true}"#);
            0
        }
        "config_llm" => {
            let nation = cmd.get("nation").and_then(|x| x.as_i64()).unwrap_or(-1) as u8;
            with(|h| {
                if let Some(w) = h.world.as_mut() {
                    if let Some(n) = w.nations.iter_mut().find(|n| n.id == nation) {
                        let c = &mut n.llm;
                        if let Some(v) = cmd.get("mode").and_then(|x| x.as_i64()) {
                            c.mode = v.clamp(0, 1) as u8;
                        }
                        if let Some(v) = cmd.get("url").and_then(|x| x.as_str()) {
                            c.url = v.to_string();
                        }
                        if let Some(v) = cmd.get("model").and_then(|x| x.as_str()) {
                            c.model = v.to_string();
                        }
                        if let Some(v) = cmd.get("key").and_then(|x| x.as_str()) {
                            c.key = v.to_string(); // RAM only, never saved
                        }
                        if let Some(v) = cmd.get("temperature").and_then(|x| x.as_f64()) {
                            c.temperature = v.clamp(0.0, 2.0) as f32;
                        }
                        if let Some(v) = cmd.get("calls_per_day").and_then(|x| x.as_i64()) {
                            c.calls_per_day = v.clamp(0, 3) as u8;
                        }
                        if let Some(v) = cmd.get("timeout").and_then(|x| x.as_i64()) {
                            c.timeout_secs = v.clamp(2, 120) as u8;
                        }
                    }
                }
            });
            set_out(br#"{"ok":true}"#);
            0
        }
        "llm_result" => {
            let nation = cmd.get("nation").and_then(|x| x.as_i64()).unwrap_or(-1) as u8;
            let ok = cmd.get("ok").and_then(|x| x.as_bool()).unwrap_or(false);
            let text = cmd
                .get("text")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string();
            let latency = cmd.get("latency_ms").and_then(|x| x.as_i64()).unwrap_or(0) as u32;
            with(|h| {
                if let Some(w) = h.world.as_mut() {
                    engine::controllers::ingest_llm_result(w, nation, ok, &text, latency);
                }
            });
            set_out(br#"{"ok":true}"#);
            0
        }
        "human_order" => {
            // Player override: same schema as an LLM answer.
            let nation = cmd.get("nation").and_then(|x| x.as_i64()).unwrap_or(-1) as u8;
            let answer = cmd.get("answer").cloned().unwrap_or(J::Null);
            with(|h| {
                if let Some(w) = h.world.as_mut() {
                    let plan = engine::controllers::plan_from_llm_json(w, &answer);
                    engine::controllers::apply_plan(w, nation, plan, "玩家");
                }
            });
            set_out(br#"{"ok":true}"#);
            0
        }
        "brain_reset" => {
            let nation = cmd.get("nation").and_then(|x| x.as_i64()).unwrap_or(-1) as u8;
            with(|h| {
                if let Some(w) = h.world.as_mut() {
                    let idx = w.nations.iter().position(|n| n.id == nation).unwrap_or(0);
                    if w.brains.len() <= idx {
                        w.brains.resize(idx + 1, None);
                    }
                    w.brains[idx] = Some(engine::brain::NeuroState::new(&mut w.rng));
                }
            });
            set_out(br#"{"ok":true}"#);
            0
        }
        _ => {
            set_out(br#"{"ok":false,"error":"unknown op"}"#);
            1
        }
    }
}

/// Advance `n` ticks (bounded). Returns ticks run.
#[no_mangle]
pub extern "C" fn w_advance(n: u32) -> u32 {
    let n = n.min(256);
    with(|h| {
        let Some(w) = h.world.as_mut() else { return 0 };
        let mut ran = 0u32;
        for _ in 0..n {
            engine::sim::tick(w);
            ran += 1;
        }
        ran
    })
}

/// Build the draw list for a view. Answer: outbox = count, buffer at
/// `w_draw_ptr`, stride 4 × i32.
#[no_mangle]
pub extern "C" fn w_frame(vx: f32, vy: f32, zoom: u32, vw: u32, vh: u32) -> u32 {
    let view = render::View {
        x: vx,
        y: vy,
        zoom: zoom.clamp(1, 4) as u8,
        w: vw,
        h: vh,
    };
    with(|h| {
        let Some(w) = h.world.as_ref() else { return 0 };
        render::frame(w, &h.art, &view, &mut h.draw);
        h.out.clear();
        h.out
            .extend_from_slice(&(h.draw.len() as u32).to_le_bytes());
        h.draw.len() as u32
    })
}

#[no_mangle]
pub extern "C" fn w_draw_ptr() -> *const i32 {
    with(|h| h.draw.as_ptr())
}

/// Bake chunk (cx, cy) at mode. Answer length is always 256*256*4 at
/// `w_chunk_ptr`.
#[no_mangle]
pub extern "C" fn w_chunk(cx: u32, cy: u32, mode: u32) -> u32 {
    with(|h| {
        let Some(w) = h.world.as_ref() else { return 0 };
        let n = w.size / engine::consts::CHUNK;
        if cx >= n || cy >= n {
            return 0;
        }
        render::chunk_pixels(w, &h.art, cx, cy, mode.clamp(0, 1) as u8, &mut h.chunk);
        h.last_chunk = (cx, cy, mode as u8);
        h.chunk.len() as u32
    })
}

#[no_mangle]
pub extern "C" fn w_chunk_ptr() -> *const u8 {
    with(|h| h.chunk.as_ptr())
}

#[no_mangle]
pub extern "C" fn w_minimap(mode: u32) -> u32 {
    with(|h| {
        let Some(w) = h.world.as_ref() else { return 0 };
        let (sw, sh) = render::minimap_pixels(w, mode.clamp(0, 1) as u8, &mut h.mini);
        let head = format!("{{\"w\":{sw},\"h\":{sh}}}");
        h.out.clear();
        h.out.extend_from_slice(head.as_bytes());
        h.mini.len() as u32
    })
}

#[no_mangle]
pub extern "C" fn w_minimap_ptr() -> *const u8 {
    with(|h| h.mini.as_ptr())
}

/// Events + llm outbox + dirty bookkeeping since a sequence number.
#[no_mangle]
pub extern "C" fn w_events(since: u64) -> u32 {
    let (events, llm, dirty, map_dirty): (Vec<J>, Vec<J>, Vec<u32>, bool) = with(|h| {
        let Some(w) = h.world.as_mut() else {
            return (vec![], vec![], vec![], false);
        };
        let events: Vec<J> = w
            .events
            .ring
            .iter()
            .filter(|e| e.seq > since)
            .map(|e| {
                J::obj(vec![
                    ("seq", J::int(e.seq as i64)),
                    ("day", J::int(e.day)),
                    ("sev", J::int(e.sev)),
                    ("text", J::str(e.text.clone())),
                ])
            })
            .collect();
        let out = std::mem::take(&mut w.llm_outbox);
        let llm: Vec<J> = out
            .into_iter()
            .map(|(nation, payload)| {
                J::obj(vec![
                    ("nation", J::int(nation)),
                    ("payload", J::str(payload)),
                ])
            })
            .collect();
        let dirty = std::mem::take(&mut w.dirty_chunks);
        let map_dirty = w.map_dirty;
        w.map_dirty = false;
        (events, llm, dirty, map_dirty)
    });
    let doc = J::obj(vec![
        ("events", J::arr(events)),
        ("llm", J::arr(llm)),
        (
            "chunks",
            J::arr(dirty.iter().map(|&c| J::int(c as i64)).collect()),
        ),
        ("map", J::Bool(map_dirty)),
    ]);
    let s = write(&doc);
    set_out(s.as_bytes());
    0
}

macro_rules! query {
    ($name:ident, $body:expr) => {
        #[no_mangle]
        pub extern "C" fn $name() -> u32 {
            let s: String = with(|h| match h.world.as_ref() {
                Some(w) => $body(w),
                None => r#"{"type":"none"}"#.to_string(),
            });
            set_out(s.as_bytes());
            0
        }
    };
}

query!(w_world, |w: &World| write(&render::world_json(w)));
query!(w_stats, |w: &World| write(&render::stats_json(w)));

#[no_mangle]
pub extern "C" fn w_select(x: f32, y: f32) -> u32 {
    let s = with(|h| match h.world.as_ref() {
        Some(w) => write(&render::select(w, x, y)),
        None => r#"{"type":"none"}"#.to_string(),
    });
    set_out(s.as_bytes());
    0
}

/// Generic per-id queries: w_query(kind, id).
#[no_mangle]
pub extern "C" fn w_query(kind: u32, id: u32) -> u32 {
    let s = with(|h| match h.world.as_ref() {
        Some(w) => {
            let j = match kind {
                0 => render::city_json(w, id as u16),
                1 => render::army_json(w, id as u16),
                2 => render::nation_json(w, id as u8),
                3 => engine::controllers::build_digest(w, id as u8),
                _ => J::obj(vec![("type", J::str("none"))]),
            };
            write(&j)
        }
        None => r#"{"type":"none"}"#.to_string(),
    });
    set_out(s.as_bytes());
    0
}
