# 竹哨 iPhone 版技术支持

适用于 iOS 17 及以上版本 · [隐私政策](ios-privacy.md) · [English](#iphone-support)

竹哨让你在同一局域网内查看多台 3D 打印机的进度、温度、提醒和实时画面。主要适配拓竹 H2D Pro。手机可以独立连接打印机，电脑仅在互传设备资料时使用。竹哨由独立开发者维护，与打印机厂商无隶属关系。

## 联系我们

技术支持和隐私请求请发邮件至 **[robert209514@foxmail.com](mailto:robert209514@foxmail.com)**，主题注明「竹哨 iPhone」。也可通过 [GitHub Issues](https://github.com/zhengo/BambuWatch/issues) 反馈公开问题或功能建议。排查故障时，请注明 iOS 版本、竹哨版本、打印机型号、出现问题的步骤和屏幕提示。

**请保护现场和设备隐私。** GitHub 问题公开可见。不要附上访问码、二维码、临时口令、序列号、内网地址、任务文件名、画面或原始日志。需要说明故障时，可以只摘录一条脱敏错误分类。

## 第一次连接

1. iPhone 接入可以访问打印机的可信 Wi-Fi。请先确认你获准查看该设备和摄像头。
2. 在「设备」页点「＋ → 手动添加」。输入名称、局域网 IPv4 地址、序列号和 8 位访问码。只在手机上填入这些资料。
3. 允许「本地网络」访问。点设备卡片看状态和温度，点「提醒」查看当前异常。应用在前台读取状态，不提供后台持续报警或打印控制。
4. 打开单台画面，或在设备页点「全部监控」。平铺时轻点画面放大。单次查看最长两分钟，退出或切到后台会断开视频。

## 与电脑互传设备

两种方向都由电脑显示二维码，手机扫码。只扫描你信任的电脑屏幕上的码。在线互传需要手机和电脑在同一私有子网。

| 方向 | 电脑操作 | 手机操作 |
| --- | --- | --- |
| 电脑发给手机 | 在「设备管理」选择设备并生成扫码邀请，核对标识后点「允许」 | 点「＋ → 扫码导入」，扫码并等待电脑允许 |
| 手机发给电脑 | 在「设备管理」点「从手机接收」，生成接收二维码。旧版如有提示，允许接收 | 点「＋ → 发送到电脑」，选设备、扫码并核对接收方，再点「确认发送」 |

所选资料包含访问码。接收端能使用访问码连接打印机。若没有收到保存回执，请先核对接收端记录。在线邀请有效两分钟，过期后重新生成。电脑无法与手机直连时，可使用电脑的离线加密码导入手机，按手机提示输入另行显示的临时口令。

## 常见问题

| 现象 | 可以怎么做 |
| --- | --- |
| 等待 Wi-Fi 或连接中断 | 确认手机能访问打印机所在网络。到「设置 → 隐私与数据 → 管理系统权限」检查本地网络权限。访客 Wi-Fi 可能隔离设备 |
| 认证失败或证书不匹配 | 到设备详情的「管理设备 → 编辑或移除」核对地址、序列号和访问码。证书不匹配时，请先确认设备身份 |
| 状态正常，画面打不开 | 先关闭其他预览，单独重试这一路。部分固件限制同时观看人数。监控到时后可以重新打开 |
| 画面被隐藏 | 录屏或共享屏幕时，竹哨会隐藏应用内容。请先停止录屏或共享 |
| 无法扫码 | 检查相机权限、两端系统时间和二维码有效期。也可手动添加，无需相机权限 |
| 换机、卸载或清除记录 | 先到「设置 → 隐私与数据 → 移除本机全部配对」。诊断记录在「设置 → 诊断记录」中单独清空。电脑上的副本需在电脑上移除 |

## iPhone support

竹哨 is an independent, read-only monitor for compatible 3D printers, primarily the H2D Pro. It requires iOS 17 or later. The interface uses Simplified Chinese. For live monitoring, join a trusted Wi-Fi network that can reach your printer, allow Local Network access, and use 设备 → ＋ → 手动添加 to enter its name, local IPv4 address, serial number and eight-character access code. Camera access is optional for scanning pairing codes. The app monitors in the foreground. Video stops after two minutes or when you leave the app.

If authentication fails, check the printer details locally. If a camera is busy, close other viewers and retry. Before removing the app, clear pairings under 设置 → 隐私与数据. See the [privacy policy](ios-privacy.md#privacy-policy-for-iphone) for data controls.

Email [robert209514@foxmail.com](mailto:robert209514@foxmail.com) for support or privacy requests. For public feedback, use [GitHub Issues](https://github.com/zhengo/BambuWatch/issues). Include app and iOS versions, printer model, steps and the error category. Never share credentials, pairing codes, serial numbers, local addresses, job names, raw logs or camera footage.
