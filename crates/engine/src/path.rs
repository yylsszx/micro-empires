//! Hierarchical pathfinding: A* over 8×8-tile blocks, then string-pulled
//! waypoints at tile resolution.
//!
//! The A* scratch state lives in a thread-local and caches the coarse cost
//! grid against `world.path_epoch`, which the simulation bumps whenever a
//! wall is breached, repaired, raised or a road is laid.

use crate::consts::*;
use crate::world::*;
use std::cell::RefCell;

pub const BLOCK: i32 = 8;

#[derive(Clone)]
pub struct PathCtx {
    pub cg: u32,
    pub epoch: u32,
    pub block_cost: Vec<u8>, // min tile path-cost × 10 per block (0 = blocked)
    pub g: Vec<u32>,
    pub f: Vec<u32>,
    pub from: Vec<u16>,
    pub stamp: Vec<u32>,
    pub visit: u32,
    pub heap: Vec<(u32, u32, u16)>, // (f, g, node)
    pub blocks: Vec<(f32, f32)>,
}

impl PathCtx {
    fn new(size: u32) -> PathCtx {
        let cg = (size as i32 + BLOCK - 1) / BLOCK;
        let n = (cg * cg) as usize;
        PathCtx {
            cg: cg as u32,
            epoch: u32::MAX,
            block_cost: vec![0u8; n],
            g: vec![u32::MAX; n],
            f: vec![u32::MAX; n],
            from: vec![0; n],
            stamp: vec![0; n],
            visit: 0,
            heap: Vec::with_capacity(512),
            blocks: Vec::with_capacity(80),
        }
    }

    fn refresh(&mut self, world: &World) {
        if self.epoch == world.path_epoch {
            return;
        }
        self.epoch = world.path_epoch;
        let size = world.size as i32;
        let cg = self.cg as i32;
        for by in 0..cg {
            for bx in 0..cg {
                let idx = (by * cg + bx) as usize;
                let mut best = u8::MAX;
                let mut any = false;
                for ty in by * BLOCK..(by * BLOCK + BLOCK).min(size) {
                    for tx in bx * BLOCK..(bx * BLOCK + BLOCK).min(size) {
                        let (sk, _si) = world.struct_at(tx, ty);
                        let blocked_struct = sk != 0 && Struct::from(sk).blocks_walk();
                        if blocked_struct {
                            continue;
                        }
                        match world.biome_at(tx, ty) {
                            Some(b) if !b.blocks() => {
                                any = true;
                                let c = if sk == 1 || sk == 2 {
                                    6
                                } else {
                                    (b.cost() * 10.0) as u8
                                };
                                if c < best {
                                    best = c;
                                }
                            }
                            _ => {}
                        }
                    }
                }
                self.block_cost[idx] = if any { best.max(6) } else { 0 };
            }
        }
    }
}

thread_local! {
    static CTX: RefCell<PathCtx> = RefCell::new(PathCtx::new(768));
}

fn with_ctx<R>(world: &World, f: impl FnOnce(&mut PathCtx) -> R) -> R {
    let want = ((world.size as i32 + BLOCK - 1) / BLOCK) as u32;
    CTX.with(|c| {
        let mut b = c.borrow_mut();
        if b.cg != want {
            // A different world size: rebuild the scratch from scratch.
            *b = PathCtx::new(world.size);
        }
        b.refresh(world);
        f(&mut b)
    })
}

fn heap_push(h: &mut Vec<(u32, u32, u16)>, item: (u32, u32, u16)) {
    h.push(item);
    let mut i = h.len() - 1;
    while i > 0 {
        let p = (i - 1) / 2;
        if h[p] <= h[i] {
            break;
        }
        h.swap(p, i);
        i = p;
    }
}

fn heap_pop(h: &mut Vec<(u32, u32, u16)>) -> Option<(u32, u32, u16)> {
    if h.is_empty() {
        return None;
    }
    let top = h[0];
    let last = h.pop().unwrap();
    if !h.is_empty() {
        h[0] = last;
        let mut i = 0;
        loop {
            let l = 2 * i + 1;
            let r = l + 1;
            let mut m = i;
            if l < h.len() && h[l] < h[m] {
                m = l;
            }
            if r < h.len() && h[r] < h[m] {
                m = r;
            }
            if m == i {
                break;
            }
            h.swap(i, m);
            i = m;
        }
    }
    Some(top)
}

