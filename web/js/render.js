// Pixel renderer: chunk cache, sprite atlas, draw list execution, minimap.

export class Renderer {
  constructor(canvas, miniCanvas) {
    this.cv = canvas
    this.ctx = canvas.getContext('2d')
    this.mini = miniCanvas
    this.mctx = miniCanvas.getContext('2d')
    this.ctx.imageSmoothingEnabled = false
    this.frames = [] // {name,sx,sy,w,h,ax,ay}
    this.palette = ['#000000']
    this.byName = new Map()
    this.atlas = null
    this.chunks = new Map() // "cx,cy,mode" -> canvas
    this.chunkOrder = []
    this.snow = []
    this.cityNames = new Map()
  }

  setArt(doc, worldDoc) {
    this.palette = doc.palette
    // Shelf-pack all frames into one atlas canvas.
    let x = 0, y = 0, rowH = 0, W = 1024
    const rects = doc.frames.map((f) => ({ f, sx: 0, sy: 0 }))
    for (const r of rects) {
      if (x + r.f.w > W) { x = 0; y += rowH + 1; rowH = 0 }
      r.sx = x; r.sy = y
      x += r.f.w + 1
      rowH = Math.max(rowH, r.f.h)
    }
    const H = y + rowH + 1
    const atlas = document.createElement('canvas')
    atlas.width = W; atlas.height = H
    const ac = atlas.getContext('2d')
    const img = ac.createImageData(W, H)
    const rgb = (hex) => [
      parseInt(hex.slice(1, 3), 16), parseInt(hex.slice(3, 5), 16), parseInt(hex.slice(5, 7), 16),
    ]
    doc.frames.forEach((f, i) => {
      const r = rects[i]
      for (let py = 0; py < f.h; py++)
        for (let px = 0; px < f.w; px++) {
          const p = f.px[py * f.w + px]
          if (!p) continue
          const c = rgb(this.palette[p] || '#ff00ff')
          const o = ((r.sy + py) * W + r.sx + px) * 4
          img.data[o] = c[0]; img.data[o + 1] = c[1]; img.data[o + 2] = c[2]; img.data[o + 3] = 255
        }
      this.frames[i] = { name: f.name, sx: r.sx, sy: r.sy, w: f.w, h: f.h, ax: f.ax, ay: f.ay }
      this.byName.set(f.name, i)
    })
    ac.putImageData(img, 0, 0)
    this.atlas = atlas
    if (worldDoc) this.setWorld(worldDoc)
  }

  setWorld(worldDoc) {
    this.cityNames.clear()
    for (const c of worldDoc.cities) this.cityNames.set(c.id, c.name)
    this.sizePx = worldDoc.size * 8
    this.chunks.clear()
    this.chunkOrder.length = 0
  }

  flagHex(banner) {
    return this.palette[banner] || '#888888'
  }

  chunk(eng, cx, cy, mode) {
    const key = cx + ',' + cy + ',' + mode
    let c = this.chunks.get(key)
    if (c) return c
    const bytes = eng.chunk(cx, cy, mode)
    if (!bytes) return null
    c = document.createElement('canvas')
    c.width = 256; c.height = 256
    c.getContext('2d').putImageData(new ImageData(new Uint8ClampedArray(bytes), 256, 256), 0, 0)
    this.chunks.set(key, c)
    this.chunkOrder.push(key)
    if (this.chunkOrder.length > 128) {
      const drop = this.chunkOrder.splice(0, this.chunkOrder.length - 128)
      for (const k of drop) this.chunks.delete(k)
    }
    return c
  }

  invalidate(chunks, mapDirty) {
    for (const idx of chunks || []) {
      const n = this.sizePx / 8 / 32 // chunks per side
      const cx = idx % n, cy = Math.floor(idx / n)
      for (const m of [0, 1]) this.chunks.delete(cx + ',' + cy + ',' + m)
    }
    if (mapDirty) this.miniDirty = true
  }

