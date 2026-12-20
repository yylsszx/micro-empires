// UI: nation list, info panels, dialogs, ticker, toasts.

export const CTRL_NAMES = ['本地规则', '自进化网络', 'LLM']
export const llmCfg = new Map() // nation -> {mode,url,model,key,timeout} (key only in localStorage)

export function toast(msg, bad) {
  const box = document.getElementById('toasts')
  const el = document.createElement('div')
  el.className = 'toast' + (bad ? ' bad' : '')
  el.textContent = msg
  box.appendChild(el)
  setTimeout(() => el.remove(), 6000)
  if (box.children.length > 4) box.children[0].remove()
}

export function pushTicker(ev) {
  const inner = document.getElementById('ticker-inner')
  const b = document.createElement('b')
  b.textContent = `第${ev.day}天 `
  const s = document.createElement('span')
  s.textContent = ev.text + '　　'
  const col = ['#9a8d6f', '#78a450', '#edaa43', '#e2603e'][ev.sev] || '#9a8d6f'
  s.style.color = col
  if (ev.sev === 3) toast(ev.text, true)
  inner.appendChild(b)
  inner.appendChild(s)
  while (inner.childNodes.length > 40) inner.removeChild(inner.firstChild)
}

export function setDate(day, season, clock) {
  document.getElementById('date').textContent = `第${day}年·${season}·日`
  document.getElementById('clock').textContent = clock
}

export function nationList(eng, worldDoc, selId, onPick) {
  const box = document.getElementById('nation-list')
  box.innerHTML = ''
  for (const n of worldDoc.nations) {
    const row = document.createElement('div')
    row.className = 'nation-row' + (n.id === selId ? ' sel' : '') + (n.alive ? '' : ' dead')
    row.innerHTML = `<span class="nflag" style="background:${eng.renderer.flagHex(n.banner)}"></span>
      <span class="nname">${n.name}</span>
      <span class="nctrl" data-k="${n.ctrl}">${n.ctrl === 1 ? '🧠' : n.ctrl === 2 ? '💬' : '📏'}${
        n.alive ? '' : '†'
      }</span>`
    row.onclick = () => onPick(n.id)
    box.appendChild(row)
  }
}

function kv(label, value) {
  return `<div class="kv"><b>${label}</b><span>${value}</span></div>`
}
function bar(frac, cls = '') {
  return `<div class="bar ${cls}"><i style="width:${Math.round(frac * 100)}%"></i></div>`
}

