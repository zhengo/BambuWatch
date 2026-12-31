# 竹哨功能需求

[Bug](BUGS.md) · [决策](DECISIONS.md) · [版本](../CHANGELOG.md) · [只读摘要](PROJECTDESK.json)

| 编号 | 标题 | 状态 | 平台 | 各端验收 | 实际版本 | 更新日期 | 验收记录 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| F-001 | 查看异常自动已读，按条处理本机提醒 | 已验收 | Windows | Windows=已验 | 1.6.8 | 2026-12-31 | [交付记录](../CHANGELOG.md#168) |
| BW-WIN-002 | 托盘悬停 150 毫秒显示打印状态 | 已验收 | Windows | Windows=已验 | 1.6.7 | 2026-12-29 | [交付记录](../CHANGELOG.md#167) |
| G05 | macOS 菜单栏草稿与跨端兼容性核对 | 暂缓 | macOS、iPhone、Windows | macOS=待验、iPhone=待验、Windows=待验 | — | 2026-12-30 | — |

## F-001

用户希望点开异常后不再重复弹窗，处理后可清除对应的托盘提醒。Windows 桌面版将查看、手动处理和实际恢复分开。验收覆盖单条提醒、同机多条、多机汇总、忽略小窗和故障复发。详见[使用指南](guide.md)及[版本记录](../CHANGELOG.md#168)。已有 [BW-WIN-001](BUGS.md#bw-win-001) 的现场复测单独跟踪。

## BW-WIN-002

针对托盘提示慢的反馈，Windows 版在鼠标停留 150 毫秒后显示悬浮面板。图标内小幅移动不重新计时，面板展示设备状态、进度与预计完成时间。体验已验收，随 [Windows 1.6.7](../CHANGELOG.md#167) 交付。同版的[告警复测](BUGS.md#bw-win-001)单独跟踪。

## G05

[菜单栏草稿](https://github.com/zhengo/BambuWatch/pull/1)已完成 arm64 构建和菜单开合检查。[构建记录](https://github.com/zhengo/BambuWatch/actions/runs/52416666283)只覆盖部分验收条件。

- macOS 仍需核对多机状态、钥匙串、通知恢复、断网与睡眠唤醒、签名及公证。
- iPhone 共享文件已做类型检查，完整应用仍需回归。
- Windows 仅涉及草稿中的下载说明，合并前须对照当时的正式版核对。现有 Windows 软件包不受影响。

## 维护公开记录

按原编号更新对应条目。仅收录已核实可公开的内容，缺少版本或日期时填“—”。逐平台核对验收结果，合并和发布不能代替实测。复发时重开原编号。决策沿用所关联的编号，跨表按类别区分。

功能、Bug 和决策各取首张表，版本取[版本记录](../CHANGELOG.md)中明确标注的 GitHub 正式发布行。已验收功能须链接对应版本的验收记录。Bug 验收通过后，在修复版本的交付表中按编号链接到 Bug 详情，供读取时核对。正式发布行的链接标题记录 GitHub Release 的数字编号，按发布页对应的记录核实。每次修改这四处记录后，在仓库根目录执行以下命令，并在同一个文档 PR 中审查变更。

```sh
python3 tools/projectdesk.py --write
python3 tools/projectdesk.py --check
```

[生成工具](../tools/projectdesk.py)只在本地读取公开记录。请勿手改摘要，勿将未公开的计划、现场资料或凭据写入源表或摘要。
