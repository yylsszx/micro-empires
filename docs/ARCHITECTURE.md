# 架构 · Architecture

```
browser ── web/            thin JS: api(ABI glue) · render(canvas) · ui · llm · save(IndexedDB) · main(loop)
        └─ engine.wasm ── crates/engine-wasm/   C-ABI: inbox/outbox + w_* exports (see src/lib.rs)
                └─ crates/engine/     dependency-free simulation core
```

- **engine**（纯 std，无第三方依赖）：`world` 状态与池 · `worldgen` fbm 地形/河流/都城/城墙/古道/野生物 · `path` 分块 A*（thread-local 缓存，`path_epoch` 失效） · `movement` 军队锚点+编队槽位+动物行为 · `combat` 索敌/近远程/攻城/箭塔/士气溃逃 · `econ` 日结算（四季农业/存粮/税/忠诚/征募/修墙/围城/叛乱/口粮） · `controllers` 摘要→Plan→统一解释器（规则 / 神经网络 knob / LLM JSON） · `brain` 28-24-16-20 tanh MLP + (1+1)ES（赛季适应度） · `saveload` 版本化二进制+指纹 · `render` 分块烘焙/小地图/绘制列表/面板 JSON · `art` 运行时精灵表。
- **确定性**：单流 RNG、固定更新顺序、位级一致的保存/载入（见 `sim`/`saveload` 测试）。跨浏览器一致：所有运算在 wasm 内。
- **wasm ABI**：JS 将 JSON/字节写入 `w_inbox_ptr()` 的 16MiB 窗口后调 `w_command/w_load`；应答经出箱立即拷贝。每帧行走 `w_advance → w_events(脏块/LLM 出箱) → w_frame`，分块按需 `w_chunk`。
- 热路径零分配：绘制列表/块缓冲为复用 Vec；`Vec` 池按 id 升序遍历。
- 测试：`cargo test --release -p engine`（40 项：确定性、存档回环、寻路、世界生成、JSON、神经、控制器）+ `node tests/api-smoke.mjs`（无头浏览器全链路冒烟：新世界/三种控制/3 天模拟/帧列表/块/小地图/事件/选择/换控制器/人工指令/LLM 回执/存档往返）。

# Controllers · 三种控制方式

每个国家独立选择，可运行中切换（面板按钮，wasm `set_controller`）。

- **本地规则 `plan_rules`**：力量比>1.6 且无两线作战才宣战；败势求和；共敌结盟；按威胁编征募与军令（主攻最弱城，二队守忠诚最低城，小队并入主力，拓荒者找新城址）；税/庆典随民怨。
- **自进化网络 `plan_neuro`**：28 维态势输入（双方力量、边境威胁、存粮、忠诚、战场季相等）→ tanh MLP → 20 个策略旋钮（好战/谨慎/征募结构/税/扩张/怜悯/姿态…）→ 与规则同一解释器。每 90 天赛季末结算适应度（领土/城市/金/粮/人口加权和），(1+1)ES 接受/回退，σ 自适应，12 连拒重置；保存于存档；面板有进化曲线，可重置。冷启动较弱，数十赛季后趋优——这是设计内行为。
- **LLM**：决策日引擎产出摘要 JSON 出箱；浏览器对配置端点（OpenAI 兼容 `/chat/completions`）发起请求，系统提示限定输出 JSON 结构；严格校验后经解释器生效，失败/超时自动降级本地规则一轮。默认“本地模拟”模式无需网络即可演示。密钥仅存 localStorage；直连有暴露风险，生产应经支持 CORS 的网关。
