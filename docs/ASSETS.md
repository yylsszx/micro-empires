# 美术 · Art

全部微像素（1 art px = 1 world px，8px 一格）。调色板与绘制规则遵循 The Human Box 的美术方向（单一像素尺寸、左上光、Apollo 46 色平坦色、整圈 INK 描边）。

- **来源（MIT，见 THIRD_PARTY_NOTICES.md）**：`third_party/thehumanbox/`（上游 1homsi/thehumanbox 的 pixel-art 模块子集）。`scripts/thb-port/port.mjs` 用 Node 光栅化：
  - THB 建筑：城堡/庄园/宅邸/三种民居×六国屋顶色/神庙/水井/市集/粮仓/谷仓/马厩/风车/石墙/城门/塔楼；
  - THB 人物：中世纪村民（figureCell, era 5）；
  - THB 动物：鹿/狼（小图集）与 羊/牛/马/鸡（多帧行走，pixel-fauna）。
- **本项目补画（THB 未提供，按其风格）**：剑/枪/弓/骑/冲车/投石机/拓荒者 ×5 帧 ×11 国徽记色、军旗、木栅墙、破口瓦砾、桥、松/栎/灌/石/花/苇、箭矢/石弹/血渍/焦痕/遗骸/篝火。
- 产物：`web/art/sprites.json`（帧名即引擎索引）与 `art-preview.txt`（ASCII 逐帧对照，评审用）。改画后重跑 `make art`，前端与引擎同时生效（同一次序）。
