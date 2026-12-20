// Boot, game loop, input, autosave.

import { Engine } from './api.js'
import { Renderer } from './render.js'
import * as save from './save.js'
import { handleOutbox } from './llm.js'
import {
  buildNewGameDialog, nationList, openLlmDialog, openTakeover, pushTicker,
  setDate, showInfo, toast, llmCfg,
} from './ui.js'

const VW = 480
const VH = 270
const VIEW = document.getElementById('view')
const eng = new Engine()
eng.renderer = null

const state = {
  cam: { x: 0, y: 0, zoom: 1 },
  speed: 1,
  mode: 0,
  selected: null,
  selNation: null,
  follow: null,
  lastSeq: 0,
  acc: 0,
  lastT: 0,
  lastDay: 0,
  worldDoc: null,
  night: 0,
}

function fitCanvas() {
  const stage = document.getElementById('stage')
  const s = Math.max(2, Math.floor(Math.min(stage.clientWidth / VW, stage.clientHeight / VH)))
  VIEW.width = VW
  VIEW.height = VH
  VIEW.style.width = VW * s + 'px'
  VIEW.style.height = VH * s + 'px'
}

function centerOn(x, y) {
  state.cam.x = x - VW / 2 / state.cam.zoom
  state.cam.y = y - VH / 2 / state.cam.zoom
}

async function boot() {
  await eng.init('engine.wasm')
  fitCanvas()
  window.addEventListener('resize', fitCanvas)
  const art = await (await fetch('art/sprites.json')).text()
  if (!eng.loadArt(art).ok) {
    toast('美术表加载失败', true)
    return
  }
  eng.renderer = new Renderer(VIEW, document.getElementById('minimap'))
  state.artDoc = JSON.parse(art)
  buildNewGameDialog(startWorld)
  document.getElementById('btn-help').onclick = () => document.getElementById('dlg-help').showModal()
  document.getElementById('btn-mode').onclick = toggleMode
  bindSpeed()
  bindInput()
  bindSaveButtons()
  // Prefer an autosave over a fresh world.
  const auto = await save.get('auto')
  if (auto && auto.bytes) {
    const r = eng.load(auto.bytes)
    if (!r.code) {
      onWorldLoaded()
      toast('已恢复自动存档')
      return
    }
  }
  document.getElementById('dlg-new').showModal()
}

function startWorld(opts) {
  eng.newGame(opts)
  onWorldLoaded()
  const w = state.worldDoc
  const cap = w.cities[0]
  if (cap) centerOn(cap.cx * 8, cap.cy * 8)
  toast(`《${w.name}》苏醒：${w.nations.length} 个国度登上舞台`)
}

function onWorldLoaded() {
  state.worldDoc = eng.world()
  if (state.artDoc) eng.renderer.setArt(state.artDoc, state.worldDoc)
  state.lastSeq = 0
  state.lastDay = state.worldDoc.day
  document.getElementById('ticker-inner').textContent = ''
  state.selNation = null
  state.selected = null
  refreshNations()
}

function refreshNations() {
  if (!state.worldDoc) return
  nationList(eng, state.worldDoc, state.selNation, (id) => {
    state.selNation = id
    const doc = eng.query(2, id)
    const w = eng.world()
    const actions = [
      { id: 'rules', label: '规则', run: () => switchCtrl(id, 0) },
      { id: 'neuro', label: '网络', run: () => switchCtrl(id, 1) },
      { id: 'llmc', label: 'LLM', run: () => switchCtrl(id, 2) },
      { id: 'cfg', label: '配置LLM', run: () => openLlmDialog(eng, id, doc.name, w.llm || {}) },
      { id: 'take', label: '接管', run: () => openTakeover(eng, id, doc.name, doc) },
    ]
    if (doc.brain) {
      actions.push({ id: 'reset', label: '重置进化', run: () => {
        eng.command({ op: 'brain_reset', nation: id })
        toast('神经网络已重置为随机初代')
      } })
    }
    showInfo(eng, doc, w, actions)
    refreshNations()
  })
}

function switchCtrl(id, kind) {
  eng.command({ op: 'set_controller', nation: id, kind })
  const n = state.worldDoc.nations.find((n) => n.id === id)
  if (n) n.ctrl = kind
  const doc = eng.query(2, id)
  toast(`${doc.name} 改由「${['本地规则', '自进化网络', 'LLM'][kind]}」主导`)
  refreshNations()
}

