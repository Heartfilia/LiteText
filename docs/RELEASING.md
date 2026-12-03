# 发布与应用内更新

## 版本与 CI

- `cargo run`、普通 `cargo build --release` 均显示 **dev**，不读取 Cargo 包版本或任意本地 Git tag。
- 发布通过 `LITETEXT_VERSION` 注入 tag（例如 `v1.2.3`），构建时验证 SemVer。
- 版本 tag 由维护者手动创建和推送，助手不代建、不移动既有 tag。推送 `v*` tag 触发 `.github/workflows/release.yml`；普通 main 推送不发布。每个平台先测试、Clippy，再构建；全部成功才发布 GitHub Release。
- 产物：macOS arm64（Apple Silicon）仅 `.dmg`、Windows x64 仅 `.exe`、Linux x64 ZIP，以及统一 `SHA256SUMS`。安装和自动更新共用平台产物，不再编译或上传 macOS x64（Intel）。
- Windows 构建由 `build.rs` 使用 winresource 将 `assets/app-icon.ico` 的多尺寸图像嵌入 EXE（资源管理器图标），不是仅设置运行时窗口图标；Windows 测试检查图标组与图像资源。macOS DMG 根目录附 `安装后打开失败查看.txt`，不自动执行隔离标记移除命令。
- `-rc.1` 等带连字符的 tag 发布为 prerelease；应用内查询 GitHub Releases 列表并按 SemVer 选择当前平台的最高完整版本。稳定安装版只接受稳定版，beta／rc 安装版与 dev 同时接受稳定版和预发布版本；不会因发布时间顺序或 beta.9/beta.10 的字典序选错版本。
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

## 用户更新流程

1. 首次安装 Release：macOS 将 DMG 中的 LiteText.app 拖至可写的应用目录；Windows 将 EXE 放在可写的固定目录；Linux 解压 ZIP。
2. 系统设置中选择直连或专用 HTTP(S)/SOCKS5 代理，点击「检查更新」。两分钟内相同代理配置重复检查使用内存缓存；配置变动后重新检查。
3. 点击「下载更新」，后台下载对应 OS/CPU 的 DMG/EXE/ZIP 和 SHA256SUMS，检查大小与哈希。macOS 只读挂载 DMG、检查应用树与签名、复制应用到暂存目录并卸载映像；Windows 暂存 EXE；Linux 安全解压。运行版本查询核对 tag，Windows GUI 程序使用显式版本结果文件，不依赖控制台 stdout。
4. 先关闭其他 LiteText 窗口，再点击「安装并重启」：先写当前窗口独立的恢复记录和配置，再启动独立更新助手，以更新交接方式关闭应用（不执行普通关闭的私有会话清空）；助手通过共享运行锁等待其他窗口退出，超时则不替换。
5. 助手等待应用释放安装锁，重命名旧版、放入新版并启动（安装目录与用户主目录跨盘时退化为「复制到目标旁再原子重命名」）；新版恢复会话、完成第一帧后写入启动确认。45 秒未确认时停止该新进程并尝试恢复旧版。原始文档始终不由更新器写入。

开发构建仅能检查版本，不自动覆盖 `target/` 中的程序。只读安装目录会报错，不自动提权。macOS 磁盘映像和 App Translocation 位置拒绝原位更新。

**格式迁移：旧版更新器只接受 ZIP，无法从仅有 DMG/EXE 的新 Release 自动升级。用户需要手动安装此新版一次；此后支持新格式更新。** 新更新器兼容旧 ZIP，用于检查历史版本，但不绕过版本和哈希校验。不要为了迁移移动旧 tag 或添加不匹配的伪 ZIP。

代理只用于本模块的发布订阅（Atom feed）、资产探测与下载请求。关闭代理时明确不读取 `HTTP_PROXY` 等环境变量。填写 `http://127.0.0.1:7890` 或 `socks5h://127.0.0.1:1080`，**不是** GitHub 镜像 URL 前缀。输入框明文显示地址，随设置持久化，不做加密；建议使用本机无凭据代理，不在共享机器的配置里保存密码。