  draw(eng, cam, viewW, viewH, mode, night, selected, season) {
    const ctx = this.ctx
    const Z = cam.zoom
    this.ctx.imageSmoothingEnabled = false
    ctx.fillStyle = '#0b1c2a'
    ctx.fillRect(0, 0, viewW, viewH)
    if (!this.atlas) return
    // Terrain chunks.
    const c0x = Math.floor(cam.x / 256), c1x = Math.floor((cam.x + viewW / Z) / 256)
    const c0y = Math.floor(cam.y / 256), c1y = Math.floor((cam.y + viewH / Z) / 256)
    for (let cy = c0y; cy <= c1y; cy++)
      for (let cx = c0x; cx <= c1x; cx++) {
        const c = this.chunk(eng, cx, cy, mode)
        if (!c) continue
        const sx = (cx * 256 - cam.x) * Z
        const sy = (cy * 256 - cam.y) * Z
        ctx.drawImage(c, 0, 0, 256, 256, sx, sy, 256 * Z, 256 * Z)
      }
    // Sprites + labels from the engine draw list.
    const rec = eng.frameRecords({ x: cam.x, y: cam.y, zoom: Z, w: viewW, h: viewH })
    for (let i = 0; i < rec.length; i += 4) {
      const op = rec[i]
      if (op === 1) {
        const idx = rec[i + 1] & 0xffff
        const flip = (rec[i + 1] >> 16) & 1
        const f = this.frames[idx]
        if (!f) continue
        const dx = rec[i + 2] - f.ax * Z
        const dy = rec[i + 3] - f.ay * Z
        ctx.save()
        if (flip) {
          ctx.translate(rec[i + 2], 0)
          ctx.scale(-1, 1)
          ctx.translate(-rec[i + 2], 0)
        }
        ctx.drawImage(this.atlas, f.sx, f.sy, f.w, f.h, dx, dy, f.w * Z, f.h * Z)
        ctx.restore()
      } else if (op === 2) {
        const id = rec[i + 1]
        const x = rec[i + 2], y = rec[i + 3]
        const name = this.cityNames.get(id) || ''
        if (!name) continue
        ctx.font = '10px monospace'
        ctx.textAlign = 'center'
        ctx.lineWidth = 3
        ctx.strokeStyle = 'rgba(0,0,0,0.75)'
        ctx.strokeText(name, x, y)
        ctx.fillStyle = '#f4e9c8'
        ctx.fillText(name, x, y)
      }
    }
    // Selection ring.
    if (selected && selected.screen) {
      ctx.strokeStyle = '#edaa43'
      ctx.lineWidth = 1
      const { x, y } = selected.screen
      ctx.beginPath()
      ctx.arc(x, y - 6 * Z, 8 * Z, 0, Math.PI * 2)
      ctx.stroke()
    }
    // Night tint + winter snow.
    if (night > 0.02) {
      ctx.fillStyle = `rgba(14,14,44,${(night * 0.38).toFixed(3)})`
      ctx.fillRect(0, 0, viewW, viewH)
    }
    if (season === 3) {
      if (this.snow.length < 50) this.snow.push({ x: Math.random() * viewW, y: -4, v: 0.3 + Math.random() * 0.5 })
      ctx.fillStyle = 'rgba(235,238,228,0.85)'
      for (const s of this.snow) {
        s.y += s.v * 2
        s.x += 0.3
        if (s.y > viewH) { s.y = -4; s.x = Math.random() * viewW }
        ctx.fillRect(s.x | 0, s.y | 0, 1, 2)
      }
    } else if (this.snow.length) this.snow.length = 0
  }

  drawMinimap(eng, mode, cam, viewW, viewH) {
    if (this.miniDirty || !this.miniDrawn || this.miniMode !== mode) {
      const { dims, bytes } = eng.minimap(mode)
      if (dims && dims.w) {
        this.mini.width = dims.w
        this.mini.height = dims.h
        this.mctx.putImageData(new ImageData(new Uint8ClampedArray(bytes), dims.w, dims.h), 0, 0)
        this.miniDrawn = true
        this.miniMode = mode
        this.miniDirty = false
      }
    }
    const k = this.mini.width / (this.sizePx / 8)
    this.mctx.strokeStyle = '#edaa43'
    this.mctx.lineWidth = 1
    this.mctx.strokeRect(
      (cam.x / 8) * k, (cam.y / 8) * k,
      (viewW / cam.zoom / 8) * k, (viewH / cam.zoom / 8) * k,
    )
  }
}