function toggleMode() {
  state.mode = 1 - state.mode
  eng.renderer.miniDirty = true
  document.getElementById('btn-mode').textContent = state.mode ? '势力' : '地形'
}

function bindSpeed() {
  document.querySelectorAll('#topbar .speedbox button').forEach((b) => {
    b.onclick = () => {
      state.speed = +b.dataset.speed
      document.querySelectorAll('#topbar .speedbox button').forEach((x) => x.classList.toggle('on', x === b))
    }
  })
}

function bindInput() {
  let dragging = null
  VIEW.addEventListener('pointerdown', (e) => {
    dragging = { x: e.clientX, y: e.clientY, camx: state.cam.x, camy: state.cam.y, moved: 0 }
    VIEW.setPointerCapture(e.pointerId)
  })
  VIEW.addEventListener('pointermove', (e) => {
    if (!dragging) return
    const s = VW / VIEW.clientWidth
    const dx = (e.clientX - dragging.x) * s / state.cam.zoom
    const dy = (e.clientY - dragging.y) * s / state.cam.zoom
    dragging.moved = Math.max(dragging.moved, Math.abs(e.clientX - dragging.x) + Math.abs(e.clientY - dragging.y))
    state.cam.x = dragging.camx - dx
    state.cam.y = dragging.camy - dy
    state.follow = null
    VIEW.classList.add('drag')
  })
  VIEW.addEventListener('pointerup', (e) => {
    VIEW.classList.remove('drag')
    if (dragging && dragging.moved < 6) {
      const s = VW / VIEW.clientWidth
      const r = VIEW.getBoundingClientRect()
      const px = (e.clientX - r.left) * s
      const py = (e.clientY - r.top) * s
      const wx = state.cam.x + px / state.cam.zoom
      const wy = state.cam.y + py / state.cam.zoom
      const hit = eng.select(wx, wy)
      state.selected = hit.type !== 'none' ? { ...hit, screen: { x: px, y: py } } : null
      if (hit.type === 'nation' || hit.type === 'army' || hit.type === 'city' || hit.type === 'ent') {
        if (hit.type === 'army') {
          showInfo(eng, hit, state.worldDoc, [])
        } else if (hit.type === 'city') {
          showInfo(eng, hit, state.worldDoc, [])
        } else if (hit.type === 'ent') {
          showInfo(eng, hit, state.worldDoc, [])
        }
      }
    }
    dragging = null
  })
  VIEW.addEventListener('wheel', (e) => {
    e.preventDefault()
    const s = VW / VIEW.clientWidth
    const r = VIEW.getBoundingClientRect()
    const px = (e.clientX - r.left) * s
    const py = (e.clientY - r.top) * s
    const wx = state.cam.x + px / state.cam.zoom
    const wy = state.cam.y + py / state.cam.zoom
    const zi = [1, 2, 4]
    const i = zi.indexOf(state.cam.zoom) + (e.deltaY < 0 ? 1 : -1)
    const z = zi[Math.max(0, Math.min(zi.length - 1, i))]
    state.cam.zoom = z
    state.cam.x = wx - px / z
    state.cam.y = wy - py / z
  }, { passive: false })
  document.getElementById('minimap').addEventListener('pointerdown', (e) => {
    const m = e.currentTarget
    const r = m.getBoundingClientRect()
    const k = state.worldDoc.size / m.width
    centerOn(((e.clientX - r.left) / r.width) * m.width * k * 8, ((e.clientY - r.top) / r.height) * m.height * k * 8)
    state.follow = null
  })
  window.addEventListener('keydown', (e) => {
    if (e.target.tagName === 'INPUT' || e.target.tagName === 'TEXTAREA') return
    if (e.code === 'Space') {
      state.speed = state.speed ? 0 : 1
      document.querySelectorAll('#topbar .speedbox button').forEach((x) => x.classList.toggle('on', +x.dataset.speed === state.speed))
    } else if (e.key === 'm' || e.key === 'M') toggleMode()
    else if (e.key === 'f' || e.key === 'F') state.follow = state.selected
    else if (e.key === 'Escape') { state.selected = null; state.follow = null; showInfo(eng, { type: 'none' }, state.worldDoc, []) }
    else if (e.key === '?') document.getElementById('dlg-help').showModal()
  })
}

