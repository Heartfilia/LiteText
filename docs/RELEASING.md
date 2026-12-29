# 发布与应用内更新

## 版本与 CI

- `cargo run`、普通 `cargo build --release` 均显示 **dev**，不读取 Cargo 包版本或任意本地 Git tag。
- 发布通过 `LITETEXT_VERSION` 注入 tag（例如 `v1.2.3`），构建时验证 SemVer。
- 版本 tag 由维护者手动创建和推送，助手不代建、不移动既有 tag。推送 `v*` tag 触发 `.github/workflows/release.yml`；普通 main 推送不发布。每个平台先测试、Clippy，再构建；全部成功才发布 GitHub Release。
- 七份主包统一使用完整 tag（如 `v0.5.0`）：`LiteText-<tag>-macos-<arch>.dmg`、`LiteText-<tag>-windows-<arch>-setup.exe`、`LiteText-<tag>-windows-<arch>-portable.exe` 和 `LiteText-<tag>-linux-amd64.zip`。`<arch>` 为 `amd64` 或 `arm64`，对应 Rust 的 `x86_64` 或 `aarch64`。Windows 安装包内的编辑器与便携版字节一致，应用内更新下载后者，不执行 Setup。
- v0.5.0 起：构建任务上传主包与内部 `build-info-*.json`。发布任务执行 `scripts/verify_release.py --prepare-publication --version <tag> --commit <sha>`，校验五平台的目标、版本、提交和七份文件的哈希，生成七条记录的 `SHA256SUMS`。Release 共八个项目附件，旧名称的多余文件会使验证失败。保留 v0.4.0 的原始附件作为旧客户端升级入口。
- 发布说明：随待发布提交准备 `docs/releases/<完整 tag>.md`，如 [v0.4.0](releases/v0.4.0.md)。按用户视角写清相对上一稳定版的变化、附件选择、升级和限制。工作流仅使用精确匹配的非空文件，并保留 GitHub 自动变更记录；不存在对应说明的 beta／rc 等版本仍只生成自动记录。推 tag 前核对所有陈述与实际候选版本一致。
- macOS 分别在 `macos-26`（`aarch64-apple-darwin`）和 `macos-15-intel`（`x86_64-apple-darwin`）上原生测试和打包，应用内更新按运行程序的架构选择 DMG。[GitHub 公告](https://github.com/actions/runner-images/issues/13045) 预计 Intel 托管镜像提供至 2027 年 8 月，届时需迁移构建和测试环境。
- Windows 构建由 `build.rs` 使用 winresource 将 `assets/app-icon.ico` 的多尺寸图像嵌入 EXE（资源管理器图标），不是仅设置运行时窗口图标；Windows 测试检查图标组与图像资源。macOS DMG 根目录附 `安装后打开失败查看.txt`，不自动执行隔离标记移除命令。
- `-rc.1` 等带连字符的 tag 发布为 prerelease；应用内查询 GitHub Releases 的 Atom 订阅并按 SemVer 选择当前平台的最高完整版本。稳定安装版只接受稳定版，beta／rc 安装版与 dev 同时接受稳定版和预发布版本；不会因发布时间顺序或 beta.9/beta.10 的字典序选错版本。
- 配置目标仓库：**Heartfilia/LiteText**。发布前必须把 Cargo.lock、源码、assets、scripts 和 workflow 一并提交。失败任务的重跑仍使用原 tag 的旧提交，不会自动带入 main 上的修复；请在包含修复的提交上手动创建新版本 tag。

示例（自行确认代码和版本后执行）：

```sh
git tag v0.1.1
git push origin v0.1.1
```

## 原生启动与功能冒烟

主分支 CI 和 Release 构建都会启动真实二进制，执行 SQL 格式化、Markdown HTML 导出、语言分组、命令面板、多光标移动与源码/动态标签布局检查，再创建原生窗口并绘制至少四帧后退出。Linux 使用 Xvfb；Windows/macOS 使用 runner 的图形会话。Release 使用 release 二进制，主分支 CI 使用 debug 二进制。

入口为 `--litetext-ci-smoke <report.json>`，在初始化用户会话、更新器与恢复逻辑之前分流；只使用临时文档，不读取真实偏好或草稿。运行器 `scripts/smoke_binary.py` 有 90 秒超时，核对版本、提交、OS、架构、帧数及完整检查列表；缺报告或旧报告不视为成功。

每个平台以 `smoke-<平台>-<架构>` artifact 保留 `report.json`、stdout/stderr（失败时同样尝试上传）。这些诊断 artifact 不混入 Release 安装包。冒烟失败会阻止后续发布，但它不是鼠标/键盘自动化，也不证明输入法、系统菜单或真实应用内更新已在目标机器验收；功能的深入回归仍由单元/UI 模拟测试覆盖。

本机运行（使用一个不存在的输出目录）：

```sh
python3 scripts/smoke_binary.py --binary target/debug/litetext --output /tmp/litetext-smoke-new --version dev --commit local --os macos --arch aarch64
```

运行会短暂打开一个测试窗口后自动关闭，不启动普通工作区。

## Windows 安装包

- 在 Windows 上安装 MSVC／SDK、Rust 和 Python。CI 的 `scripts/setup_windows_installer.ps1` 固定 Inno Setup 6 和简中翻译的来源与摘要，为后续步骤提供 `LITETEXT_ISCC`、`LITETEXT_CHINESE_ISL`、`LITETEXT_RC`。本地可分别指定编译器、中文 `.isl` 和资源编译器的绝对路径。
- 设置与应用构建一致的 `LITETEXT_VERSION`、`LITETEXT_COMMIT` 后，在仓库根目录先 `cargo build --locked --release --target x86_64-pc-windows-msvc`，再 `python scripts/package_release.py --os windows --arch amd64 --target x86_64-pc-windows-msvc`。ARM64 替换为 `arm64`、`aarch64-pc-windows-msvc`。打包需要干净的对应 staging 目录。
- 安装为当前用户创建开始菜单项，可选桌面和文件右键；默认根目录 `%LOCALAPPDATA%\Programs\LiteText`。快捷方式指向 `windows/launcher.rs` 编译的固定启动器，启动器验证 `current.txt`、`versions/<原始 tag>/.litetext-version`，转发参数到同目录 `LiteText.exe`。卸载按标记清理程序文件，不递归清空安装目录，不删除外部偏好与草稿。
- CI 使用测试 tag，Release 使用实际 tag。`scripts/smoke_windows_installer.py` 仅在一次性 Windows Actions 环境运行，验证非空目录保护、两种语言、带空格和中文的路径、右键菜单、启动器版本查询、模拟指针切换、覆盖安装及卸载保留无关文件。
- 同一检查还会用 `windows/update_probe.rs` 编译两个版本的测试程序，作为旧窗口和新版编辑器。它使用真实交接代码和已打包的 LiteText 更新助手，分别在安装版、便携版中验证授权后仍等待旧进程退出、新版确认、启动失败回退和旧版重开，并在 `smoke-results/` 保存各场景的日志。这不替代两个真实 Release 间的下载、编辑器首帧和会话恢复验收。

## 用户更新流程

1. 首次安装 Release：macOS 将 DMG 中的 LiteText.app 拖至可写的应用目录；Windows 推荐运行对应架构的 Setup，或将便携 EXE 放在可写的固定目录；Linux 解压 ZIP。
2. 系统设置中选择直连或专用 HTTP(S)/SOCKS5 代理，点击「检查更新」。两分钟内相同代理配置重复检查使用内存缓存；配置变动后重新检查。
3. 点击「下载更新」，后台下载对应 OS/CPU 的 DMG/EXE/ZIP 和 SHA256SUMS，检查大小与哈希。macOS 只读挂载 DMG、检查应用树与签名、复制应用到暂存目录并卸载映像；Windows 暂存 EXE；Linux 安全解压。运行版本查询核对 tag，Windows GUI 程序使用显式版本结果文件，不依赖控制台 stdout。
4. 先关闭其他 LiteText 窗口，再点击「安装并重启」。Windows 检查目录写权限与安装布局，启动临时助手；助手读取计划、打开父进程句柄并报告就绪。15 秒内未就绪则当前窗口不退出。就绪后保存当前工作区与偏好，成功才授权助手并退出；助手等待实际进程结束和运行锁释放。其他系统在启动助手前保存。安装交接不执行普通关闭的私有会话清空。
5. Windows 安装版将新版本放入独立目录，直接试运行，收到恢复后首帧的目标版本确认后才原子切换 `current.txt`。指针提交成功后尝试清理带版本标记的旧程序；指针写入失败时保留旧版且不终止已确认的窗口。便携版先备份再通过同目录临时文件原子替换，短暂占用时有限重试。macOS／Linux 继续使用原有移动和跨盘复制机制。启动失败或超时后，助手尝试停止未确认进程、回退并重新启动旧版本。
6. 新协议默认等待 45 秒，本次助手目录内的 `startup-restoring` 与目标版本一致时，启动期限延至总计 180 秒。只有 `startup-ack` 中的目标版本可以确认启动。超时和确认竞争同一个不可覆盖的文件。**助手来自发起更新的旧版**；从 v0.5.2 升级时仍只有 45 秒，且使用旧的共享回执。

开发构建仅能检查版本，不自动覆盖 `target/` 中的程序。只读安装目录会报错，不自动提权。macOS 磁盘映像和 App Translocation 位置拒绝原位更新。

**格式迁移：** 新更新器按候选发行版的完整 tag 优先探测带版本号的主包，再尝试旧的固定名称和历史 ZIP。仅在附件缺失时回退；下载后按选中文件名校验哈希与内置版本。过渡副本适用于已识别 DMG/EXE 的旧更新器。更早的仅支持 ZIP 的 macOS / Windows 客户端仍需手动安装一次。不要为了迁移移动旧 tag 或添加不匹配的伪 ZIP。

代理只用于本模块的发布订阅（Atom feed）、资产探测与下载请求。关闭代理时明确不读取 `HTTP_PROXY` 等环境变量。填写 `http://127.0.0.1:7890` 或 `socks5h://127.0.0.1:1080`，**不是** GitHub 镜像 URL 前缀。输入框明文显示地址，随设置持久化，不做加密；建议使用本机无凭据代理，不在共享机器的配置里保存密码。

共享配置 `preferences.json`、`window.json` 和 `last-settings.json` 只读写 `~/.litetext/`（Windows 为 `%USERPROFILE%\.litetext\`）。仅 v0.5.2 自动从旧目录复制缺失的配置。后续版本普通启动和更新重启都不再查找旧配置；从 v0.5.1 或更早版本直接升级的用户可按 [数据目录说明](../README.md#数据目录) 手动复制。更新器清理暂存文件时必须保留同目录的用户配置。

窗口状态先加载，再由 `preferences.json` 覆盖偏好。设置修改延迟约 500 ms 保存，关闭设置、框架保存和更新交接前强制刷新；偏好保存失败会取消本次安装重启，不丢弃已下载的更新。此文件不含文档／恢复记录，也不代表 macOS 系统隐私授权可以继承。

版本发现使用仓库的 `releases.atom` 订阅（含预发布、最新在前），不调用 REST API，因此不受按 IP 的 API 限额约束，也不需要嵌入任何 GitHub token。`/releases/latest` 在只有预发布时返回 404，同样不再使用。资产 URL 由 tag 构造并用 HEAD 探测确认存在；正在上传或缺少当前平台产物/SHA256SUMS 的 tag 自动跳过，回退到上一个发布。订阅为空、没有匹配通道时显示「暂无可用版本」；真正的 HTTP 错误仍报错，不掩盖连接或仓库权限问题。

## 安全边界与待验证项

- 只接受该仓库 HTTPS release 下载 URL，TLS 使用正常证书验证；压缩包拒绝路径穿越、符号链接、非预期根目录、重复文件，限制下载与解压大小。
- SHA256SUMS 用于完整性检查，**不是独立的发布者签名**；GitHub 账户、Release 和配置代理的信任仍是前提。不要安装不可信来源的更新。
- macOS 当前仅 ad-hoc 签名，**没有 Apple Developer ID 签名或 notarization**。应用及更新助手不会自动去除 quarantine 或绕过 Gatekeeper；可信安装包的手动首次打开方法及风险说明见 [README](../README.md#macosapple-silicon-和-intel)。面向公开分发前建议配置 Developer ID、公证与签名验证。
- ad-hoc 签名无法保证更新前后满足同一稳定的代码身份要求；Downloads 等目录的 TCC 隐私授权可能在替换程序后重新询问。移除 quarantine 不等于 TCC 授权；不要自动重置权限或要求用户开启完全磁盘访问。长期方案是稳定的 Developer ID 签名身份，并在真实升级中验证授权保留。
- 更新锁 `.litetext-update.lock` 与暂存目录 `.litetext-stage-*` 位于 `~/.litetext/`。安装助手收到新版启动确认并成功提交后，在更新锁保护下清理本次暂存目录和 `previous`。失败时保留回退材料。新版收到对应版本的成功结果后，核对启动确认、安装计划和实际运行路径，在后台补清旧助手留下的本次备份、下载包与助手；macOS 还检查历史 `previous` 的版本、应用标识及目录结构。跳过链接、未知布局和正在更新的目录，不按前缀递归删除。
- 新协议在本次助手目录内单独写入 `startup-result`。安装失败时也向旧版可见的 `update-result.txt` 写入通知（Windows 在 `%USERPROFILE%\.litetext\`，其他平台在应用恢复目录）。Windows 的阶段日志为 `%USERPROFILE%\.litetext\update-install.log`。旧助手的成功回执必须在发布启动确认后能观察到变化且版本匹配。等待 120 秒仍无有效回执时停止轮询，保留交接快照。助手失败时临时目录还保留 `install-error.txt`。
- 不支持包管理器托管的安装升级（例如 Homebrew/apt）；应使用相应包管理器。Windows 安装包为 Inno Setup EXE 而非 MSI；Linux 为 ZIP。
- macOS 本机编译与模拟事务已测；真实 GitHub tag 构建、跨平台首次安装、权限/Gatekeeper、真实版本升级和回退仍需 Release 验收。尚未替换用户当前应用或触发真实安装。

## 发布验收建议

### v0.6.0 实机检查表

使用隔离测试账户和合成资料，记录系统、架构、起止版本、提交、复现步骤、实际结果及脱敏证据。以下各项均需原生验证；有正文丢失、误覆盖、回退失败或无法重启时暂停发布。发布说明见 [v0.6.0](releases/v0.6.0.md)。

| 环境 | 输入、滚动与显示 | 保存、冲突与恢复 | 升级、回退和回执 | 证据 |
| --- | --- | --- | --- | --- |
| macOS arm64 DMG | 待测 | 待测 | 待测 | — |
| macOS Intel DMG | 待测 | 待测 | 待测 | — |
| Windows x64 安装版 | 待测 | 待测 | 待测 | — |
| Windows x64 便携版 | 待测 | 待测 | 待测 | — |
| Windows ARM64 安装版 | 待测 | 待测 | 待测 | — |
| Windows ARM64 便携版 | 待测 | 待测 | 待测 | — |
| Linux x64 ZIP | 待测 | 待测 | 待测 | — |

1. **交互**：中文输入法预览、取消和提交，系统剪贴板粘贴与一次撤销，超长行双击／三击、行号拖动、全选后点击，跨屏缩放、60/120 Hz 滚动及分屏焦点。轮换 Markdown、JSON 折叠和源码标签，记录长时间空闲后的内存与功耗。
2. **数据**：比较原始和恢复后字节。覆盖保存期间继续输入、同长度同修改时间的外部变动、只读和占用目标、跨卷替换、低磁盘空间、自动保存开关、快速重启、两个窗口和 v0.5.2 交替使用；核对独立草稿、迁移备份及旧版重写后的偏好。
3. **更新**：分别验证旧助手升级和新助手升级。覆盖恢复 45 秒内完成、慢恢复超过 45 秒、超过 180 秒、候选启动失败、版本不符、回执延迟／丢失／被另一窗口读取。检查失败后原版本、交接快照及原文。Windows 另验文件锁、`current.txt` 写入失败、快捷方式与便携 EXE；macOS 另验签名和目录权限；Linux 另验目录通知与跨卷回退。

### v0.5.0 实机检查表

优先验证 v0.4.0 → v0.5.0 的版本化包名及校验清单，再验证早期版本经 v0.4.0 中转的升级路径。若旧客户端的更新订阅已不含中转版本，请手动安装。

每行都在独立测试账户或隔离测试机执行，不替换日常使用的程序。只测过编译、CI 冒烟、模拟助手或本地事务时仍填「待测」。每格通过或失败后附记录链接，包含日期、系统版本与架构、安装位置、起止 tag 与提交、预期和实际、脱敏日志或截图、问题编号。

| 环境 | A 首装与升级 | B 安装前失败 | C 启动失败回退 | D 数据恢复 | 证据 |
| --- | --- | --- | --- | --- | --- |
| macOS arm64 · DMG | 待测 | 待测 | 待测 | 待测 | — |
| macOS amd64 · DMG | 待测 | 待测 | 待测 | 待测 | — |
| Windows amd64 · Setup | 待测 | 待测 | 待测 | 待测 | — |
| Windows amd64 · 便携 | 待测 | 待测 | 待测 | 待测 | — |
| Windows ARM64 · Setup | 待测 | 待测 | 待测 | 待测 | — |
| Windows ARM64 · 便携 | 待测 | 待测 | 待测 | 待测 | — |
| Linux amd64 · ZIP | 待测 | 待测 | 待测 | 待测 | — |

1. **准备**：使用两个真实、同架构且通道兼容的 Release。候选期从较早的兼容 beta 升级到较高的 beta／rc；仅有稳定版时不能用稳定版发现 beta 来验收。Intel Mac 和 Windows Setup 从已有该产物的版本起测。正式版可用后追加旧稳定版（有对应产物时）／预发布版到正式版的验证。关闭自动保存，开启会话恢复；记录测试文件哈希，修改后不保存，另建草稿并改一项偏好。
2. **A**：验证首装、启动、直连及代理检查、对应产物与校验、其他窗口未关时阻止安装、用户确认和重启。核对新版本、架构、二次启动及更新结果。Windows 安装版检查快捷方式和 `current.txt`，便携版仍从原位置启动；另测跨盘暂存。
3. **B**：分别验证断网、取消、校验失败、安装目录不可写；Windows 另验助手未就绪。确认未替换旧程序、错误可见、原窗口可继续工作。模拟校验异常只使用隔离测试输入，不修改公开附件或放宽校验。
4. **C**：在可回收的测试环境分别复现新进程启动失败、启动后未确认。检查助手回退、旧版自动重开、再次从常规入口启动仍为旧版，并保留安装结果与失败日志。只验证下载失败不能算回退通过。
5. **D**：每个成功及失败场景都核对草稿、工作副本、偏好与原文件哈希。缺失、错误覆盖或无法再次启动均作为发布阻塞；修复后用新候选重新验证。

### 编辑器与设置回归

多窗口另验：两种关闭顺序、同时关闭、提前关闭的本地修改保存／放弃／取消、纯临时窗口静默关闭、启用恢复时合并各窗口保留的标签、恢复写入失败取消关闭、崩溃与更新重启恢复。编辑器另验：旧语言为 Python 时粘贴大 HTML／替换已有大文本并撤销，花括号属性 HTML 格式化及左下角 HTML／JSON 显示，查找面板数字跳转（普通／大文本／折叠／CRLF）。

设置另验：中英文与深浅主题下未勾选框／已勾选框可见且可切换；下载完成后按钮、安装提示和长状态各占独立行，小窗口可滚动；修改代理、终端、主题及快捷键后保留用户数据并替换程序／升级，确认偏好继承。另开未改设置的旧窗口，关闭时不得覆盖新选择；模拟损坏／不可写偏好文件，确认原数据保留且界面提示错误。