常用设置单独保存到应用数据目录的 `preferences.json`，不随安装包替换。旧版窗口配置先加载并迁移，再由独立偏好覆盖；同一用户保留应用数据目录时，手动重装与应用内升级均保留选择。设置修改延迟约 500 ms 保存，关闭设置、框架保存和更新交接前强制刷新；偏好保存失败会取消本次安装重启，不丢弃已下载的更新。此文件不含文档／恢复记录，也不代表 macOS 系统隐私授权可以继承。

版本发现使用仓库的 `releases.atom` 订阅（含预发布、最新在前），不调用 REST API，因此不受按 IP 的 API 限额约束，也不需要嵌入任何 GitHub token。`/releases/latest` 在只有预发布时返回 404，同样不再使用。资产 URL 由 tag 构造并用 HEAD 探测确认存在；正在上传或缺少当前平台产物/SHA256SUMS 的 tag 自动跳过，回退到上一个发布。订阅为空、没有匹配通道时显示「暂无可用版本」；真正的 HTTP 错误仍报错，不掩盖连接或仓库权限问题。

## 安全边界与待验证项

- 只接受该仓库 HTTPS release 下载 URL，TLS 使用正常证书验证；压缩包拒绝路径穿越、符号链接、非预期根目录、重复文件，限制下载与解压大小。
- SHA256SUMS 用于完整性检查，**不是独立的发布者签名**；GitHub 账户、Release 和配置代理的信任仍是前提。不要安装不可信来源的更新。
- macOS 当前仅 ad-hoc 签名，**没有 Apple Developer ID 签名或 notarization**。应用及更新助手不会自动去除 quarantine 或绕过 Gatekeeper；可信安装包的手动首次打开方法及风险说明见 [README](../README.md#macosapple-silicon)。面向公开分发前建议配置 Developer ID、公证与签名验证。
- ad-hoc 签名无法保证更新前后满足同一稳定的代码身份要求；Downloads 等目录的 TCC 隐私授权可能在替换程序后重新询问。移除 quarantine 不等于 TCC 授权；不要自动重置权限或要求用户开启完全磁盘访问。长期方案是稳定的 Developer ID 签名身份，并在真实升级中验证授权保留。
- 更新锁 `.litetext-update.lock` 与暂存目录 `.litetext-stage-*` 位于用户主目录 `~/.litetext/`，不会出现在程序所在目录或桌面（便携版直接放在桌面时尤其重要）；安装后的旧版本保留在暂存目录的 `previous`，系统临时目录中的 `litetext-update-*` 保留助手和诊断。未进入安装的下载/解压失败与取消会自动清理；安装交接后的目录故意保留供回退，不自动递归清理历史安装。
- 安装结果写入应用数据目录 `update-result.txt`，应用读取后显示在设置页。新进程无法启动时，助手临时目录还保留 `install-error.txt`。
- 不支持包管理器托管的安装升级（例如 Homebrew/apt）；应使用相应包管理器。Windows 为单 EXE、Linux 为 ZIP，非 MSI/deb/rpm 安装器。
- macOS 本机编译与模拟事务已测；真实 GitHub tag 构建、跨平台首次安装、权限/Gatekeeper、真实版本升级和回退仍需 Release 验收。尚未替换用户当前应用或触发真实安装。

## 发布验收建议

在测试目录安装一个已成功发布的稳定版本，编辑未保存文档，再发布更高版本，验证直连和代理检查、下载与重启后恢复、原文件 hash 不变、版本号一致。另模拟哈希不匹配、断网、只读目录、启动失败，确认不替换或可以回退。应分别在 macOS arm64、Windows x64、Linux x64 实机执行。

多窗口另验：两种关闭顺序、同时关闭、提前关闭的本地修改保存／放弃／取消、纯临时窗口静默关闭、最后窗口独占下次恢复、恢复写入失败取消关闭、崩溃与更新重启恢复。编辑器另验：旧语言为 Python 时粘贴大 HTML／替换已有大文本并撤销，花括号属性 HTML 格式化及左下角 HTML／JSON 显示，查找面板数字跳转（普通／大文本／折叠／CRLF）。

设置另验：中英文与深浅主题下未勾选框／已勾选框可见且可切换；下载完成后按钮、安装提示和长状态各占独立行，小窗口可滚动；修改代理、终端、主题及快捷键后保留用户数据并替换程序／升级，确认偏好继承。另开未改设置的旧窗口，关闭时不得覆盖新选择；模拟损坏／不可写偏好文件，确认原数据保留且界面提示错误。
