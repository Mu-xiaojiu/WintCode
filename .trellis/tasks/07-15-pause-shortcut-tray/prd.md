# 暂停开关随时可达：全局热键 + 托盘菜单

## Goal

修复"感知暂停"开关在双屏场景下**需要点击两次**才生效的问题，并把根因一并解决：让暂停开关真正做到 `architecture-reliability.md` 2.5 节要求的**"用户随时可达"**，不依赖窗口先获得焦点。

## Background

- **复现场景**：双屏用户切到 AIHelper 窗口点"暂停"按钮，第一次点击只把窗口从背景切到前台（同时触发 `foreground_hook` 侦测到窗口切换），按钮点击事件**没有**送达 React；第二次点击才真正触发 `set_perception_paused`。
- **根因**：这不是 `AtomicBool` 翻转逻辑的并发 bug（该逻辑简单到不会有并发问题），而是 **Windows 下 WebView2/Chromium 的已知行为**——窗口因鼠标点击而从失焦变为激活时，Chromium 出于防误触设计，会把"导致窗口获得焦点的那次点击"吞掉，只做窗口激活，不派发给页面 JS。这是 wry/tauri 在 Windows 上的常见坑，不限于本项目，也不是能靠改前端/命令逻辑修的问题——点击事件根本没到达 Rust 后端。
- **文档依据**：`architecture-reliability.md` 2.5 节早已指出现有设计的缺口——"现有设计的感知状态指示器只解决了'能不能看见在感知'，没解决'能不能关掉'——需要一个用户随时可达的暂停开关"。当前"窗口内按钮"方案本来就不满足"随时可达"，双击 bug 只是把这个缺口暴露出来。
- **现状代码**：`commands.rs::set_perception_paused`（Tauri 命令，翻转 `AppState.paused`）+ `PerceptionIndicator.tsx` 的暂停按钮（唯一 toggler，乐观翻转本地状态）。`lib.rs::run()` 里已经有 `paused: Arc<AtomicBool>` 贯穿 perception 任务和命令层，这次改动复用它，不新造暂停状态。

## Requirements

### In scope

1. **全局快捷键**（`tauri-plugin-global-shortcut`）：注册一个系统级热键（默认建议 `Ctrl+Alt+P`，需可读性好、不易与常见软件冲突），无论 AIHelper 窗口是否聚焦、是否在前台都能触发暂停/恢复切换。
   - 触发时复用现有 `AppState.paused` 状态翻转（与 `set_perception_paused` 命令同一份状态，不新造第二个开关）。
   - 触发后需要让前端也感知到最新状态（`PerceptionIndicator` 的按钮文案/`aria-pressed`要同步，不能各管一半、显示不一致）。
2. **系统托盘图标 + 右键菜单**：常驻托盘图标，右键菜单至少包含"暂停感知 / 恢复感知"（随当前状态切换文案）和"退出"。
   - 托盘菜单是原生 Win32 控件，不经过 WebView 渲染，不受"吃点击"问题影响，点击立即生效。
   - 托盘图标本身可选择性地反映当前暂停状态（如换图标/tooltip文字），非强制，但暂停/恢复菜单项文案必须准确反映当前状态。
3. **保留现有窗口内按钮**：不移除，双屏切焦点场景之外它工作正常，仍作为"应用内可见状态 + 操作入口"保留。
4. **状态单一来源**：全局热键、托盘菜单、窗口按钮三个入口最终都只操作同一份 `AppState.paused`，不引入第二套状态；三个入口触发后前端显示要保持一致（可以是各自独立查询最新状态，也可以是统一广播事件，具体见 design.md）。

### Out of scope

- 快捷键自定义配置面板（本期用固定默认热键，可配置化留后续设置面板阶段）。
- 托盘图标动态换图（正常/暂停两套图标资源）——本期只保证菜单文案准确，图标视觉区分可选后续再做。
- macOS/Linux 的托盘与全局热键行为差异验证——本项目 MVP 只验证 Windows（与既有 2a/2b 一致）。
- 修复其他窗口内按钮可能存在的类似"吃点击"问题（如未来新增的其他窗口内交互按钮）——本期只解决"暂停"这一个开关的可达性。

## Constraints

