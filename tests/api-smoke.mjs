// Headless integration test: drives engine.wasm exactly like the page does.
//   node tests/api-smoke.mjs
import { readFileSync } from 'node:fs'

const { instance } = await WebAssembly.instantiate(readFileSync(process.argv[2] || 'web/engine.wasm'), {})
const mod = instance.exports
const enc = new TextEncoder()
const dec = new TextDecoder()
const inbox = (text) => {
  const bytes = enc.encode(text)
  const ptr = mod.w_inbox_ptr()
  new Uint8Array(mod.memory.buffer, ptr, bytes.length).set(bytes)
  return bytes.length
}
const out = () => {
  const len = mod.w_outbox_len()
  const ptr = mod.w_outbox_ptr()
  return dec.decode(new Uint8Array(mod.memory.buffer, ptr, len))
}
const cmd = (obj) => {
  mod.w_command(inbox(JSON.stringify(obj)))
  return JSON.parse(out())
}
const fail = (m) => {
  console.error('FAIL:', m)
  process.exit(1)
}

// 1. version + art
if (mod.w_version() !== 1) fail('version')
const art = JSON.parse(readFileSync('web/art/sprites.json', 'utf8'))
art.op = 'load_art'
if (!cmd(art).ok) fail('load_art')

// 2. new game: every control mode present
const r = cmd({ op: 'new_game', seed: 777001, size: 512, name: '冒烟测试', nations: [{ ctrl: 0 }, { ctrl: 1 }, { ctrl: 2 }, { ctrl: 0 }] })
if (!r.ok) fail('new_game: ' + JSON.stringify(r))
const world = JSON.parse((mod.w_world(), out()))
if (world.nations.length !== 4) fail('nation count')
if (world.cities.length !== 4) fail('city count')
if (!world.cities.every((c) => c.ring_r >= 7)) fail('rings')
console.log('world ok:', world.name, 'cities:', world.cities.map((c) => c.name).join('/'))

// 3. advance 3 in-game days
const t0 = Date.now()
for (let i = 0; i < 3 * 240; i++) mod.w_advance(1)
const ms = Date.now() - t0
console.log(`3 days in ${ms}ms (${(720 / ms).toFixed(0)} ticks/s target ≥500)`)
if (ms > 1400) fail('too slow')

// 4. frame draw list
const count = mod.w_frame(0, 0, 1, 480, 270)
const rec = new Int32Array(mod.memory.buffer, mod.w_draw_ptr(), count * 4)
let sprites = 0, labels = 0
for (let i = 0; i < rec.length; i += 4) rec[i] === 1 ? sprites++ : rec[i] === 2 && labels++
console.log(`frame: ${sprites} sprites, ${labels} labels`)
if (sprites < 5) fail('no sprites drawn')

// 5. chunks + minimap + events
const chunk = mod.w_chunk(0, 0, 0)
if (chunk !== 262144) fail('chunk len ' + chunk)
const bytes = new Uint8Array(mod.memory.buffer, mod.w_chunk_ptr(), chunk)
if (!bytes.some((b) => b)) fail('chunk all zero')
mod.w_minimap(1)
const mm = JSON.parse(out())
if (!mm.w) fail('minimap dims')
mod.w_events(0n)
const ev = JSON.parse(out())
if (!ev.events.length) fail('no events')
console.log('chunks/minimap/events ok; first event:', ev.events[0].text)

// 6. selection on a city centre
const cap = world.cities[0]
const hit = JSON.parse((mod.w_select(cap.cx * 8 + 4, cap.cy * 8 + 4), out()))
console.log('select at capital:', hit.type, hit.name || hit.kind_name || '')
if (hit.type === 'none') fail('select')

// 7. controller swap + human order + llm result
if (!cmd({ op: 'set_controller', nation: 0, kind: 2 }).ok) fail('set_controller')
const armies = world.armies.map((a) => a.name)
const order = {
  wars: [], peace: [], accept_peace: [], alliances: [], accept_alliance: [],
  tax: 'high', festival: true,
  recruit: { sword: 1, settler: 1 },
  orders: armies.length ? [{ army: armies[0], task: 'hold' }] : [],
  stance: 'defensive',
}
if (!cmd({ op: 'human_order', nation: 0, answer: order }).ok) fail('human_order')
if (!cmd({ op: 'llm_result', nation: 3, ok: true, text: JSON.stringify(order), latency_ms: 42 }).ok) fail('llm_result')

// 8. save → load → identical fingerprint via continued determinism
const saveLen = mod.w_save_len()
if (!saveLen) fail('save len')
const saveBytes = new Uint8Array(mod.memory.buffer, mod.w_outbox_ptr(), saveLen).slice()
const ptr = mod.w_inbox_ptr()
new Uint8Array(mod.memory.buffer, ptr, saveBytes.length).set(saveBytes)
if (mod.w_load(saveBytes.length) !== 0) fail('load: ' + out())
const a = [], b = []
for (let i = 0; i < 240; i++) { a.push(mod.w_advance(1)) }
// reload and repeat
new Uint8Array(mod.memory.buffer, ptr, saveBytes.length).set(saveBytes)
mod.w_load(saveBytes.length)
for (let i = 0; i < 240; i++) { b.push(mod.w_advance(1)) }
if (JSON.stringify(a) !== JSON.stringify(b)) fail('post-load determinism')
console.log('save/load roundtrip + determinism ok; save size', saveBytes.length, 'bytes')

console.log('\nALL SMOKE TESTS PASSED')