export function showInfo(eng, doc, worldDoc, actions) {
  const body = document.getElementById('info-body')
  if (!doc || doc.type === 'none') {
    body.innerHTML = `<p class="hint">点击地图上的生物 / 城市 / 军旗查看详情</p>`
    return
  }
  if (doc.type === 'ent') {
    body.innerHTML = `<h3>${doc.kind_name}</h3>
      ${kv('生命', bar(doc.hp / 60))}
      ${kv('士气', bar(doc.morale / 100))}
      ${doc.army_name ? kv('所属', doc.army_name) : ''}`
  } else if (doc.type === 'army') {
    body.innerHTML = `<h3>⚑ ${doc.name}</h3>
      ${kv('国家', doc.nation)}
      ${kv('兵力', `${doc.size} 人 · ${doc.hp} 生命`)}
      ${kv('口粮', bar(doc.rations / 8))}
      ${kv('当前任务', `${doc.task}${doc.camping ? '（扎营）' : ''}`)}
      ${kv('姿态', doc.stance)}
      ${doc.mix.map((m) => `<span class="tag">${m.name}×${m.n}</span>`).join('')}`
  } else if (doc.type === 'city') {
    body.innerHTML = `<h3>🏛 ${doc.name}${doc.capital ? '（王都）' : ''}</h3>
      ${kv('归属', doc.nation)}
      ${kv('人口', doc.pop)}
      ${kv('存粮', bar(Math.min(1, doc.food_days / 60), 'gold') + `${doc.food_days.toFixed(1)} 天`)}
      ${kv('忠诚', bar(doc.loyalty / 100, doc.loyalty < 40 ? 'red' : ''))}
      ${kv('城墙', bar(doc.walls, doc.walls < 0.5 ? 'red' : ''))}
      ${kv('守军', `${doc.garrison} 人 · ${doc.farms} 块田`)}
      ${doc.sieged ? `<span class="tag warn">被围困 ${doc.siege_since} 天</span>` : ''}
      ${doc.breaches ? `<span class="tag war">城墙缺口×${doc.breaches}</span>` : ''}
      ${(doc.prod || []).map((p) => `<span class="tag">${p.kind_name} ${p.remaining}/${p.total}</span>`).join('')}`
  } else if (doc.type === 'nation') {
    let html = `<h3 style="color:${eng.renderer.flagHex(doc.id ? 0 : 0) || ''}">${doc.name}${doc.alive ? '' : '（灭亡）'}</h3>`
    html += kv('国库', `${doc.gold.toFixed(0)} 金`)
    html += kv('控制', doc.ctrl)
    html += `<div class="actions">
      ${actions.map((a) => `<button data-act="${a.id}">${a.label}</button>`).join('')}
    </div>`
    html += `<h4 style="margin:10px 0 4px;color:#9a8d6f">城市（${doc.cities.length}）</h4>`
    for (const c of doc.cities) {
      html += `<span class="tag">${c.name} ${c.loyalty}❤ ${c.pop}人</span>`
    }
    if (doc.armies.length) {
      html += `<h4 style="margin:10px 0 4px;color:#9a8d6f">军队（${doc.armies.length}）</h4>`
      for (const a of doc.armies) html += `<span class="tag">⚑ ${a.name} ×${a.size}</span>`
    }
    if (doc.relations.length) {
      html += `<h4 style="margin:10px 0 4px;color:#9a8d6f">外交</h4>`
      for (const r of doc.relations) {
        const cls = r.rel === '战争' ? 'war' : r.rel === '同盟' ? 'ally' : ''
        html += `<span class="tag ${cls}">${r.name}·${r.rel}${r.war_days ? ` ${r.war_days}天` : ''}</span>`
      }
    }
    if (doc.brain) {
      const b = doc.brain
      html += `<h4 style="margin:10px 0 4px;color:#9a8d6f">神经网络·第${b.generation}代${b.evaluating ? '（候选评估中）' : ''}</h4>`
      html += kv('适应度', `${b.last_fitness.toFixed(3)}（最佳 ${b.best_fitness.toFixed(3)}）`)
      html += kv('接受/拒绝', `${b.accepts}/${b.rejects} · σ=${b.sigma.toFixed(3)}`)
      if (b.history.length > 1) {
        html += `<canvas class="spark" id="brain-spark" width="280" height="60"></canvas>`
        requestAnimationFrame(() => drawSpark(b.history))
      }
    }
    if (doc.llm) {
      const l = doc.llm
      html += `<h4 style="margin:10px 0 4px;color:#9a8d6f">LLM 通道</h4>`
      html += kv('模式', l.mode === 1 ? `真实端点 ${l.model || '?'}` : '本地模拟')
      html += kv('统计', `${l.ok} 成功 / ${l.errors} 失败 · ${l.latency_ms}ms`)
      if (l.last_error) html += `<div class="logline err">${l.last_error}</div>`
      for (const e of l.log.slice(0, 6)) {
        html += `<div class="logline ${e.ok ? 'ok' : 'err'}">第${e.day}天 ${e.note}</div>`
      }
    }
    body.innerHTML = html
    body.querySelectorAll('button[data-act]').forEach((btn) => {
      btn.onclick = () => {
        const act = actions.find((a) => a.id === btn.dataset.act)
        if (act) act.run()
      }
    })
  }
}

function drawSpark(history) {
  const cv = document.getElementById('brain-spark')
  if (!cv) return
  const ctx = cv.getContext('2d')
  ctx.clearRect(0, 0, cv.width, cv.height)
  const lo = Math.min(...history, -0.2)
  const hi = Math.max(...history, 0.2)
  const Y = (v) => cv.height - ((v - lo) / (hi - lo || 1)) * (cv.height - 6) - 3
  ctx.strokeStyle = '#78a450'
  ctx.beginPath()
  history.forEach((v, i) => {
    const x = (i / (history.length - 1)) * (cv.width - 8) + 4
    i ? ctx.lineTo(x, Y(v)) : ctx.moveTo(x, Y(v))
  })
  ctx.stroke()
  ctx.strokeStyle = '#3a3122'
  ctx.beginPath(); ctx.moveTo(0, Y(0)); ctx.lineTo(cv.width, Y(0)); ctx.stroke()
}

// ---- dialogs ---------------------------------------------------------------

