// Thin glue between the page and engine.wasm. Every blob goes through the
// shared inbox; every answer is copied out of the outbox immediately.

export class Engine {
  constructor() {
    this.mod = null
    this.mem = null
    this.inboxCap = 0
  }

  async init(url = 'engine.wasm') {
    const { instance } = await WebAssembly.instantiateStreaming(fetch(url), {})
    this.mod = instance.exports
    this.mem = new DataView(this.mod.memory.buffer)
    return this
  }

  get version() {
    return this.mod.w_version()
  }

  writeInbox(bytes) {
    const ptr = this.mod.w_inbox_ptr()
    const need = bytes.length
    // Ensure capacity stays stable during the copy.
    const u8 = new Uint8Array(this.mod.memory.buffer, ptr, need)
    u8.set(bytes)
    return need
  }

  readOutbox() {
    const len = this.mod.w_outbox_len()
    if (!len) return new Uint8Array(0)
    const ptr = this.mod.w_outbox_ptr()
    return new Uint8Array(this.mod.memory.buffer, ptr, len).slice()
  }

  /** Send a JSON command; returns the parsed answer. */
  command(obj) {
    const text = JSON.stringify(obj)
    const len = this.writeInbox(new TextEncoder().encode(text))
    this.mod.w_command(len)
    const out = this.readOutbox()
    const txt = new TextDecoder().decode(out)
    try {
      return JSON.parse(txt)
    } catch {
      return { ok: false, error: txt }
    }
  }

  newGame(opts) {
    return this.command({ op: 'new_game', ...opts })
  }

  loadArt(jsonText) {
    // The engine parses the whole art table; wrap it with an op marker.
    const doc = JSON.parse(jsonText)
    doc.op = 'load_art'
    return this.command(doc)
  }

  load(bytes) {
    const len = this.writeInbox(bytes)
    const code = this.mod.w_load(len)
    return { code, answer: this.jsonOut() }
  }

  save() {
    const len = this.mod.w_save_len()
    if (!len) return null
    const ptr = this.mod.w_outbox_ptr()
    return new Uint8Array(this.mod.memory.buffer, ptr, len).slice()
  }

  advance(n) {
    return this.mod.w_advance(n)
  }

  /** Raw draw records: i32 × 4 per record, straight from the draw buffer. */
  frameRecords(view) {
    const count = this.mod.w_frame(view.x, view.y, view.zoom, view.w, view.h)
    if (!count) return []
    const ptr = this.mod.w_draw_ptr()
    const all = new Int32Array(this.mod.memory.buffer, ptr, count * 4)
    return all
  }

  chunk(cx, cy, mode) {
    const len = this.mod.w_chunk(cx, cy, mode)
    if (!len) return null
    const ptr = this.mod.w_chunk_ptr()
    return new Uint8Array(this.mod.memory.buffer, ptr, len).slice()
  }

  minimap(mode) {
    const len = this.mod.w_minimap(mode)
    const ptr = this.mod.w_minimap_ptr()
    const head = this.jsonOut()
    return { dims: head, bytes: new Uint8Array(this.mod.memory.buffer, ptr, len).slice() }
  }

  events(since) {
    this.mod.w_events(since)
    return this.jsonOut()
  }

  select(x, y) {
    this.mod.w_select(x, y)
    return this.jsonOut()
  }

  query(kind, id) {
    this.mod.w_query(kind, id)
    return this.jsonOut()
  }

  world() {
    this.mod.w_world()
    return this.jsonOut()
  }

  stats() {
    this.mod.w_stats()
    return this.jsonOut()
  }

  jsonOut() {
    const out = this.readOutbox()
    if (!out.length) return null
    const txt = new TextDecoder().decode(out)
    try {
      return JSON.parse(txt)
    } catch {
      return { raw: txt }
    }
  }
}
