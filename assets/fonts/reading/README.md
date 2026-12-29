# 工作区开源字体

LiteText 使用 [DSH Claude Style 的开放字体资源](https://github.com/Nwflower/dsh-claude-style/tree/74839087a32caa362c7aab03455c805912b7a92b/packages/assets/src/fonts)。三份字体均遵循 [SIL Open Font License 1.1](OFL.txt)。版权说明和许可全文随程序内嵌，可在「工作区字体 → 字体许可」查阅。

| 用途 | 上游文件 | LiteText 内嵌文件 |
| --- | --- | --- |
| 正文 | `NotoSerifVariable.woff2` | `NotoSerif-Regular.ttf` |
| 界面 | `InterVariable.woff2` | `Inter-Regular.ttf` |
| 代码与 HEX | `JetBrainsMonoVariable.woff2` | `JetBrainsMono-Regular.ttf` |

转换工具为 fontTools 4.62.1（带 Brotli）。读取 WOFF2 时关闭时间戳重算，使用 `fontTools.varLib.instancer.instantiateVariableFont` 将各轴固定到默认值（`wght=400`，Inter 另有 `opsz=14`），清除 `flavor` 后保存为静态 TTF。保留上游字形覆盖范围，缺字使用平台字体回退。构建和运行 LiteText 时无需转换工具或网络连接。

上游仓库另列的 Anthropic 专有字体未随 LiteText 分发。