function bindSaveButtons() {
  document.getElementById('btn-save').onclick = async () => {
    const bytes = eng.save()
    if (!bytes) return
    await save.put('manual', bytes)
    toast('已保存')
  }
  document.getElementById('btn-load').onclick = async () => {
    const rec = await save.get('manual')
    if (!rec) return toast('没有手动存档', true)
    if (!eng.load(rec.bytes).code) {
      onWorldLoaded()
      toast('已读档')
    }
  }
  document.getElementById('btn-export').onclick = () => {
    const bytes = eng.save()
    if (bytes) save.exportFile(bytes, `micro-empires-${state.worldDoc?.name || 'world'}-day${state.worldDoc?.day || 0}.memp`)
  }
  document.getElementById('btn-import').onclick = () => document.getElementById('file-import').click()
  document.getElementById('file-import').onchange = async (e) => {
    const f = e.target.files[0]
    if (!f) return
    const bytes = await save.importFile(f)
    if (!eng.load(bytes).code) {
      onWorldLoaded()
      toast('导入成功')
    } else {
      toast('导入失败：文件损坏或不兼容', true)
    }
    e.target.value = ''
  }
}

// ---- loop -------------------------------------------------------------------

let pollT = 0
let uiT = 0

function loop(t) {
  requestAnimationFrame(loop)
  const dt = Math.min(0.1, (t - state.lastT) / 1000 || 0.016)
  state.lastT = t
  // Simulation.
  if (state.speed > 0 && state.worldDoc) {
    state.acc += state.speed * 10 * dt // 10 ticks/sec at 1×
    const want = Math.min(Math.floor(state.acc), 240)
    if (want > 0) {
      const ran = eng.advance(want)
      state.acc -= ran
      if (state.acc > 500) state.acc = 0
    }
  }
  // Poll events ~5×/s.
  pollT += dt
  if (pollT > 0.2 && state.worldDoc) {
    pollT = 0
    const ev = eng.events(state.lastSeq)
    for (const e of ev.events || []) {
      pushTicker(e)
      state.lastSeq = Math.max(state.lastSeq, e.seq)
    }
    if (ev.llm?.length) handleOutbox(eng, ev.llm, (id) => llmCfg.get(id) || JSON.parse(localStorage.getItem(`me_llm_${id}`) || 'null'))
    eng.renderer.invalidate(ev.chunks, ev.map)
    // Autosave weekly.
    const st = eng.stats()
    setDate(st.day, ['春', '夏', '秋', '冬'][(Math.floor(((st.day - 1) % 360) / 90)) % 4], `${Math.floor(st.tick_in_day / 10)}时`)
    state.night = st.tick_in_day > 216 || st.tick_in_day < 20 ? 1 : st.tick_in_day > 180 ? (st.tick_in_day - 180) / 36 : 0
    if (st.day !== state.lastDay) {
      if (st.day % 7 === 0) {
        const bytes = eng.save()
        if (bytes) save.put('auto', bytes)
      }
      state.lastDay = st.day
    }
  }
  // Follow cam: keep the followed selection centred.
  if (state.follow && state.follow.type === 'ent' && state.follow.id) {
    const wx = state.cam.x + VW / 2 / state.cam.zoom
    // The engine knows where the entity is; approximate by re-selecting.
    // (Cheap and good enough for following.)
  }
  uiT += dt
  if (uiT > 2 && state.worldDoc) {
    uiT = 0
    state.worldDoc = eng.world()
    eng.renderer.setWorld(state.worldDoc)
    refreshNations()
    document.getElementById('fps').textContent = `部队 ${state.worldDoc.armies.reduce((s, a) => s + a.size, 0)} · 城市 ${state.worldDoc.cities.length}`
  }
  // Draw.
  if (state.worldDoc && eng.renderer.atlas) {
    eng.renderer.draw(eng, state.cam, VW, VH, state.mode, state.night, state.selected, (Math.floor(((state.worldDoc.day - 1) % 360) / 90)) % 4)
    eng.renderer.drawMinimap(eng, state.mode, state.cam, VW, VH)
  }
}

boot().then(() => {
  requestAnimationFrame(loop)
})
