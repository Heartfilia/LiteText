# CommonMark 0.31.2 官方测试样例来源与许可

## 固定版本与原始内容

- 版本：CommonMark **0.31.2**。
- 原始 JSON：<https://spec.commonmark.org/0.31.2/spec.json>。
- 规范正文：<https://spec.commonmark.org/0.31.2/>。
- 上游版本：<https://github.com/commonmark/commonmark-spec/tree/0.31.2>。
- 上游许可原文：<https://raw.githubusercontent.com/commonmark/commonmark-spec/0.31.2/LICENSE>。
- 获取日期：2026-12-10。
- 本地样例：[commonmark-0.31.2.json](commonmark-0.31.2.json)，共 **652** 项，编号连续为 1–652。
- 本地许可原文：[commonmark-0.31.2.LICENSE](commonmark-0.31.2.LICENSE)。

JSON 与许可均按上述 URL 下载的原始字节保留，未修改样例、预期 HTML 或换行。

| 文件 | 字节数 | SHA-256 |
| --- | ---: | --- |
| `commonmark-0.31.2.json` | 140487 | `d431b29d97b6f73e69d547109cf5081578fac931e72afe95639ebe766c1b2a20` |
| `commonmark-0.31.2.LICENSE` | 2792 | `3e4806ba6f20073e8ce40da5a0c4b59f7f44287965f538e195a4d734d833557b` |

## 版权与许可说明

这些样例来自 CommonMark 规范，不是 LiteText 自行创作的样例。
上游对规范 `spec.txt` 与 DTD 标注：

> Copyright (C) 2014-16 John MacFarlane
>
> Released under the Creative Commons CC-BY-SA 4.0 license:
> <https://creativecommons.org/licenses/by-sa/4.0/>.

本仓库保留该署名、来源与许可链接；规范样例按上游规范的 **CC BY-SA 4.0** 条款分发，
不能仅因放入本仓库就视为受项目其他代码许可覆盖。若日后修改或派生样例，须注明修改，
并遵守相同方式共享等适用条款。许可文件另列了上游测试工具的 BSD 风格许可和部分
规范化代码的 MIT 许可；本次未复制这些测试程序或规范化代码，保留完整上游许可便于审计。

## 本地使用约定

[规范测试模块](../../src/markdown_spec_tests.rs) 从共享解析模块取得事件：

1. 使用 `core_events`（默认、无扩展选项）逐项生成 HTML，对全部 652 项进行有限序列化兼容比较，
   不使用样例编号白名单，也不跳过失败样例。只允许两类不改变 Markdown 结构的序列化差异：
   - 普通 HTML 文本区的字面双引号与 `&quot;` 视为相同；不改写标签、属性、注释和
     `script` / `style` / `textarea` 等原始文本元素的内容。
   - 块容器开标签与块子元素开标签之间的纯 HTML 空白可省略，例如 `<li>\n<div>` 与
     `<li><div>`；不裁剪正文、行内元素间空格、`pre` / `code` 内空白或末尾换行。
   这不是 HTML 字节完全一致的断言，也不是通用 DOM 等价器。适配器另有正反例测试，
   保证标签结构、属性、正文和代码/原始文本差异不会被上述有限规则掩盖。
2. 使用生产 `events`（tables / strikethrough / task lists）检查事件的 UTF-8 字节范围与平衡，
   并检查共享 `Node` 树扁平化后的 HTML 与原共享事件 HTML 相同。

第二项不是要求扩展语法也逐项等于无扩展的规范 HTML；启用扩展本就可能改变某些输入的解释。
这些语法级测试也不代表原生绘制效果、光标映射、网络资源安全或导出安全政策已全部通过验收。