export function buildNewGameDialog(onStart) {
  const dlg = document.getElementById('dlg-new')
  const form = document.getElementById('form-new')
  const range = form.querySelector('[name=nations]')
  const out = document.getElementById('out-nations')
  const tbody = document.querySelector('#ctrl-table tbody')
  const PRESETS = ['玄岚', '赤焱', '苍梧', '白泽', '丹霞', '青丘', '紫渊', '幽篁', '流沙', '雪原']
  const rebuild = () => {
    const n = +range.value
    out.textContent = n
    tbody.innerHTML = ''
    for (let i = 0; i < n; i++) {
      tbody.innerHTML += `<tr><td>${PRESETS[i]}</td><td>
        <select data-i="${i}" name="ctrl${i}">
          <option value="0" selected>本地规则</option>
          <option value="1">自进化网络</option>
          <option value="2">LLM</option>
        </select></td></tr>`
    }
  }
  range.oninput = rebuild
  rebuild()
  document.getElementById('btn-new').onclick = () => dlg.showModal()
  form.onsubmit = (e) => {
    e.preventDefault()
    if (e.submitter?.value !== 'start') return
    const fd = new FormData(form)
    const nations = []
    for (let i = 0; i < +fd.get('nations'); i++) {
      nations.push({ ctrl: +(fd.get('ctrl' + i) || 0) })
    }
    onStart({
      name: String(fd.get('name') || '微光大陆'),
      seed: +(fd.get('seed') || 20261221) % 4294967296,
      size: +fd.get('size'),
      nations,
    })
    dlg.close()
  }
}

export function openLlmDialog(eng, nationId, nationName, worldDoc) {
  const dlg = document.getElementById('dlg-llm')
  const form = document.getElementById('form-llm')
  document.getElementById('llm-title').textContent = `LLM 控制 · ${nationName}`
  const store = JSON.parse(localStorage.getItem(`me_llm_${nationId}`) || '{}')
  const cur = worldDoc.llm || {}
  form.url.value = store.url || cur.url || ''
  form.model.value = store.model || cur.model || ''
  form.key.value = store.key || ''
  form.temperature.value = store.temperature ?? cur.temperature ?? 0.4
  form.timeout.value = store.timeout ?? cur.timeout ?? 20
  form.calls.value = store.calls ?? cur.calls_per_day ?? 1
  form.mode.value = store.mode ?? cur.mode ?? 0
  form.onsubmit = (e) => {
    e.preventDefault()
    const cfg = {
      mode: +form.mode.value,
      url: form.url.value.trim(),
      model: form.model.value.trim(),
      key: form.key.value,
      temperature: +form.temperature.value,
      timeout: +form.timeout.value,
      calls: +form.calls.value,
    }
    localStorage.setItem(`me_llm_${nationId}`, JSON.stringify(cfg))
    eng.command({
      op: 'config_llm', nation: nationId, ...cfg,
      temperature: cfg.temperature, calls_per_day: cfg.calls, timeout: cfg.timeout,
    })
    llmCfg.set(nationId, cfg)
    dlg.close()
    toast(`${nationName} 的 LLM 通道已更新（密钥仅存本机）`)
  }
  dlg.showModal()
}

export function openTakeover(eng, nationId, nationName, worldDoc) {
  const dlg = document.getElementById('dlg-takeover')
  const form = document.getElementById('form-takeover')
  document.getElementById('tk-title').textContent = `接管 · ${nationName}`
  const armies = worldDoc.armies.map((a) => a.name)
  const cities = worldDoc.cities.map((c) => c.name)
  form.answer.value = JSON.stringify(
    {
      wars: [],
      peace: [],
      accept_peace: [],
      alliances: [],
      accept_alliance: [],
      tax: 'normal',
      festival: false,
      recruit: { sword: 2, spear: 2, archer: 2, cavalry: 0, ram: 0, catapult: 0, settler: 0 },
      orders: armies.length ? [{ army: armies[0], task: 'hold' }] : [],
      stance: 'balanced',
    },
    null, 2,
  ) + `\n<!-- 可用军队：${armies.join('、') || '无'}；可用城市：${cities.join('、') || '无'} -->`
  form.onsubmit = (e) => {
    e.preventDefault()
    let answer
    try {
      answer = JSON.parse(form.answer.value.replace(/<!--[\s\S]*?-->/g, ''))
    } catch (err) {
      toast('JSON 解析失败：' + err.message, true)
      return
    }
    eng.command({ op: 'human_order', nation: nationId, answer })
    dlg.close()
    toast(`已向 ${nationName} 下达指令`)
  }
  dlg.showModal()
}