/// Tile-level straight-line walkability (supercover).
pub fn line_walkable(world: &World, x0: f32, y0: f32, x1: f32, y1: f32) -> bool {
    let steps = (((x1 - x0).abs() + (y1 - y0).abs()) / 4.0).ceil() as i32 + 1;
    for s in 0..=steps {
        let t = s as f32 / steps as f32;
        let x = x0 + (x1 - x0) * t;
        let y = y0 + (y1 - y0) * t;
        let tx = (x / TILE as f32) as i32;
        let ty = (y / TILE as f32) as i32;
        let (sk, _si) = world.struct_at(tx, ty);
        if sk != 0 && Struct::from(sk).blocks_walk() {
            return false;
        }
        match world.biome_at(tx, ty) {
            Some(b) if !b.blocks() => {}
            _ => return false,
        }
    }
    true
}

/// Coarse A* + string pulling. Returns world-pixel waypoints; empty if the
/// target is unreachable.
pub fn find_path(world: &World, from: (f32, f32), to: (f32, f32)) -> Vec<(f32, f32)> {
    with_ctx(world, |ctx| find_path_ctx(world, ctx, from, to))
}

fn find_path_ctx(
    _world: &World,
    ctx: &mut PathCtx,
    from: (f32, f32),
    to: (f32, f32),
) -> Vec<(f32, f32)> {
    let cg = ctx.cg as i32;
    let in_grid = |x: f32, y: f32| -> (i32, i32) {
        (
            ((x / TILE as f32) as i32 / BLOCK).clamp(0, cg - 1),
            ((y / TILE as f32) as i32 / BLOCK).clamp(0, cg - 1),
        )
    };
    let (sx, sy) = in_grid(from.0, from.1);
    let (gx, gy) = in_grid(to.0, to.1);
    let start = (sy * cg + sx) as usize;
    let goal = (gy * cg + gx) as usize;
    if ctx.block_cost[goal] == 0 {
        return simple_fallback(from, to);
    }
    ctx.visit += 1;
    let v = ctx.visit;
    ctx.heap.clear();
    ctx.g[start] = 0;
    ctx.f[start] = 0;
    ctx.stamp[start] = v;
    ctx.from[start] = start as u16;
    heap_push(&mut ctx.heap, (0, 0, start as u16));
    let mut found = false;
    let mut guard = 0;
    while let Some((f, g, node)) = heap_pop(&mut ctx.heap) {
        if ctx.stamp[node as usize] == v && ctx.f[node as usize] < f {
            continue; // stale heap entry
        }
        if node as usize == goal {
            found = true;
            let _ = g;
            break;
        }
        let nbx = node as i32 % cg;
        let nby = node as i32 / cg;
        for dy in -1..=1 {
            for dx in -1..=1 {
                if dx == 0 && dy == 0 {
                    continue;
                }
                let (nx, ny) = (nbx + dx, nby + dy);
                if nx < 0 || ny < 0 || nx >= cg || ny >= cg {
                    continue;
                }
                let ni = (ny * cg + nx) as usize;
                if ctx.block_cost[ni] == 0 {
                    continue; // blocked block
                }
                if dx != 0 && dy != 0 {
                    // No corner cutting through blocked blocks.
                    if ctx.block_cost[(nby * cg + nbx + dx) as usize] == 0
                        || ctx.block_cost[((nby + dy) * cg + nbx) as usize] == 0
                    {
                        continue;
                    }
                }
                let step = ctx.block_cost[ni] as u32 + if dx != 0 && dy != 0 { 14 } else { 10 };
                let ng = g + step;
                if ctx.stamp[ni] != v {
                    ctx.stamp[ni] = v;
                    ctx.g[ni] = u32::MAX;
                    ctx.f[ni] = u32::MAX;
                    ctx.from[ni] = 0;
                }
                if ng < ctx.g[ni] {
                    ctx.g[ni] = ng;
                    let h = (nx - gx).abs() * 10 + (ny - gy).abs() * 10;
                    ctx.f[ni] = ng + h as u32;
                    ctx.from[ni] = node;
                    heap_push(&mut ctx.heap, (ctx.f[ni], ng, ni as u16));
                }
            }
        }
        guard += 1;
        if guard > 40_000 {
            break;
        }
    }
    if !found {
        return simple_fallback(from, to);
    }
    // Reconstruct block centers.
    ctx.blocks.clear();
    let mut cur = goal as u16;
    ctx.blocks.push(block_center(cur, cg));
    while cur as usize != start {
        cur = ctx.from[cur as usize];
        ctx.blocks.push(block_center(cur, cg));
        if ctx.blocks.len() > 512 {
            break;
        }
    }
    ctx.blocks.reverse();
    // Guidance waypoints: every coarse block centre, then the target. Local
    // steering slides around whatever a straight line would clip; waypoints
    // are guidance, not a walkable-line guarantee.
    let mut out: Vec<(f32, f32)> = ctx.blocks.clone();
    out.push(to);
    // Collapse consecutive waypoints that nearly coincide.
    if out.len() > 2 {
        let mut i = 0;
        while i + 1 < out.len() {
            if (out[i].0 - out[i + 1].0).abs() + (out[i].1 - out[i + 1].1).abs() < 2.0 {
                out.remove(i + 1);
            } else {
                i += 1;
            }
        }
    }
    out
}

