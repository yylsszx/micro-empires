# MicroEmpires · 微帝国

多国长期战争引擎。巨型地图上的活世界：城墙拱卫的都城、四季轮转的农田、
被围困会断粮开城、民怨会揭竿而起；鹿群与狼群在旷野游荡，箭矢划出弹道，
残躯留在战场。**Rust → WebAssembly**，零第三方依赖，逐位确定性。

每个国家独立选择控制方式（可运行中切换）：
**本地规则** · **本地自进化神经网络**（每赛季进化一代，面板可查适应度曲线） ·
**LLM**（任意 OpenAI 兼容端点，浏览器直连，失败自动降级；默认本地模拟开箱即用）。

美术来自 The Human Box（MIT）与其风格续画，见 [docs/ASSETS.md](docs/ASSETS.md)。
架构与控制器规格：[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)。

## 运行

```bash
make wasm        # 构建 engine.wasm（需 rustup + wasm32-unknown-unknown）
make art         # 生成 web/art/sprites.json（需 Node 24）
make serve       # http://localhost:8080
```

测试：`cargo test --release -p engine`（40 项）· `node tests/api-smoke.mjs`（无头全链路）。

## 操作

空格暂停；1–5 调速（最高 16×）；M 地形/势力视图；F 跟随；拖拽平移、滚轮缩放、
小地图跳转。点击查看 士兵/城市/军队；国家面板可换控制方式、配置 LLM、或直接接管（JSON 指令）。
每 7 游戏日自动存档（IndexedDB），可导出 `.memp`。
