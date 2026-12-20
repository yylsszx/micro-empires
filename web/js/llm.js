// LLM bridge: runs engine-queued requests against a configured endpoint.

import { toast } from './ui.js'

const SYSTEM = `你是微帝国世界里一个国家的君主决策AI。你只会输出一个JSON对象，不输出任何解释。
可用字段（全部可选，名称必须与摘要中的完全一致）：
"wars": [国家名] — 向这些国家宣战
"peace": [国家名] — 向这些正处战争的国家提议和谈
"accept_peace": [国家名] — 接受已有的和谈提议
"alliances": [国家名] — 提议结盟
"accept_alliance": [国家名] — 接受已有的结盟提议
"tax": "low"|"normal"|"high"
"festival": true|false — 是否举办庆典安抚民心
"recruit": {"sword":n,"spear":n,"archer":n,"cavalry":n,"ram":n,"catapult":n,"settler":n}
"orders": [{"army":"军队名","task":"attack|raid|garrison|defend|merge|settle|hold","target":"城市名","army2":"合并目标"}]
"stance": "aggressive"|"balanced"|"defensive"
决策要有连续性：量入为出、避免两线作战、在明显占优时才开战、民怨深重时减税或庆典。`

export async function handleOutbox(eng, entries, cfgOf) {
  for (const req of entries || []) {
    const cfg = cfgOf(req.nation)
    if (!cfg || cfg.mode !== 1 || !cfg.url) {
      eng.command({
        op: 'llm_result', nation: req.nation, ok: false,
        text: '未配置端点，降级为本地规则', latency_ms: 0,
      })
      continue
    }
    const t0 = performance.now()
    try {
      const ctrl = new AbortController()
      const timer = setTimeout(() => ctrl.abort(), (cfg.timeout || 20) * 1000)
      const res = await fetch(cfg.url.replace(/\/+$/, '') + '/chat/completions', {
        method: 'POST',
        signal: ctrl.signal,
        headers: {
          'Content-Type': 'application/json',
          ...(cfg.key ? { Authorization: 'Bearer ' + cfg.key } : {}),
        },
        body: JSON.stringify({
          model: cfg.model || 'gpt-4o-mini',
          temperature: cfg.temperature ?? 0.4,
          messages: [
            { role: 'system', content: SYSTEM },
            { role: 'user', content: req.payload },
          ],
        }),
      })
      clearTimeout(timer)
      if (!res.ok) throw new Error(`HTTP ${res.status}`)
      const data = await res.json()
      const text = data.choices?.[0]?.message?.content ?? ''
      const json = extractJson(text)
      const latency = Math.round(performance.now() - t0)
      eng.command({ op: 'llm_result', nation: req.nation, ok: true, text: json, latency_ms: latency })
    } catch (err) {
      const msg = err.name === 'AbortError' ? '请求超时' : err.message
      eng.command({ op: 'llm_result', nation: req.nation, ok: false, text: msg, latency_ms: 0 })
      toast(`LLM 请求失败：${msg}`, true)
    }
  }
}

function extractJson(text) {
  let t = String(text).trim()
  const fence = t.match(/```(?:json)?\s*([\s\S]*?)```/)
  if (fence) t = fence[1].trim()
  const a = t.indexOf('{')
  const b = t.lastIndexOf('}')
  if (a >= 0 && b > a) t = t.slice(a, b + 1)
  return t
}