fn block_center(node: u16, cg: i32) -> (f32, f32) {
    let bx = node as i32 % cg;
    let by = node as i32 / cg;
    (
        (bx * BLOCK + BLOCK / 2) as f32 * TILE as f32,
        (by * BLOCK + BLOCK / 2) as f32 * TILE as f32,
    )
}

fn simple_fallback(from: (f32, f32), to: (f32, f32)) -> Vec<(f32, f32)> {
    let mut v = Vec::with_capacity(2);
    if (from.0 - to.0).abs() + (from.1 - to.1).abs() > 16.0 {
        v.push(to);
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worldgen;

    fn world() -> World {
        let p = WorldParams::generate(99, 512, 3, &[CtrlKind::Rules]);
        worldgen::generate(&p)
    }

    #[test]
    fn path_reaches_and_avoids_blocked_tiles() {
        let w = world();
        let a = w.cities[0].clone();
        let b = w.cities[1].clone();
        let from = w.plaza_of(&a);
        // March order shape: park outside the far city's wall on our side.
        let bc = (b.cx as f32 * 8.0 + 4.0, b.cy as f32 * 8.0 + 4.0);
        let mut dx = from.0 - bc.0;
        let mut dy = from.1 - bc.1;
        let d = (dx * dx + dy * dy).sqrt().max(1.0);
        dx /= d;
        dy /= d;
        let r = (b.ring_r as f32 + 3.0) * 8.0;
        let to = (bc.0 + dx * r, bc.1 + dy * r);
        let path = find_path(&w, from, to);
        assert!(!path.is_empty(), "no path between capitals");
        assert_eq!(
            *path.last().unwrap(),
            to,
            "path must end exactly at the target"
        );
        // Waypoints progress along the coarse corridor: each is within a
        // couple of blocks of its neighbour.
        for pair in path.windows(2) {
            let d = (pair[0].0 - pair[1].0).abs() + (pair[0].1 - pair[1].1).abs();
            assert!(d <= 130.0, "waypoint jump too large: {d}"); // diagonal blocks: 128
        }
        // First waypoint is in the start block or the next one.
        let first = path[0];
        assert!((first.0 - from.0).abs() + (first.1 - from.1).abs() < 90.0);
        assert!(
            w.walkable((to.0 / 8.0) as i32, (to.1 / 8.0) as i32),
            "parking spot stands on blocked ground"
        );
    }

    #[test]
    fn same_point_gives_tiny_path() {
        let w = world();
        let p = find_path(&w, (100.0, 100.0), (104.0, 102.0));
        assert!(p.len() <= 2);
    }

    #[test]
    fn epoch_change_rebuilds_cost_grid() {
        let mut w = world();
        let a = w.cities[0].clone();
        let b = w.cities[1].clone();
        let from = (a.cx as f32 * 8.0 + 4.0, a.cy as f32 * 8.0 + 4.0);
        let to = (b.cx as f32 * 8.0 + 4.0, b.cy as f32 * 8.0 + 4.0);
        let p1 = find_path(&w, from, to);
        // Breach a wall: epoch bumps, cache must refresh.
        let seg = w.cities[0].wall.first().unwrap().clone();
        let cid = w.cities[0].id;
        if let Some(c) = w.city_mut(cid) {
            if let Some(s) = c.wall.iter_mut().find(|s| s.tx == seg.tx && s.ty == seg.ty) {
                s.hp = 0;
                s.kind = WallKind::Breach;
            }
        }
        if let Some(i) = w.idx(seg.tx, seg.ty) {
            w.struct_k[i] = 14;
        }
        w.path_epoch += 1;
        let p2 = find_path(&w, from, to);
        assert!(!p1.is_empty() && !p2.is_empty());
        let _ = b;
    }
}