- 复用现有 `AppState.paused`（`Arc<AtomicBool>`），不新造暂停状态存储。
- 新依赖需确认 rsproxy 镜像可解析：`tauri-plugin-global-shortcut`（已 `cargo add --dry-run` 验证可用，v2.3.2）；托盘图标用 tauri 内置的 `tray-icon` feature（该 crate 已在 Cargo.lock 依赖树中作为可选依赖存在，只需在 `Cargo.toml` 的 `tauri` 依赖上开启 `tray-icon` feature，无需额外拉包）。
- 需要更新 `capabilities/default.json` 补齐 `global-shortcut` 插件所需权限（当前只有 `core:default` + `opener:default`）。
- 遵循 `.trellis/spec/backend/` 现有规范（错误处理、日志不打敏感信息等）。
- 跨平台编译：非 Windows 下这两个能力如果编译不过要有 `#[cfg]` 兜底（参考既有 `perception` 模块"非 Windows 返回空实现"的模式），但 MVP 只验证 Windows 端到端可用。

## Acceptance Criteria

- [ ] 双屏场景复现：AIHelper 窗口在非聚焦状态下，按下全局热键 → 感知立即暂停（不需要先点击窗口），窗口内指示器状态同步刷新为"已暂停"。
- [ ] 再次按热键 → 恢复感知，指示器同步刷新。
- [ ] 托盘图标右键菜单能看到"暂停感知/恢复感知"（文案随状态切换）+ "退出"；点击菜单项立即生效（首次点击即生效，不需要窗口先聚焦）。
- [ ] 托盘菜单点击退出 → 应用干净退出（复用现有 `RunEvent::Exit` 清理逻辑：hook 卸载 + pi sidecar kill，不留孤儿进程/线程）。
- [ ] 窗口内暂停按钮原有行为不受影响（仍可用，双屏场景下"需要点两次"这个已知限制允许保留——已用热键/托盘作为主要修复路径，不强制修 WebView 吃点击本身）。
- [ ] 三个入口（热键/托盘/窗口按钮）操作后，指示器显示的暂停状态始终与 `AppState.paused` 实际值一致，不出现"看起来暂停了但其实没暂停"或反之的不一致。
- [ ] `cargo build` + `cargo clippy --all-targets -- -D warnings` 过。
- [ ] `pnpm build` 过（若有前端改动）。
- [ ] 关闭应用（含托盘退出）不留残留进程/句柄。

## Notes

- 本任务是 `07-15-phase2b-screen-capture` 验收阶段发现的问题，根因在 2a 引入的暂停开关设计，不是 2b 截图逻辑本身的缺陷；2b 先完成人工验收再切入本任务实现。
- 关键依据：`architecture-reliability.md` 2.5「暂停/退出感知」、`architecture.md` 4.2 感知引擎、既有 `commands.rs::set_perception_paused` + `lib.rs::run()` 的 `paused: Arc<AtomicBool>` 贯穿设计。
- 复杂度中等（新依赖 + 权限配置 + 托盘/热键代码 + 状态同步），需要 `design.md`；`implement.md` 可视改动面简化，但不能跳过。

## 调查更新（2026-07-15，实测复盘——**根因假设已被证伪，任务方向待重新确认**）

**结论先行**：design.md 里"WebView2/Chromium 吞第一次激活点击"这个根因假设，经终端日志实测**未获支持**，当前不能作为实现依据。本任务在根因重新坐实前**暂停规划推进**，不进 `task.py start`。

### 实测过程

用户报告"双屏场景下暂停按钮需要点两次"后，进行了 3 轮独立验证，全部通过读取 `tracing` 日志（`commands.rs::set_perception_paused` 现有的 `tracing::info!(paused, ...)` 埋点，天然就是免费的诊断探针，未额外加代码）交叉核对：

1. **第一轮**（多次点击混合场景）：日志显示 3 次 `perception paused state changed` 记录，时间间隔 7-11 秒，对应用户确实点击了 3 次（暂停→恢复→暂停），非重复触发。
2. **第二轮**（用户特意只点一次）：`window changed`（09:48:38.343，process_name=aihelper）→ 91ms 后 `paused state changed paused=true`（09:48:38.434）。同一次点击的自然处理延迟，非"点两次"。
3. **第三轮**：用户确认点击后前端 UI 也正确显示"已停止感知"——**前端状态与后端状态一致，命令一次点击即完整生效**。

