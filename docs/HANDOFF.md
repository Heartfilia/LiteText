# LiteText 开发交接 · v0.5.2

**v0.5.2** 基于 [v0.5.1](https://github.com/Heartfilia/LiteText/releases/tag/v0.5.1)（`bcd2b96`），包含共享配置迁移和应用内更新成功后的清理。见[更新说明](releases/v0.5.2.md)与[发布页面](https://github.com/Heartfilia/LiteText/releases/tag/v0.5.2)。

## 1. 接手先确认现场

在项目根目录执行以下只读检查，结果若与快照不同，先确认新增工作，不要按快照覆盖现场：

```sh
pwd
git status --short --branch -uall
git rev-parse HEAD origin/main
git diff --stat
git diff --cached --stat
```

- 开发环境：macOS Apple Silicon，分支 `main`。v0.4.0 为双命名过渡版本，保留其原有附件；v0.5.0 只发布带版本号的主包与校验清单。
- `git diff` 不列出未跟踪文件，提交前需核对所有新增源码和脚本，排除 `.DS_Store` 等系统文件。
- **不要启动或关闭用户的 LiteText、直接运行 Debug 程序或用真实用户资料测试。** 普通启动可能改写恢复记录。不要读取、清空或替换日常偏好、草稿、会话和原文件。下面的回归使用临时 HOME；窗口测试或真实升级另行征得同意并使用隔离环境。

## 2. 目标、进度和优先级

LiteText 是 Rust 2024 + eframe/egui 0.31 的轻量原生编辑器，面向临时编辑、日志整理、结构化文本和只读 HEX。优先本地处理、可撤销和数据安全，不做 IDE。本轮不重写大文件存储。

### v0.5.2 · 用户配置迁移（2026-12-22）

- 新增 `src/config.rs` 和 `src/config/tests.rs`。`config::Files` 区分共享配置根目录 `root`（`~/.litetext/`）和应用数据根目录 `data`（旧版配置所在位置）。更新器复用 `config::profile_dir()`。测试和原生冒烟仍可通过 `preferences.path_override` 指定隔离位置。
- `new_window::Startup` 在加载私有窗口状态前补齐 `last-settings.json`，包括更新重启。`window.json` 在构造视口时加载，`preferences.json` 在恢复窗口后加载，优先于窗口中的偏好。`history_root()` 继续使用 `data/local-history/`。
- 隔离 HOME 回归 1083 通过、16 忽略、0 失败；严格 Clippy 和 Python 25 项通过。Windows x64 / ARM64 临时工程类型检查通过，略过 TLS 原生依赖和资源嵌入。跨平台实机升级仍待验收。

### v0.5.2 · 成功更新后清理

- `src/updater/cleanup.rs` 和 `src/updater/cleanup/tests.rs` 为新增文件。助手成功提交后清理本次暂存；从旧客户端升级时，新版在收到匹配的成功结果后，通过启动参数、安装计划、实际运行路径及更新锁复核并补清。macOS 只处理布局、应用标识和版本符合要求的旧包，Windows 安装版核对 `current.txt` 和版本标记。
- 隔离 HOME 回归 1075 通过、16 忽略、0 失败；严格 Clippy 和 Python 25 项通过。Windows 两架构在临时工程中交叉检查通过，更新助手与安装版、便携版的真实交接仍需平台验收。

### v0.5.0 后续 · Windows 文件唤回

- 新增 `src/file_open/activation.rs` 和 `src/new_window/activation_tests.rs`。普通文件启动先经 `new_window::start_for_paths`，利用现有窗口锁和 `tab_transfer` 收件线程匹配路径；窗口回复后再决定是否创建新窗口。旧窗口缺少 `file-activation-v1` 标记时跳过，5 秒内未确认的路径按原流程打开。启动锁 `file-open.lock` 位于应用数据目录。
- 隔离 HOME 回归 **1071 通过、16 忽略、0 失败**，严格 Clippy 通过。`cargo test --locked activation_tests` 可单独复测。临时工程略过 TLS 原生依赖和 Windows 资源嵌入后完成 Windows x64 / ARM64 类型检查，实机需确认 Explorer 文件关联指向新版，尤其是最小化窗口还原和前台焦点。

### v0.5.0 后续 · 工作区字体与字距

- `src/main.rs` 的 `font_ui` 包含「文字删除特效」开关。`src/typography.rs` 的「默认」「宽松」两档间距仅改变水平方向，统一沿用原舒适档行高。`src/editor.rs` 的 `native_row_height` 直接读取字体度量，供 HEX 和 Markdown 分栏使用。
- `src/typography/alignment.rs` 与 `src/typography/alignment/tests.rs` 是新增文件。应用启动和测试均在字体图集上传前注册绘制校正。仅绘制副本可截取视口附近的行，原始布局仍供命中和编辑使用。避免在各模块重复调整基线。字体列表中的图片预览由 `src/fonts.rs` 独立栅格化。

### v0.5.0 第十轮 · 缩进参考线

- `src/text_tools.rs` 的 `Tools.indent_guides` 默认关闭。`src/editor.rs` 和 `src/large_editor.rs` 在 TextEdit 前预留绘制位置，`src/indent_guides.rs` 复用已排版的可见行和字形坐标，按层级合并线段。普通和大文件共用逻辑，分屏各自裁切。
- 二分定位可见行，向上最多补看 8 行，单行前缀上限 256 个字形。父级滚出布局窗口时，必要时结合开头最多 1 KiB / 32 行估算两空格或四空格层级，混合缩进的屏外父级属于近似值。设置隔离 `LT_VIS` 后运行 `cargo +1.100.0 test --locked preview_indent_guides -- --ignored` 可生成深浅色预览。

### v0.5.0 第九轮 · 1× 文字清晰度

- `src/tool_ui.rs` 在 1× 直接排版短标签；`src/typography/raster.rs` 在 egui 0.31 的 `on_end_pass` 中调整 1× 字形图集待上传区域，避开白点和矢量圆点，保留缓存原图。多种倍率同时存在时 egui 会强制覆盖整张图集，回到单一 1× 后请求一次重绘恢复。升级 egui 时复核此行为。
- `src/tool_ui/display_tests.rs` 覆盖增量上传、跨倍率恢复和深浅色对比。设置隔离的 `LT_VIS` 后执行 `cargo +1.100.0 test --locked preview_display_sampling -- --ignored` 可生成 `typography-1x.png`。实际跨屏拖动与阅读体验待验证。

### v0.5.0 第八轮 · 文字间距

- `src/typography.rs` 定义文字间距档位与预览，`src/preferences.rs` 持久化 `text_spacing`。`src/editor.rs` 和 `src/large_editor.rs` 在布局前应用参数，大文件换行缓存键包含间距档位。表格绘制与编辑框共用单行字距。HEX 和 Markdown 分栏保留独立行高。
- `src/typography/tests.rs` 校验多种显示比例下混排文本的高亮边界与换行。将 `LT_VIS` 指向隔离的临时目录，运行 `cargo +1.100.0 test --locked preview_typography -- --ignored` 可生成对比图和设置页截图。

### v0.5.0 第七轮 · 表头筛选与选列复制

- `src/data_tools/columns.rs` 负责表头筛选、选列、复制和「更多」菜单，替代工作区的表格悬浮窗。表头文字选列，箭头打开菜单。`TableView.options` 保存当前标签已应用的筛选与排序，不写入偏好；尚未应用的输入和选列状态只属于当前表格。
- `src/data_tools/scan.rs` 的 `csv_matches` 同时用于解析和单元格修改后的筛选判断。多列条件按“且”组合。复制、导出和提取按当前结果行序、从左到右的所选列输出 TSV。独立分析窗口仍使用原单列控件。

### v0.5.0 第六轮 · 表格单元格编辑

- `src/data_tools/cells.rs` 负责工作区单元格输入和提交。`src/data_tools/scan.rs` 保留记录原始字节位置；提交前核对标签、版本、已应用筛选、字段边界和编码，随后走 `text_tools::replace_range`。单次提交更新该条记录、后续偏移与筛选结果；撤销和重做使用原文编辑器历史，后台重新解析。
- 工作区双击数据格或 F2 编辑，双击行号定位；独立工具继续只读。单格上限 64 KiB。已提交的修改参与正常保存；编辑未确认时暂停该标签的空闲保存和自动重载。回归时注意输入法确认、同帧保存、筛选后修改记录、跨行引号及原文/表格跨视图撤销。

### v0.5.0 第五轮 · CSV / TSV 表格工作区

- `src/view_picker.rs` 是 Markdown 和 CSV / TSV 共用的状态栏视图菜单，放在换行格式右侧。收起只画当前模式图标，展开显示各模式名称；预览时保留换行格式和视图入口，禁用原文转换。
- 入口与限制见[表格工作区](../README.md#csv--tsv-表格工作区)。`src/data_tools/workspace.rs` 负责后缀识别、视图切换与工作区表格。`EditorState.table_view` 只保留当前会话的显示和筛选配置，`LiteTextApp.table_workspace` 只缓存活动表格及其可取消的后台任务。切换原文或定位时用 `leave_table()`，不要清掉标签的配置。独立数据窗口与实时追踪仍由 `data_tools` 管理。
- `src/data_tools/view.rs` 共用筛选控件和虚拟表格。`src/data_tools.rs` 的 `finish_data` 共用跳转、提取与导出。切换回来时先按最后应用的条件解析，避免把尚未应用的输入混进结果。`src/data_tools/workspace/tests.rs` 包含离屏交互测试；将 `LT_VIS` 设为临时目录后用 `cargo +1.100.0 test --locked preview_workspace_tables -- --ignored` 生成预览。

### v0.5.0 第四轮 · 悬浮按钮、混排与选区处理

- 主面板有关闭、展开和悬浮三种状态。菜单、命令面板与子工具返回均可恢复展开。悬浮按钮使用单独的 egui Area，拖动不移动主面板。
- `src/tool_ui.rs` 的 `label_job` 只处理界面文字。`src/text_processing.rs` 的 `replace_in_place` 让选区改写与定位跳转分开；`src/large_editor.rs` 复用行索引与不变的未换行行高。复测选区跳动时观察操作后的连续两帧，不能只检查最终偏移。测量方法和边界见 [开发记录](PROGRESS.md)。

### v0.5.0 第三轮 · 文本处理界面

- `src/text_processing/launcher.rs` 负责分类、窄窗口导航和操作入口；`src/tool_ui.rs` 负责工具窗口、图标、动效和主题对比度。局部样式只在窗口内部生效。`src/text_processing/captures.rs` 可在隔离环境中设置 `LT_VIS` 为已有的临时目录，运行 `cargo +1.100.0 test --locked preview_tool_windows -- --ignored` 保存合成数据的离屏预览。
- 子工具的返回和关闭走同一条清理路径。返回时再打开对应分类；关闭剪贴板对比后仍须消费已经请求的粘贴事件，避免误写编辑器。保存基线和本地历史对比使用独立标题栏，不显示返回文本处理按钮。

### v0.5.0 第二轮

- `src/save_all.rs`：当前窗口按文档 ID 和版本排队，在本帧编辑完成后分帧调用原有保存流程。取消另存为、覆盖或失败提示会停止本批次。`src/auto_save.rs` 在队列执行时暂停自动保存。
- `src/local_history.rs`、`src/local_history/tests.rs`：默认关闭。`commit_save` 在写盘前捕获即将被覆盖的文本，仅在写盘成功后记录快照。`src/preferences.rs` 保存开关、期限、总容量和目录排除项；`src/text_diff.rs` 复用只读快照对比。测试同时隔离偏好和恢复目录。
- `src/json_view.rs`、`src/json_view/model.rs`、`src/json_view/tests.rs`：基于原文位置建立树索引，后台解析和对比，按文档 ID 和版本复核定位。对象键按解码结果与重复次序配对，数组按下标比较，数字保留原写法。

### v0.5.0 第一轮

- `src/advanced_search/folder.rs`、`src/advanced_search/folder/tests.rs`：目录遍历与可取消的磁盘搜索。复用高级查找匹配器和定位逻辑，跳转时复核磁盘状态与工作副本。新增 `walkdir` 直接依赖；快捷键、文本处理和命令面板均已接入。
- `src/data_tools/highlights.rs`：日志视图的四组关键词高亮。`src/data_tools.rs`、`src/data_tools/view.rs`、`src/data_tools/tests.rs`：结果导出。写盘复用 `advanced_search::export`，对当前窗口打开的原件及其路径别名做保护。
- `scripts/verify_release.py`、`scripts/release_names.py`、`scripts/test_verify_release.py` 和 `.github/workflows/release.yml`：停止生成五份旧名副本，保留更新器读取历史包的能力。

### v0.4.0 历史开发快照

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
| 发布记录 | 五平台 CI 已通过，v0.4.0 七份主包、五份兼容副本和校验清单已发布。真实安装升级和回退另行验收。 |

以上十轮改动纳入 v0.4.0，详见[更新说明](releases/v0.4.0.md)。工作区与数据管理、流式只读与性能见[后续规划](ROADMAP.md)。

## 3. v0.4.0 基线代码清单与入口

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
        ['test', '--locked', '-q', '--', 'save_all::', 'local_history::', 'json_view::', 'shortcuts::', 'editing::', 'command_palette::', 'text_processing::', 'settings_popup_tests::', 'text_diff::', 'file_actions::', 'preferences::', 'auto_save::'],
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

v0.5.0 后续字距调整：`src/typography.rs` 保留 `Compact`（默认）和 `Comfortable`（宽松），旧配置中的 `Airy` 作为 `Comfortable` 的反序列化别名。隔离 HOME 回归 **1054 通过、16 忽略、0 失败**，严格 Clippy 和两档字距离屏预览通过。

v0.5.0 后续全局混排：macOS arm64 隔离 HOME 回归 **1066 通过、16 忽略、0 失败**，严格 Clippy 通过。另行运行 `preview_typography`、`preview_display_sampling`、`preview_workspace_tables`、`preview_tool_windows` 四项离屏预览。Windows x64 / ARM64 MSVC 仅在临时工程中交叉检查字体加载、绘制和 Windows 专项测试代码；整包交叉检查受限于本地缺少 Windows C 头文件。待 Windows 实机运行 `cargo test --locked -- windows_system_fallbacks_align_across_dpi mixed_script_ink typography::alignment`，核对微软雅黑和其他已安装候选、125% / 150% 缩放及跨屏切换。

v0.5.0 第十一轮：macOS arm64 隔离 HOME，完整 Rust 回归 **1053 通过、16 忽略、0 失败**，严格 Clippy 通过。另行运行三档字距离屏预览，验证切换时设置按钮及预览起点固定。

v0.5.0 第十轮：macOS arm64 隔离 HOME，完整 Rust 回归 **1053 通过、16 忽略、0 失败**，严格 Clippy 通过。另行生成缩进参考线深浅色预览，实际窗口体验待确认。

v0.5.0 第九轮：macOS arm64 隔离 HOME，完整 Rust 回归 **1050 通过、15 忽略、0 失败**，严格 Clippy 通过。另行执行显示倍率、工具窗口和表格离屏预览。

v0.5.0 第八轮：macOS arm64 隔离 HOME，完整 Rust 回归 **1049 通过、14 忽略、0 失败**，严格 Clippy 通过。另行执行文字间距离屏预览，原生显示器的实际阅读体验待确认。

v0.5.0 第七轮：macOS arm64 隔离 HOME，完整 Rust 回归 **1047 通过、13 忽略、0 失败**，数据工具专项含离屏截图 30 项通过，严格 Clippy 通过。表头菜单、多条件筛选、选列复制及提取导出已做离屏交互验证，原生桌面跨应用粘贴仍待体验。

v0.5.0 第六轮：macOS arm64 隔离 HOME，完整 Rust 回归 **1046 通过、13 忽略、0 失败**。数据工具专项含离屏截图 29 项通过，严格 Clippy 与独立 Debug 构建通过。原生平台的输入法、剪贴板和触控板交互待实机体验。

v0.5.0 第五轮：macOS arm64 隔离 HOME，完整 Rust 回归 **1041 通过、13 忽略、0 失败**。另运行数据工具测试（含手动离屏预览），24 项通过。严格 Clippy 与独立 Debug 构建通过。已核对深浅色和英文窄窗口预览；原生桌面的滚动、拖动和多屏缩放待体验。

v0.5.0 第四轮：macOS arm64 隔离 HOME，完整 Rust 回归 **1034 通过、12 忽略、0 失败**，严格 Clippy 通过。单独运行离屏预览；覆盖按钮拖动与恢复、连续选区转换和跨行操作、滚出选区后复制、各档缩放的混排对齐。原生窗口实际显示与输入仍待体验。

v0.5.0 第三轮：macOS arm64 隔离 HOME，文本工具定向测试 65 项通过；完整 Rust 回归 **1031 通过、12 忽略、0 失败**。新增忽略项为手动离屏截图测试，已另行执行。验证了只读文档选区、分类返回、窄窗口滚动、关闭与返回时停止日志追踪、主题对比度。严格 Clippy 和独立 Debug 构建通过。原生桌面的实际动效与多屏缩放待体验。

v0.5.0 第二轮：macOS arm64 隔离 HOME，定向测试 128 项通过；完整 Rust 回归 **1027 通过、11 忽略、0 失败**。严格 Clippy 和独立 Debug 构建通过。已验证合成文件保存冲突、自动保存历史、快照校验与恢复、目录排除、过期和容量清理，以及离屏 JSON 树点击与双标签定位。系统保存对话框及其他平台待实测。

2026-12-16，v0.5.0 第一轮：隔离 HOME，73 项定向测试通过；Rust 完整回归 **1011 通过、11 忽略、0 失败**，Python 脚本测试 25 项通过，严格 Clippy、独立 Debug 构建通过。目录选择、保存对话框与真实跨版本升级仍待实测。

2026-12-16，注入 `LITETEXT_VERSION=v0.4.0` 后在隔离 HOME 验证候选版本：macOS arm64 完整 Rust 回归（双线程）1001 通过、11 忽略、0 失败，Python 脚本 25 项通过。严格 Clippy、Intel Mac 测试目标编译检查通过。五平台发布与实际升级结果另行核对。

2026-12-16，发布命名：Python 脚本测试 25 项通过。首次并行运行 `updater::` 时更新检查冷却测试的手动请求断言失败，单测复跑通过，按 CI 双线程重跑更新器测试 40 通过、1 忽略，默认并行完整回归 **1001 通过、11 忽略、0 失败**。严格 Clippy 和独立 Debug 构建通过。尚未执行线上打包与跨版本真实升级。

2026-12-16，macOS arm64，隔离 HOME：数据与导航相关定向测试 59 项通过，完整 Rust 回归 **1000 通过、11 忽略、0 失败**，严格 Clippy 和独立 Debug 构建通过。合成文件与离屏交互覆盖日志追加、暂停跟随、恢复、替换与截断、JSONL 错误定位、过期书签、CSV 排序后定位、Unicode 导航。原生平台仍需测试高频追加与轮转、滚动与键位。追踪时暂停该标签自动保存及外部自动重载，停止后恢复常规检查。

2026-12-16，macOS arm64，隔离 HOME：日常编辑相关定向测试 44 项通过，完整 Rust 回归 **985 通过、11 忽略、0 失败**，严格 Clippy 和独立 Debug 构建通过。用合成输入验证配对、跨侧只读、书签导航、Markdown、查找框输入、过期替换、UTF-16 保存基线和置顶命令。真实桌面置顶、输入法与高 DPI 待验收。普通查找保留直接替换入口，高级查找先预览再确认。状态范围和操作见 [README](../README.md#标签与窗口)。

2026-12-15，macOS arm64，隔离 HOME：标题栏、主题、窗口、拖动、跨进程交接及 ASCII 索引定向测试 54 项通过；完整 Rust 回归 **971 通过、11 忽略、0 失败**，严格 Clippy、Debug 构建和 `git diff --check` 通过。标题栏模块此前单独通过 Windows x64、ARM64 编译检查；Windows x64 整包交叉检查受阻于 `ring` 缺少 `assert.h`。原生标题栏效果待实测。四边越界预览、往返移动及空窗口关闭请求使用合成输入离屏验证，另以测试子进程验证草稿交接。更早的 23 项 Python 测试、原生窗口冒烟和 Intel Mac 编译检查未在这批新功能上重跑。

拖出性能复测：在上述隔离环境设置 `LITETEXT_TIMINGS=1`，使用 `test --locked -q -- detached_window_prepares --nocapture`。查看 `tab.capture`、`tab.write_offer`、`tab.read_decode_index` 和 `tab.install_backup`。结果见[进度记录](PROGRESS.md)，不代表真实开窗总耗时。后续桌面验收时分别观察首次越界、边缘来回移动和松手到新窗口可编辑的延迟。

可单独运行测试过滤词 `unsaved_logs_to_new_tab_count_undo_and_deduplicate_in_source_order`，见[跨标签集成测试](../src/advanced_search/tests.rs)。两个未保存标签分别为 `ignore\nreq-7 发起\nreq-7 接收 req-7` 和 `req-7 发起\nunrelated\nreq-7 完成`（`\n` 表示换行）。查 `req-7` 应为 5 处、4 行；提取到新标签，直接「重复计数」得到 3 行、次数依次为 2／1／1。撤销恢复 4 行，再「保序去重」得到 3 行。两个源标签保持不变。不要先去重再计数。

## 5. v0.5.0 发布前验收

- [ ] 经用户确认后准备完整候选提交，核对[主分支 CI](../.github/workflows/ci.yml)和[发布工作流](../.github/workflows/release.yml)对应的候选提交、测试、严格 Clippy、原生冒烟与产物。普通推送 `main` 不发布；重跑旧标签也不会带入新修复。
- [ ] 按[实机验收表](RELEASING.md#发布验收建议)在隔离测试机逐格记录：macOS arm64／amd64、Windows amd64／arm64 各自的安装版与便携版、Linux amd64，共五个平台组合、七种分发场景。验证首装与升级、安装前失败、启动失败回退、草稿与偏好恢复及原文件哈希。记录版本、提交、系统、脱敏证据和问题编号。
- [ ] 核对七份主包、含 7 条记录的 `SHA256SUMS` 与中文更新说明；五份 build-info 仅供 CI。验证 v0.4.0 能发现并安装新版。发布流程与权限以[发布手册](RELEASING.md)为准。
