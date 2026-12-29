# LiteText 开发交接 · v0.6.0

**v0.6.0** 基于 [v0.5.2](https://github.com/Heartfilia/LiteText/releases/tag/v0.5.2)（`a8ab424`），聚焦编辑体验、性能与数据安全。见[更新说明](releases/v0.6.0.md)与[发布页面](https://github.com/Heartfilia/LiteText/releases/tag/v0.6.0)。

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

### 2026-12-29 · v0.6.0 版本交接

- [实机验收表](RELEASING.md#v060-实机检查表)和[离屏基准](PERFORMANCE.md)分别记录人工验证范围和本地测量结果。以下记录按开发时间倒序排列，各轮数字对应当时的工作区。发布产物以 GitHub Release 的七份安装包与 `SHA256SUMS` 为准。
- 每页最多 512 行。页首的文档位置保持 `usize`；页内偏移、行长和列数可用 `u32` 时每条记录为 16 字节，任一值超界则整页转回 `usize`。编辑时在原指纹数组中移位、填充；测试覆盖超界、重新压缩、跨页插入删除及撤销。每个语法缓存保留最多 512 个前缀检查点，先前的着色结果最多 7 份且合计不超过 1 MiB（只计字符串和 token 数组容量），当前结果单独保留。
- 更新重启时 `updater::startup` 区分旧助手和新助手。新助手的 45 秒期限仅在收到同版本恢复标记时延长至启动后 180 秒；确认与超时竞争同一个不可覆盖的目标。启动确认前不接受正文输入，恢复或确认失败时退出候选进程。新版的成功回执放在本次助手目录，旧助手仍使用共享文件。等待 120 秒后仍无有效回执时保留一次性交接快照。v0.5.2 发起的升级须单独实测。
- 本机隔离结果：Rust 1290 通过、26 忽略、0 失败；Python 28 通过；严格 Clippy、定向 rustfmt、Intel Mac 类型检查、Windows x64 / ARM64 临时工程及更新探针类型检查通过。Windows 临时工程跳过原生 TLS 与资源嵌入，有两项未使用构建依赖警告。未运行原生窗口、Windows 安装探针或 Linux 构建。macOS arm64 `target/debug/litetext` 已单独编译（11:11:38，82,715,496 字节），未启动。

### 2026-12-29 · 编辑保护与多标签内存（未发布）

- 先在 `large_editor::show` 应用待跳转选区，再处理输入。`global_selection_input` 按事件顺序执行全选、文档首尾导航和历史命令。`take_pointer_input` 只暂存点击后的编辑事件，等正文或行号命中确定后再以文档坐标应用。不要对跨越未显示正文的显示片段直接做替换；发现局部差异与源范围不符时取消并提示。
- `line_endings::protect_composition` 在原生和文档级输入前保护组字，`ime::Preview` 使用临时正文；超长行的确认输入清除临时显示并使用实时选区。`line_endings::Buffer` 和 `join_range` 使普通与窗口化文档在单光标删除时完整处理 CRLF。显式选区和右键行操作继续按各自语义处理。
- `src/editor_regressions/document_safety.rs` 覆盖同帧输入、组字、分屏、切换、撤销与恢复；`stability_tests::recovery_safety::newer_edits_after_staged_save_survive_restart_and_disk_conflict` 覆盖后台保存和同大小同时间戳的外部修改。
- `LoadedFile` 移除了仅在没有正文时才会读取的逐行字符串副本；文本行数取自 `draft_text` 或窗口化索引。大文档扩容只在空间不足时额外预留 64 KiB～1 MiB。32 标签三轮隔离测试中，全部编辑后的堆内存中位数为 99.11 → 89.48 MiB。详见[性能记录](PERFORMANCE.md)。
- `scripts/benchmark_macos.py --release --runs 3` 三轮各 11 个测试进程通过。4 MiB 粘贴处理 14.118 ms，48 KiB / 1 MiB 切换帧 2.785 / 0.494 ms。先保留同步粘贴，继续测更大载荷、首帧上屏时间和长期混合使用中的语法与 Markdown 缓存。原生实机验证需另外安排。
- 隔离验证：Rust 1280 通过、24 忽略、0 失败；Python 27 通过；严格 Clippy、定向 rustfmt、Windows x64 / ARM64 临时工程类型检查通过。临时工程跳过原生 TLS 和资源嵌入，保留 `semver`、`winresource` 未使用警告。macOS arm64 `target/debug/litetext` 已单独编译（10:20:18，82,664,456 字节），未运行。系统 IME、文件锁、升级及回退仍需原生平台验收。

### 2026-12-28 · 选区与视口（未发布）

- 三击正文、点击和拖动行号使用真实字符选区。以行首到下一行行首为界，保留源 LF／CRLF；末行以 EOF 为界。行号菜单保留「直接右键复制本行」以及剪切／清除时保留行结构的行为。
- `editor::finish_scroll` 处理已有动画，显式定位继续使用 `pending_selection`。大文本用文档坐标复制，显示时才裁剪到当前片段；不要用截断后的控件选区覆盖文档范围。复制和全选保留 JSON 折叠。
- `large_editor::State::project_window` 在超长行占满 64 KiB 显示预算前给后续可见行预留空间。行内选词的终点限制在本显示行内，真实换行之后才映射到下一行。`editor::select_on_click` 在松开鼠标当帧同步光标笔画和输入法位置。回归时同时检查绘制坐标、裁剪范围、文档位置和复制内容。
- `src/editor/tests/selection.rs` 和 `src/scroll_motion/tests.rs` 覆盖非零横纵位置、40 万字符长行、片段中间的菜单、反向选行、只读、折叠、撤销、分屏及两种滚动手感。发布前再用原生鼠标、触控板与系统剪贴板复测。
- 大文本同帧先输入再全选时，先按原选区提交编辑，再选中更新后的全文，避免输入误替换可见片段。隔离回归：Rust 1261 通过、23 忽略、0 失败，Python 25 通过；严格 Clippy、Windows x64 / ARM64 临时工程类型检查和 macOS arm64 Debug 编译通过。

### 2026-12-28 · 基础内存与字体加载（未发布）

- `src/fonts/face.rs` 校验 TTC/OTC 的索引、目录和表范围，在内存中重定位所选字面的表，保留所有字形。单字面提取上限 32 MiB；无法单独加载时，最多读入 128 MiB 的完整文件并使用原索引。不要把重定位后的索引写回用户配置。
- egui 0.31 会为自有字节建立副本。固定系统回退使用有限的 `OnceLock` 槽，在当前进程内提供只读字节。切换自选字体时旧字面可释放；字体列表按路径和索引缓存，原始字节最多 4 项、合计 32 MiB。macOS 优先解析苹方简体常规字面，避免额外装入冬青黑体常规字面。
- `fonts::face::tests` 在五档 DPI 比较原始集合与提取后字面的排版和图集像素。`perf::resources::benchmark_empty_workspace` 默认走实际工作区字体，`LT_BASE_FONTS=1` 对照原有基础字体。详见[性能记录](PERFORMANCE.md)。
- macOS arm64 隔离回归：Rust 1247 通过、23 忽略、0 失败；Python 25 项、严格 Clippy、Windows x64 / ARM64 临时工程类型检查、10 项 macOS 性能脚本和独立 Debug 编译通过。原生窗口和 Windows、Linux 实装字体待实机复测。

### 2026-12-28 · 空闲资源与关页内存（未发布）

- 最终移除标签统一经过 `retire_file`，在 `App::update` 末尾调用 `release_retired_tabs`。`src/tab_resources.rs` 负责编辑器双侧、查找框、Markdown 动态块和单元格、HEX 预览等控件缓存。新加动态编辑器时登记 `track_editor`。误关恢复的 20 项 / 32 MiB 预算保持原样。
- `src/tab_transfer/watch.rs` 使用 kqueue、inotify、Windows 目录变化通知监听窗口目录。空闲兜底扫描 2 秒；候选目录创建早于 `ready` 时短期轮询。系统通知只负责唤醒收件线程，仍须通过原租约、认领、备份和接收确认。
- `background_io` 仍执行外部文件检查，未发生可见变化时由下一次正常帧消费结果。`caret_motion::paint_edit` 只在空闲控件绘制期间取消 egui 预扣的一帧时间；结束后恢复 `predicted_dt`。窗口设置仅记录成功写入的版本，失败后重试。
- 本轮 Rust 1241 通过、22 忽略、0 失败，新增两项手动基准已单独运行，见[性能记录](PERFORMANCE.md)。Python 25 项、严格 Clippy 和 Windows 双架构临时工程类型检查通过。待验收原生资源、真实跨窗口唤醒与 Linux 构建。

### 2026-12-28 · 数据安全复查修复（未发布）

- `scratch` 同步刷新和替换前检查镜像指纹；目标获锁失败时断开旧引用，待新会话提交再退休。`recovery::Deferred` 把仍争锁的记录带入 v2 快照，保留编号和占用保护；恢复线程共享 200 ms 重试时间。`Runtime::finish_workspace` 在登记锁内完成发布并先释放镜像租约。锁超时后保留窗口登记与待保存配置。
- `ime::Preview` 为普通、视口、Markdown 实时和表格编辑器提供临时文字与独立撤销状态。只有确认文字进入正文。`ordered_paste` 保留单独粘贴的快速路径，组合按键在粘贴前先由编辑器处理。传统编码保存须无损读回。
- 目标窗口关闭恢复时拒收无法可靠备份的关联文件修改。`apply_restored` 不再删除一次性交接文件，新版须先成功发布启动确认，再收到助手的成功回执；回退不带确认参数。跨卷复制仅清理本次创建的临时目录。普通替换共用 `text_tools/replacements.rs`，限制结果、命中记录与索引行数。
- 定向测试：`recovery_safety`、`input_safety`、`linked_edit_survives`、`update_handoff_is_one_shot`、`registry_timeout`、`preference_lock_timeout`、`oversized_capture_expansion`、`cross_volume_staging`。继续使用下方隔离环境，原生升级、文件锁、输入法与资源压力待平台验收。
- 本轮 macOS arm64 隔离回归新增 16 项，Rust 1235 通过、20 忽略、0 失败；Python 25 通过，严格 Clippy 和独立 Debug 编译通过。Windows x64 / ARM64 临时工程类型检查通过，跳过原生 TLS 和资源嵌入。未启动桌面程序或操作实际用户数据。

### v0.5.2 后续 · 滚动、行间距与界面动效（未发布）

- 「系统设置 → 操控设置」（Controls）沿用 `shortcuts_page` 和原导航控件 ID。`src/shortcuts.rs` 把关闭标签方式、滚动手感、滚动速度、界面动效和快捷键分组放在同一滚动区域，录入提示与冲突信息保持可见。命令面板支持按新旧名称及三项设置名称搜索。
- `src/scroll_motion.rs` 在 `raw_input_hook` 里匹配上一轮的文档区域、图层和滚动控件 ID，再由当前视图 `begin` / `finish` 交给 egui 处理一次。集中测试在 `scroll_motion::tests`，离屏重放也要先调用 `raw_input_hook`。丝滑模式直接交付 Point，仅 Line / Page 做时间衰减；经典使用 egui 原逻辑。具体设备的上报单位由系统和驱动决定。
- `src/typography.rs::LineSpacing` 独立控制行框，`editor::anchor_line_spacing` 给每个普通或大文本视口保留顶部行位置。Markdown 渲染与对比视图、表格和 HEX 延续专用排版。实机验证各档中英文输入法、长行换行及分屏选区。
- `src/ui_motion.rs` 仅改变标签背景、控件和部分工具窗口的过渡，保留真实交互区域及未保存标记。下拉弹层背景保持不透明。`src/large_editor.rs::EditMetrics` 在一次遍历中统计字符、UTF-16 单元和换行，重点回归 `edit_metrics_cover` 和 `incremental_index_matches`，见[性能记录](PERFORMANCE.md)。

### v0.5.2 后续 · 第二轮大文本性能修复（未发布）

- `src/large_editor/lines.rs` 按最多 512 行一页存储相对字节与字符位置、行长度和显示列数。新建或更新页时重新统计最大列数及不含换行的正文长度。跨页替换要同时调整后续页的行号、字节和字符起点。行索引属于文档，分屏共享；换行、折叠和滚动映射仍属于各自视口。
- 关闭自动换行且未折叠时，`visual_rows`、`visual_starts`、`visible_lines` 均可为空。请使用 `visual_start`、`visual_total`、`line_at_row` 等方法处理行号、缩略图与滚动定位。修改标记按块比较行指纹，`src/large_save.rs` 在后台保存成功后使用对应编辑器的版本号。
- `src/line_endings.rs` 在实际收到回车事件后才取缩进。大文本路径使用行索引，保留输入法确认键过滤。`src/text_tools.rs` 从事件队列取出大段粘贴内容，按选区先后位置替换，支持反向选择。重点回归 `paged_coordinates`、`unwrapped_rows`、`enter_at_depth`、`bulk_paste_respects`、`first_edit_after_staged_save` 和 `block_boundaries_preserve`。
- `scripts/benchmark_macos.py` 新增中部输入帧和粘贴处理计时，见[性能记录](PERFORMANCE.md)。正文仍使用连续 `String`，中部插入需要移动后续文本；极长行、开启自动换行及大 JSON 折叠仍需单独评估。

### v0.5.2 后续 · 固定文件与草稿恢复 P1（未发布）

- `src/recovery.rs` 仅在没有工作副本、固定原文件读取失败时设置 `DiskState.unavailable`。此时 `draft_text` 为空缺，没有可保存的正文或磁盘基线。普通未固定文件维持原有跳过行为。已有正文的外部丢失、修改镜像损坏仍走各自的冲突与核对流程。
- `src/background_io.rs` 在后台检查路径是否恢复为可读普通文件，`src/external_files.rs` 和 `src/reload.rs` 复用可取消、核对版本与文件身份的读取任务。相同状态失败后等待下一次变化或用户手动重试。v2 会话按原顺序保留固定文件与草稿，避免占用暂不可用的原路径。
- `src/scratch.rs` 用同一套文件名规则分配、索引和扫描新镜像。旧特殊名称镜像若仅由扫描发现，须核对旧命名规则、标题、索引、身份及正文指纹，独立导入后保留原件。停用恢复时，单靠目录索引的备份须满足 64 MiB 上限，同步写入前复核已有草稿内容。保留上一次快照引用的镜像。
- `Record::mirror_text` 与目录扫描按原始 UTF-8 读取未命名草稿。真实文件及带编码签名的编辑镜像继续按各自编码处理。重点回归：`unavailable_pin`、`disabled_restore`、`excluded_mirrors`、`special_title`、`oversized_directory_only`、`draft_feff`。旧版本自身读取和重写数据时仍遵循旧逻辑。

### v0.5.2 后续 · 保存与恢复 P0（未发布）

- `src/scratch/rewrite.rs` 在租约下先写 `.litetext-rewrite-*.json`，再替换已经发布过的镜像。以最近一次会话的指纹为起点，保留前一版与待发布版的身份、编码、正文指纹。恢复过程仍要逐字节核实正文指纹。只在会话成功提交后清理对应记录和待移除镜像；移除前重新核对租约、身份与正文。
- `src/recovery.rs::merge` 在合并后的临时会话保留 `draft_origin`，`src/scratch/migration.rs` 使用来源区分不同旧窗口中独立创建的同名草稿。相同镜像的共享与私有快照仍只恢复一次。保留独立备份和不同编号草稿。
- `src/auto_save.rs` 使用编辑器组字状态及焦点控件的 IME 状态暂停计时。`src/large_save.rs::Staged::publish` 在最终替换前再次核对批准的磁盘字节，包含另存覆盖；在慢盘和网络盘上复测这次同步读取的耗时。
- `src/preferences.rs` 按窗口差异合并后在共享目录保留 `preferences.compat.json`，只存旧版会遗漏的偏好。`src/new_window/outputs.rs` 用 `open-paths-required` 区分旧版缺少登记与新版登记损坏；旧版记录可能滞后，不承诺跨版本同时编辑同一文件。旧版并存时暂停自动写回，允许手动保存经过校验的原文件和创建新文件。
- 重点回归 `scratch::rewrite::`、`scratch::migration::`、`large_save::`、`idle_save_waits_for_ime`、`legacy_peer_allows`、`v052_rewrite`。先前已产生且来源无法确认的副本不做批量清理。

### v0.5.2 后续 · 第一轮性能与稳定性（未发布）

- `LoadedFile.bytes` / `saved_bytes` 采用锁文件中已有的 `bytes::Bytes`，新读入和保存后共享存储。切换 HEX、编辑、换编码时替换当前缓冲；后台检查、草稿指纹和会话捕获保留旧版只读引用。恢复格式沿用 base64 和旧数字数组。只有确认从基线解码的干净文本才能调用 `prepare_loaded_changes`；恢复的修改仍须从旧磁盘内容构造基线。
- `src/large_editor.rs` 建索引时同时累计字符数、UTF-16 单元、换行、显示列数和行指纹。保留 `wrap_next` 的分屏交换和编辑失效逻辑。未测量行暂按一行处理，`fold_index` 统一构建可见行映射。
- `src/linkage.rs::matches_bytes` 按最多 128 KiB 分块核对到 EOF。`src/background_io.rs` 合并等待中的强制复查，任务完成唤醒界面。保留保存前后的身份、版本、外部改写和过期快照检查。
- [性能记录](PERFORMANCE.md)：三轮开发构建 128 MiB 加载 4.723 → 1.044 秒，峰值 RSS 549.50 → 292.95 MiB。隔离 HOME 完整回归 1159 通过、18 忽略、0 失败；Python 25 通过，严格 Clippy 通过。Windows x64 / ARM64 临时工程类型检查通过，跳过原生 TLS 和资源嵌入。原生空闲占用、真实升级与系统输入法仍待实机验收。

### v0.5.2 后续 · 工作区分组字体（未发布）

- 「工作区字体」直接展示正文、界面、代码与 HEX 三张卡片。`src/fonts/reading.rs` 定义三组默认字体，`src/fonts/page.rs` 管理分组选择、搜索、筛选、还原和许可展示。`src/preferences.rs` 读取旧版分组和单字体偏好，统一写入 `font_roles`。跨窗口按组独立合并，已安装字体的文件路径和 face 索引须一起更新。
- 纯文本和 Markdown 渲染正文使用 `reading-prose`，菜单和标签使用 `Proportional`，源码、行号、代码块及 HEX 使用 `Monospace`。egui 在下一帧应用新字体；在布局前通过 `fonts::prose` 核对已注册字族。大文件换行索引也区分正文和等宽角色。
- `assets/fonts/reading/` 中的三份 TTF 及 `OFL.txt` 必须随源代码保留，来源与转换方法见该目录的 README。运行 `preview_typography` 可离屏检查深浅主题、中英文及最小窗口。Windows 与 Linux 仍需在实际桌面核对混排与缩放。
- macOS arm64 隔离 HOME 完整回归：1147 通过、17 忽略、0 失败，严格 Clippy 通过。单独运行 `preview_typography` 通过。Windows x64 / ARM64 临时工程类型检查通过，跳过原生 TLS 和资源嵌入。

### v0.5.2 后续 · 共享工作区的旧草稿恢复（未发布）

- 正式版和 Debug 版共用工作区、配置和草稿目录。v0.5.2 重写 `.litetext-drafts.json` 时丢弃 `proof` 和 `imported`，还会重新扫描未登记的编号草稿。仅标记已导入或移除索引项都无法阻止旧版重开原件。
- `src/scratch/legacy.rs` 在独占租约下核对目录、会话、索引、标题和稳定可读的 UTF-8 正文。旧版无法证明导入前的内容未曾变化。`src/scratch/migration.rs` 在恢复线程检查镜像命名、内容、指纹和标签属性，优先保留活动副本；不同编号和独立工作副本不能仅按正文合并。缺少指纹的旧记录与已有指纹但校验失败的记录分开处理。
- 同步和后台恢复都在新会话发布后调用 `scratch_snapshot_committed`。先保存工作副本索引，再将核实过的原件移入草稿目录的 `LiteText Draft Backups/migration-*/`。每批独立保留原文件名和 `.litetext-migration.json`。旧版重写工作镜像后，须核对凭据、标题、工作文件名、指纹及独立备份的身份和实际字节，才能复用该镜像。
- 归档按窗口登记锁、草稿目录锁的顺序执行。`cache_cleanup::migration_guard` 检查其他窗口、保留会话、更新交接和 `unresolved-*.json`。归档前再核对租约、占用、索引、来源身份及内容。写入失败、来源变化或仍被引用时保留原件；不要直接清理备份或遗留锁。
- 优先跑 `scratch::migration::`、`stability_tests::`、`cache_cleanup::` 和 `new_window::`。用临时 HOME 交替运行 v0.5.2、修复前开发版和当前版的测试二进制；覆盖四副本、编号、编辑、归档失败、符号链接、窗口占用和中断恢复。Windows 文件锁及跨平台实际启动仍需实机验收。
- 未命名草稿另测旧版多轮重复导入。v0.5.2 遇到重名时可能只改标题，旧文件名仍带早先的编号。`renumbered_original` 仅在旧索引已标记 `imported`、标题和属性与已校验的当前标签一致、正文逐字节匹配时允许归档这份旧镜像。保留已经分配不同编号的标签，不用这条证据合并其他草稿。
- [开发记录](PROGRESS.md)列出 8 组交替测试和 9 组编号草稿复测的结果。本轮隔离回归 1171 通过、18 忽略、0 失败，Python 25 通过，严格 Clippy、Windows 双架构临时工程类型检查及独立 Debug 编译通过。实际工作区由用户启动修复版，成功保存会话与索引后才归档。

### v0.5.2 后续 · 文字输入手感（未发布）

- 「文字输入手感」提供「经典 / 丝滑」，新安装或缺少 `typing_feel` 字段时选中「丝滑」。为兼容旧版，「经典」仍写入 `Default`，也能读取 `Classic`；「丝滑」写入 `Smooth`。`src/caret_motion.rs` 实现约 80 ms 的 `ease` 光标跟随，`src/typography.rs` 的两行样例支持点击重播。删除擦除继续使用 `typing_effects`。
- `follow` 必须紧随 `TextEdit::show`，内嵌编辑器可用 `caret_motion::show`。egui 0.31 在光标亮起时最后绘制一条竖线；仅在两个端点都符合真实光标矩形时平移该线。升级 egui 时复查绘制顺序、图层坐标和 `IMEOutput`。保留 `src/ime.rs` 的真实候选框定位。
- egui 用选区标记组字串。仅跟踪 `Preedit` 产生的范围，重绘时核对控件和范围。`Disabled` 可能早于 `Commit`，两者之间仍要保留可见光标位置。单独收到空 `Preedit` 时，光标等约 33 ms 再回退，期间提交可直接转向汉字末尾。文字、选区和候选框无延迟。`Commit` 后请求重绘，若落点未变则延续已有动画。egui-winit 0.31 不传递拼音串内的光标偏移，仍以 `TextEdit` 提供的插入点为准。
- macOS arm64 隔离 HOME：1153 通过、17 忽略、0 失败，严格 Clippy 通过。Windows x64 / ARM64 临时工程类型检查通过，跳过原生 TLS 和资源嵌入。各平台真实输入法及不同刷新率下的输入手感待实机验收。

### v0.5.2 后续 · 恢复保护、保存队列与字体（未发布）

- `src/scratch.rs` 和 `src/recovery.rs` 为镜像保存文件身份与正文指纹。验证失败时保留可读内容并限制写回。草稿目录扫描要求元数据；只有名称或缺少归属凭据的文件不可自动删除。关闭恢复时保留上次会话引用的镜像，继续编辑的草稿分配新路径。
- `src/new_window/outputs.rs` 在各窗口私有目录发布已打开文件、镜像和待处理路径的指纹。保存与导出检查其他活跃窗口；恢复尚未完成或登记不可读时提示重试。`src/large_save.rs` 处理连续保存和批量关闭；大文本手动保存期间新增的输入保持未保存状态。
- 冷启动登记后由后台任务合并会话。`src/scratch/worker.rs` 后台编码和暂存周期性镜像，退出及主动备份仍执行同步检查。Markdown 滚动复用最近的纹理，总量受 64 张、64 MiB 限制。
- `src/fonts/pingfang.rs` 在 macOS 内存中只加载苹方简体常规字重所需的表。更新后核对旧自选字体、字号、间距和 HEX 列对齐。当前字体偏好格式见上方「工作区分组字体」。
- 隔离 HOME 回归 1116 通过、17 忽略、0 失败，严格 Clippy 通过。Windows x64 / ARM64 仅做临时工程类型检查，跳过原生 TLS 和资源嵌入。仍需真实平台验证字体、跨窗口文件操作及更新重启。

### v0.5.2 后续 · 稳定性修复（未发布，2026-12-24）

- 恢复记录使用原始字节或 SHA-256 指纹核对磁盘。核对失败、旧镜像缺少指纹时保持冲突，禁止自动覆盖；同路径的不同工作副本只让一个标签关联原文件。镜像消失时尝试补写，镜像变化后避免误删。无法读取且没有正文的记录提示用户，并尝试保留 `unresolved-*.json`。
- 关闭会话恢复后，启动登记、同步备份及后台任务都保留原快照。未可靠备份的草稿会阻止直接退出。应用内更新通过同一窗口 ID 的 `update-session.json` 交接，正常启动使用新 ID；检查更新回退时一并验证未保存的本地文件和草稿。
- `src/large_save.rs` 在后台准备至少 4 MiB 的文本保存。返回 `false` 可能表示任务仍在运行，只有提交成功才递增 `saved_generation`。保持保存、全部保存、自动保存、退出和跨窗口传输对文件身份和版本的核对。批量关闭对话框列出待处理文档。
- `src/markdown/images.rs` 按可见区域加载并限制后台任务和纹理缓存，HTTP(S) 图片默认关闭。共享偏好按窗口改动合并。保存和导出共用目标占用检查。中英文使用说明见 [README](../README.md) 和 [English README](../README.en.md)。
- macOS arm64 隔离 HOME：Rust 1104 通过、17 忽略、0 失败；严格 Clippy 通过。`src/stability_tests.rs` 覆盖恢复、更新交接、关闭、保存与导出。32 MiB 合成日志计时可单独运行 `cargo test --locked benchmark_staged_log_save -- --ignored --nocapture --test-threads=1`。Windows x64 / ARM64 临时工程类型检查通过，略过 TLS 原生依赖和资源嵌入。真实窗口、原生安装升级及回退仍待实机验收。

### v0.5.2 后续 · 共享配置（未发布）

- 仅 v0.5.2 负责旧配置迁移。开发版 `config::Files` 只在 `root` 读写共享配置，`data` 用于窗口登记、草稿、会话恢复和本地历史。`new_window::Startup` 不再导入数据目录根部的 `app.ron`。缺少 `preferences.json` 时使用默认偏好，避免窗口快照把已删除的偏好写回来。
- 隔离 HOME 完整回归 1083 通过、16 忽略、0 失败，严格 Clippy 通过。Windows x64 / ARM64 临时工程类型检查通过，略过 TLS 原生依赖和资源嵌入。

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
    env = dict(os.environ, HOME=home, USERPROFILE=home, XDG_DATA_HOME=home+'/data')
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