三轮测试**均未复现**"点击无反应"或"需要二次点击"的失败现象。`window changed` → `paused state changed` 之间的时间差稳定在 90-110ms 量级，符合单次点击的正常处理延迟，没有出现"第一次点击后长时间无 `paused state changed` 日志、需等第二次点击才出现"的证据。

### 对 design.md 根因段落的修正

原 design.md「一、根因回顾」写的"点击事件根本没到达 Rust 后端"这一判断，是基于 Chromium/Electron 社区已知问题的**记忆推断，未经过本项目实测验证**就写入了设计文档——这是过程缺陷，以后应先用现有日志/埋点验证再下结论，不该把未验证的记忆当结论直接写进 design。目前 3 轮实测证据都指向"命令层、IPC 层、前端渲染层在测试场景下都正常工作"，`design.md` 里基于该假设设计的"全局热键 + 托盘菜单"方案，**修复的可能是一个未被证实存在的病因**——如果继续实现，有落地了一套东西但没解决用户真实遇到的问题的风险。

### 现状与后续

- 用户反馈该问题**间歇性复现，且尝试复现"失败现场"未成功**（"好像试不出来了"）。可能是时序敏感的偶发问题，具体触发条件（鼠标点击瞬间的窗口切换时序、双屏具体的切换方向、点击与窗口激活的相对时机等）尚未锁定。
- **在拿到一次真正的失败现场日志之前，本任务不应进入 `task.py start`**——`design.md`/`implement.md` 现有内容保留作为"如果根因被坐实是 WebView 吞点击"时的备用方案，但不作为当前唯一定型方案。
- 若后续复现成功，下一步验证重点：点击瞬间终端**是否出现** `window changed` 但**没有**紧跟着出现 `paused state changed`（相隔应有明显长时间差，而非 90-110ms 量级）——这才是"命令未送达"的确凿证据，届时再决定是否按原 design.md 方向推进，或转向排查前端 `PerceptionIndicator.tsx` 的状态竞态（如 `useEffect` 重新订阅时机、`perception-update` 事件与本地乐观翻转的交互）。
- 本任务保留（不删除、不归档），标记为"待复现阻塞"，供下次遇到该问题时接续调查。

## 关键历史线索（2026-07-15，二次复盘——找到了几乎一致的历史 bug 记录）

在准备 2b 任务收尾的 spec 更新时，检索 `.trellis/spec/` 发现 **2a 阶段（`archive/2026-07/07-13-phase2-window-perception/`）live 调试时已经记录过一个几乎一模一样的 bug**，三处独立文档记载：`.trellis/spec/frontend/state-management.md` §「关键规则：UI 本地状态别从事件流回灌」、`.trellis/spec/backend/win32-foreground-hook.md` §4、`.trellis/workspace/Master/journal-1.md` 第 136 行。

原始记录的现象描述：

> 点按钮 → 应用获焦 → Rust hook 触发 `perception-update{paused: 旧 false}`（invoke 还没跑完）→ 覆盖前端刚设的 true → 显示"没暂停"，**要点两次**。

**这和本任务 PRD 开头描述的现象几乎一字不差**，但根因跟本任务最初假设的"WebView2 吞点击"**完全不同**——2a 那次的根因是**纯前端状态竞态**：`perception-update` 事件载荷曾经带 `paused` 字段，和按钮本地乐观翻转互相覆盖。2a 的修复方案（已落地，代码现状仍然生效）：把 `paused` 从事件载荷里摘除，前端按钮改成"唯一 toggler，只本地维护状态，不从事件流回灌"（见 `src/components/PerceptionIndicator.tsx` 第 38-39 行注释、`src-tauri/src/commands.rs` 第 143-146 行注释）。

复核当前代码（2b 验收阶段新增的 `screen-captured` 事件监听）确认：2b 新增的 `useEffect` 只更新 `capturedAt`，未触碰 `paused` 状态，2a 的修复逻辑完好，没有被本次改动破坏。

