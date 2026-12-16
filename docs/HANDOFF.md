# LiteText 开发交接 · 2026-12-16

本文记录 **v0.4.0 正式版提交前的开发快照**，包含从预发布版到正式版的改动清单、验证方法和实机验收项。实际发布状态以 [GitHub Releases](https://github.com/Heartfilia/LiteText/releases) 为准。

## 1. 接手先确认现场

在项目根目录执行以下只读检查，结果若与快照不同，先确认新增工作，不要按快照覆盖现场：

```sh
pwd
git status --short --branch -uall
git rev-parse HEAD origin/main
git diff --stat
git diff --cached --stat
```

- 开发基线：macOS Apple Silicon，分支 `main`，预发布标签 `v0.4.0-beta.3` 对应 `ad617cef48bbb0f7b05463facb239772415afd0a`。
- `git diff` 不列出未跟踪文件，提交前需核对所有新增源码和脚本，排除 `.DS_Store` 等系统文件。
- **不要启动或关闭用户的 LiteText、直接运行 Debug 程序或用真实用户资料测试。** 普通启动可能改写恢复记录。不要读取、清空或替换日常偏好、草稿、会话和原文件。下面的回归使用临时 HOME；窗口测试或真实升级另行征得同意并使用隔离环境。

## 2. 目标、进度和优先级

LiteText 是 Rust 2024 + eframe/egui 0.31 的轻量原生编辑器，面向临时编辑、日志整理、结构化文本和只读 HEX。优先本地处理、可撤销和数据安全，不做 IDE。本轮不重写大文件存储。

| 阶段 | 当前结论 |
| --- | --- |
| 已进入基线 | 大文件误关恢复、自动保存与恢复边界、Markdown 首次切换后台补色、另存为与跳转行快捷键、发布附件与升级准备。性能数据见[实测记录](PERFORMANCE.md)。 |
| 本地改动一 | 「高亮相同选区」默认关闭、按标签启用。普通和大文件源码编辑器仅框出可见区域的其他匹配，不改变原选区和查找状态。与多选绘制共用编辑器代码，勿互相覆盖。 |
| 本地改动二 | 「菜单 → 文本处理」及命令面板接入行工具、命名转换、高级查找、跨标签提取、剪贴板对比、JSON、同词多选与行编辑；HEX 搜索和偏移跳转在 HEX 底栏。详见[操作示例](../README.md#文本处理与跨标签日志整理)。 |
| 本地改动三 | 同文档上下／左右分屏，右键菜单与方向图标切换；Markdown（含源码）和 HEX 禁用。仅当前会话按标签保留。 |
| 本地改动四 | 三种标签布局共用跟手拖动预览，主键松手提交排序，Esc 或拖到编辑区松手取消。 |
| 本地改动五 | 普通标签越界后使用桌面浮层，松手新建窗口或移入另一 LiteText 窗口；原窗口收到确认后核对版本并移除标签，移空时自动关闭。 |
| 本地改动六 | macOS 和 Windows 11 原生标题栏跟随标签栏配色。Windows 10 使用系统支持的深浅外观。 |
| 本地改动七 | 拖出标签时减少边框附近的预览重建；后台启动新窗口、写包，接收与窗口初始化并行，避免重复加载字体和计算行信息。 |
| 本地改动八 | 配对与高亮、行书签、搜索历史和替换预览、标签菜单、置顶和只读、保存基线对比。 |
| 本地改动九 | 日志追踪与筛选、JSONL / JSONPath、CSV / TSV、时间戳、书签列表与提取、光标历史。入口与限制见[数据与导航](../README.md#数据与导航)。另已修正分屏标签标题对齐。 |
| 本地改动十 | 发布主包使用完整 tag、amd64 / arm64 和 Windows setup / portable 后缀。发布时另生成五份兼容副本，新更新器优先按目标 tag 查找主包。 |
| 尚未完成 | 候选提交五平台 CI、真实安装升级、失败回退、用户数据恢复和产物核验。**本机测试通过不代表正式发布条件已满足。** |

以上十轮改动纳入 v0.4.0，详见[更新说明](releases/v0.4.0.md)。文件夹搜索、日志自定义高亮与直接导出、工作区与数据管理、流式只读与性能仍是[后续规划](ROADMAP.md)。

## 3. 代码清单与入口

以下路径均相对仓库根目录。十轮改动共修改 33 个已有 Rust 文件、新增 29 个 Rust 文件；同一文件可能同时包含多轮工作。另有 `Cargo.toml`、`Cargo.lock` 的原生窗口与数据解析依赖调整。

| 用途 | 已修改 | 未跟踪的新文件 |
| --- | --- | --- |
| 主窗口、菜单、命令面板、工具范围 | `src/main.rs`、`src/command_palette.rs`、`src/web_tools.rs` | `src/text_processing.rs`、`src/line_tools.rs` |
| 普通／大文件编辑器、选区高亮、共用替换 | `src/editor.rs`、`src/large_editor.rs`、`src/text_tools.rs` | `src/selection_matches.rs` |
| 选区开关、文案、编码切换与误关恢复相关状态 | `src/i18n.rs`、`src/encoding_ui.rs`、`src/recent_closed.rs` | — |
| 后台查找、扫描与联调测试 | 接入主窗口 | `src/advanced_search.rs`、`src/advanced_search/scan.rs`、`src/advanced_search/tests.rs` |
| 多选、批量输入、行操作、键位兼容 | `src/shortcuts.rs`、`src/shortcuts_tests.rs` | `src/multi_edit.rs`、`src/multi_edit/input.rs`、`src/multi_edit/lines.rs` |
| JSON、剪贴板对比、HEX | `src/json_plugin.rs`、`src/text_diff.rs` | `src/json_tools.rs`、`src/clipboard_diff.rs`、`src/hex_search.rs` |
| 同文档分屏、标签入口与焦点路由 | `src/pinned_tabs.rs`、`src/multiline_tabs.rs`、`src/vertical_tabs.rs`、`src/background_search.rs`、`src/indentation.rs` | `src/split.rs` |
| 标签拖动浮层、图标与排序测试 | `src/tab_close_button.rs`、`src/vertical_tabs_tests.rs`，另共用上述标签布局与分屏图标 | `src/tab_drag.rs` |
| 窗口外松手、原生落点与跨进程交接 | `src/new_window.rs`、`src/linkage.rs`，另共用主窗口、撤销与视图状态 | `src/tab_transfer.rs`、`src/tab_transfer/native.rs`、`src/tab_transfer/packet.rs`、`src/tab_transfer/tests.rs` |
| macOS、Windows 原生标题栏颜色 | 接入主窗口 | `src/title_bar.rs` |
| 编辑命令、行书签、搜索历史与视图 | `src/line_commands.rs`、`src/line_endings.rs`、`src/markdown.rs`、`src/json_fold_scroll_tests.rs` | `src/editing.rs`、`src/editing/tests.rs`、`src/search_history.rs` |
| 只读保护、自动保存与外部改动 | `src/auto_save.rs`、`src/file_actions.rs`、`src/reload.rs`、`src/external_files.rs`、`src/external_diff.rs` | — |
| 数据工具、后台追踪与光标历史 | `src/background_io.rs`，另共用自动保存、外部通知、命令与快捷键入口 | `src/data_tools.rs`、`src/data_tools/scan.rs`、`src/data_tools/tail.rs`、`src/data_tools/view.rs`、`src/data_tools/timestamp.rs`、`src/data_tools/tests.rs`、`src/navigation.rs` |
| 自动更新资产探测与兼容 | `src/updater.rs` | — |

打包还涉及 `.github/workflows/ci.yml`、`.github/workflows/release.yml`、`scripts/` 下的打包、验证、Windows 冒烟脚本及测试。文件名规则见 `scripts/release_names.py`。相关文档：[README](../README.md)、[发布手册](RELEASING.md)、[路线图](ROADMAP.md)、[v0.4.0 更新说明](releases/v0.4.0.md)、[历史进度](PROGRESS.md)。

### 修改时要保持的行为

- **跨窗口移动**：只有普通标签可拖出。越界预览使用不激活、鼠标穿透的即时视口；松手时不能命中预览自身。目标按窗口登记和存活锁匹配，通过临时目录接收工作副本和保存基线；目标不能覆盖同路径文件，源窗口不能在收到确认前移除标签。成功移空后通过正常关闭流程退出，不补空白页。保留原窗口编辑区松手取消。已有窗口命中限 macOS、Windows 和 Linux X11。原生浮层、合并关闭、重叠窗口、混合 DPI 与跨屏松手待实测。
- **同文档分屏**：`file.id` 标识唯一文档，`file.editor_key()` 只标识活动编辑控件。命令应读取活动侧选区；保存、搜索来源、草稿恢复不要用视图标识。大文件共用文档索引与差量历史，视口缓存分开。定向测试过滤词 `split::`；原生窗口的输入法、跨屏拖动和高 DPI 仍需隔离实测。
- **编辑范围**：行工具和 JSON 转换通过 `web_tools::tool_input_range` 取当前工作副本，普通或行号选区优先，无选区才用全文。空的行号范围、多选、列选、Markdown 实时渲染和 HEX 不能误退回全文改写。注意 egui 光标用字符索引，Rust 切片用字节索引。
- **一次操作一次撤销**：沿用 `text_tools::replace_range_with_cursor` 等已有编辑通道，校验输出编码，保留 CRLF/LF、选区外文字和标记。无变化不制造撤销项，失败不改原文。JSON 格式化和压缩不能丢重复键、字段顺序或数字原文；单行片段格式化继承文档换行。
- **高级查找**：只查当前窗口已打开文本标签的内存副本。选区冻结于「查找全部」，定位不改变替换范围；结果失效或任务取消后不可写回。禁止跨标签替换。列表预览 20,000 处，提取和替换仍按全部匹配处理，输出上限 128 MiB。导出不能覆盖打开的文档。
- **键盘与焦点**：新动作在 `Action` 和 `ACTIONS` 尾部同序追加，保留自定义绑定和 Markdown 旧索引。`Cmd/Ctrl+D` 追加、`Cmd/Ctrl+Shift+L` 全选、`Alt+↑/↓` 移行，加 `Shift` 复制。检查中文输入法、Esc、其他输入框和普通／大文件两条路径。多选不能抢占查找框输入。
- **只读与性能**：剪贴板对比只消费本次粘贴请求，每侧最多 8 MiB／20 万行；切换标签或超时不得粘进正文。HEX 只读，偏移从 0 开始。大文件目前按视口排版，正文仍在内存；密集多选、整文排序和大跨度替换仍有内存及耗时风险，不能宣称已实现流式读取。

## 4. 下一轮怎么做

1. **有新需求时先按用户优先级处理。** 若只是继续当前迭代，先检查上表是否完整，复核普通／大文件、焦点、编码和异步失效路径。先用合成输入复现并补回归，再小范围修改；避免整仓格式化掩盖未提交差异。
2. **跑定向测试，再做完整验证。** 下面是本机已有 Rust 1.100.0 的复现命令，不启动桌面窗口。第一条定向测试可按改动替换过滤词；只跑文档检查时无需重编。修改打包或发布脚本时，另在同一临时环境运行 `python3 -m unittest discover -s scripts -p 'test_*.py'`。

```sh
set -e
export CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}" RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}"
python3 - <<'PY'
import os, subprocess, tempfile
from pathlib import Path

root = Path.cwd()
assert (root / 'Cargo.toml').is_file() and (root / 'src/main.rs').is_file()
with tempfile.TemporaryDirectory(prefix='litetext-test-') as home:
    env = dict(os.environ, HOME=home)
    for args in [
        ['test', '--locked', '-q', '--', 'data_tools::', 'navigation::', 'text_processing::', 'shortcuts::', 'external_files_tests::', 'auto_save::', 'command_palette::'],
        ['test', '--locked', '-q'],
        ['clippy', '--locked', '--all-targets', '--', '-D', 'warnings'],
        ['build', '--locked', '--bin', 'litetext', '--target-dir', str(root / 'target')],
    ]:
        subprocess.run(['cargo', '+1.100.0', *args], env=env, check=True)
PY
git diff --check
git status --short --branch -uall
```

3. **检查用户实际启动的构建。** `cargo test` 不会更新日常使用的 `target/debug/litetext`，改完代码必须单独 build。检查文件时间即可，不执行它。提醒用户保存工作、完全退出旧程序后自行重开。普通构建显示 `dev`；`Cargo.toml` 的 `0.3.3` 不是发布版本，勿为对齐路线图而改写，发布时由 `LITETEXT_VERSION` 注入。
4. **记录结果。** 按实际结果更新 README、路线图及相关发布说明；改动交接状态时更新本文日期、基线、未提交文件和剩余风险。报告本地验证与未验证项，不把上轮结果当作新提交的验证。

### 上次验证及复现样例

2026-12-16，注入 `LITETEXT_VERSION=v0.4.0` 后在隔离 HOME 验证候选版本：macOS arm64 完整 Rust 回归（双线程）1001 通过、11 忽略、0 失败，Python 脚本 25 项通过。严格 Clippy、Intel Mac 测试目标编译检查通过。五平台发布与实际升级结果另行核对。

2026-12-16，发布命名：Python 脚本测试 25 项通过。首次并行运行 `updater::` 时更新检查冷却测试的手动请求断言失败，单测复跑通过，按 CI 双线程重跑更新器测试 40 通过、1 忽略，默认并行完整回归 **1001 通过、11 忽略、0 失败**。严格 Clippy 和独立 Debug 构建通过。尚未执行线上打包与跨版本真实升级。

2026-12-16，macOS arm64，隔离 HOME：数据与导航相关定向测试 59 项通过，完整 Rust 回归 **1000 通过、11 忽略、0 失败**，严格 Clippy 和独立 Debug 构建通过。合成文件与离屏交互覆盖日志追加、暂停跟随、恢复、替换与截断、JSONL 错误定位、过期书签、CSV 排序后定位、Unicode 导航。原生平台仍需测试高频追加与轮转、滚动与键位。追踪时暂停该标签自动保存及外部自动重载，停止后恢复常规检查。

2026-12-16，macOS arm64，隔离 HOME：日常编辑相关定向测试 44 项通过，完整 Rust 回归 **985 通过、11 忽略、0 失败**，严格 Clippy 和独立 Debug 构建通过。用合成输入验证配对、跨侧只读、书签导航、Markdown、查找框输入、过期替换、UTF-16 保存基线和置顶命令。真实桌面置顶、输入法与高 DPI 待验收。普通查找保留直接替换入口，高级查找先预览再确认。状态范围和操作见 [README](../README.md#标签与窗口)。

2026-12-15，macOS arm64，隔离 HOME：标题栏、主题、窗口、拖动、跨进程交接及 ASCII 索引定向测试 54 项通过；完整 Rust 回归 **971 通过、11 忽略、0 失败**，严格 Clippy、Debug 构建和 `git diff --check` 通过。标题栏模块此前单独通过 Windows x64、ARM64 编译检查；Windows x64 整包交叉检查受阻于 `ring` 缺少 `assert.h`。原生标题栏效果待实测。四边越界预览、往返移动及空窗口关闭请求使用合成输入离屏验证，另以测试子进程验证草稿交接。更早的 23 项 Python 测试、原生窗口冒烟和 Intel Mac 编译检查未在这批新功能上重跑。

拖出性能复测：在上述隔离环境设置 `LITETEXT_TIMINGS=1`，使用 `test --locked -q -- detached_window_prepares --nocapture`。查看 `tab.capture`、`tab.write_offer`、`tab.read_decode_index` 和 `tab.install_backup`。结果见[进度记录](PROGRESS.md)，不代表真实开窗总耗时。后续桌面验收时分别观察首次越界、边缘来回移动和松手到新窗口可编辑的延迟。

可单独运行测试过滤词 `unsaved_logs_to_new_tab_count_undo_and_deduplicate_in_source_order`，见[跨标签集成测试](../src/advanced_search/tests.rs)。两个未保存标签分别为 `ignore\nreq-7 发起\nreq-7 接收 req-7` 和 `req-7 发起\nunrelated\nreq-7 完成`（`\n` 表示换行）。查 `req-7` 应为 5 处、4 行；提取到新标签，直接「重复计数」得到 3 行、次数依次为 2／1／1。撤销恢复 4 行，再「保序去重」得到 3 行。两个源标签保持不变。不要先去重再计数。

## 5. v0.4.0 正式版还缺什么

- [ ] 经用户确认后准备完整候选提交，核对[主分支 CI](../.github/workflows/ci.yml)和[发布工作流](../.github/workflows/release.yml)对应的候选提交、测试、严格 Clippy、原生冒烟与产物。普通推送 `main` 不发布；重跑旧标签也不会带入新修复。
- [ ] 按[实机验收表](RELEASING.md#发布验收建议)在隔离测试机逐格记录：macOS arm64／amd64、Windows amd64／arm64 各自的安装版与便携版、Linux amd64，共五个平台组合、七种分发场景。验证首装与升级、安装前失败、启动失败回退、草稿与偏好恢复及原文件哈希。记录版本、提交、系统、脱敏证据和问题编号。
- [ ] 核对七份主包、五份旧更新器兼容副本、含 12 条记录的 `SHA256SUMS` 与中文更新说明；五份 build-info 仅供 CI。未通过的项目保持待验收，发现数据丢失、错误覆盖、回退失败时阻止发布。发布流程与权限以[发布手册](RELEASING.md)为准。