**修正后的推断（仍非最终定论，但比"根因未知"更明确）**：本任务最初报告的现象，大概率是 **2a 那次已修复 bug 的历史记忆**（用户可能在 2a 问题修复前后的某次体验中留下了印象），而不是当前代码里可稳定复现的新问题——这也解释了为什么本任务 3 轮实测 + 后续多次尝试复现均未成功："好像试不出来了"这个结果，与"2a 已经修过、现状确实是好的"这个假设一致。

**处置调整**：
- 任务状态维持"不进 `task.py start`"，但结论从"根因未知，等复现"下调为"**大概率是已修复问题的记忆残留，当前无实测证据支持存在真实 bug**"。
- 若未来再次遇到"暂停要点两次"的报告，**第一步应该是确认 `perception-update` 载荷和前端监听代码是否被后续改动不小心重新引入了 `paused` 字段**（对照 `win32-foreground-hook.md` §4 / `state-management.md` 的规则），而不是默认走"全局热键+托盘"这条重方案；只有在确认 2a 的修复逻辑仍然生效、却依然复现出问题时，才值得回到本任务的 design.md 方向。
- 本任务里 design.md/implement.md 设计的"全局热键+托盘常驻入口"本身仍是有独立产品价值的改进（更符合 `architecture-reliability.md` 2.5 的"随时可达"要求），可以作为**独立的功能增强**保留，与"修 bug"这个原始动机解耦——如果后续要做，应该在 PRD 里把 Goal 改写为"增强暂停开关可达性"而非"修复双击 bug"。

## 关键历史线索（2026-07-15 补查，**大幅降低"存在真实 bug"的可能性**）

在准备 2b 任务的 spec 更新时，翻查 `.trellis/spec/` 发现**一模一样的问题在 2a 阶段已经被发现并修复过**，三处独立记录：

- `.trellis/spec/frontend/state-management.md` §"关键规则：UI 本地状态别从事件流回灌"
- `.trellis/spec/backend/win32-foreground-hook.md` §4「跨层/状态同步」
- `.trellis/workspace/Master/journal-1.md` 第 136 行（2a live 调试记录）

三处描述的现象与本次用户报告**几乎一字不差**：

> 点暂停按钮 → 应用获焦 → Rust hook 触发 `perception-update{paused: 旧值}`（invoke 还没跑完）→ 覆盖前端刚设的新值 → 显示状态不对，**要点两次**。

**根因是纯前端状态竞态**（`paused` 字段当时随 `perception-update` 事件回灌，和按钮本地乐观翻转打架），**跟"WebView2 吞点击"完全不是一回事**——这也回头印证了本任务 design.md 原先的根因假设本来就没找对方向。

**2a 的修复方案**：把 `paused` 字段从 `perception-update` 载荷里彻底摘除，前端按钮改成"唯一 toggler，只本地维护状态，不从事件流回灌"。

**代码核查（2026-07-15）**：确认当前 `src/components/PerceptionIndicator.tsx` 和 `src-tauri/src/commands.rs` 里，这个 2a 修复**依然完整生效**——`run_perception_bridge` 的 `PerceptionUpdatePayload` 不含 `paused` 字段；2b 新增的 `screen-captured` 事件监听（`useEffect` 更新 `capturedAt`）与 `paused` 状态完全独立，没有破坏 2a 的修复。

**修正后的结论**：本次用户报告的"双屏需要点两次"，**最可能是 2a 那次 bug 修复前的历史体验残留**（用户可能在旧版本上遇到过、这次凭印象复述），或是一次性的偶发环境因素，**而不是当前代码里存在的、可稳定复现的真实缺陷**——这与"3 轮实测均未复现失败、且用户自己也确认试不出来了"的观察完全吻合，是同一个结论的两条独立证据线（历史 bug 已被证实修复 + 当前代码实测未见异常）。

**任务处置调整**：不再是单纯"等复现"，而是应当认为**当前代码大概率没有这个 bug**。本任务保留、不删除，作为"已知历史坑 + 一次未坐实的疑似回归"记录；`design.md`/`implement.md` 的热键+托盘方案不再具有实现优先级（除非未来真的抓到失败现场日志，证明是新的、不同于 2a 那次的回归）。
