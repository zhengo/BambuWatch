# 竹哨 BambuWatch

在 Windows 11 托盘里同时看多台拓竹打印机的状态、进度和预计完成时间。异常时弹出小窗，需要看现场时再打开相机。适合在同一局域网管理多台设备的工作室和团队，重点支持 H2D Pro。

**[下载 Windows 11 x64 免安装版 · 1.6.4](https://github.com/zhengo/BambuWatch/releases/download/v1.6.4/BambuWatch-v1.6.4-win-x64.zip)**　[校验文件](https://github.com/zhengo/BambuWatch/releases/download/v1.6.4/BambuWatch-v1.6.4-win-x64.zip.sha256)　[下载离线图文指南](https://github.com/zhengo/BambuWatch/releases/download/v1.6.4/BambuWatch-v1.6.4-guide.html)　[本版说明](https://github.com/zhengo/BambuWatch/releases/tag/v1.6.4)　[版本记录](CHANGELOG.md)

免费开源 · [MIT 许可](LICENSE) · [所有正式版本](https://github.com/zhengo/BambuWatch/releases) · [其他平台进展](#其他平台进展)

[![概览示意图，顶部切换按状态和按名称，点摄像头查看单台，点全部监控看所有设备](https://cdn.jsdelivr.net/gh/zhengo/BambuWatch@da09fe986b5e0a406636ed22f9c74ca312683b6b/docs/home.webp)](https://github.com/zhengo/BambuWatch/blob/main/docs/home.webp)

图片打不开时，可查看[概览](docs/home.webp)、[全部监控](docs/grid.webp)、[扫码配对](docs/scan.webp)的仓库文件页，或下载上方内嵌全部插图的离线指南。所有插图均为操作示意，未使用真实相机画面。

## 1.6.4 更新

多路视频优先使用 GPU 硬件解码，复用视频缓存，不支持硬解时自动切换到软件解码。画面默认等比铺满，放大后可在底部控制栏选择「显示完整」。

## 第一次使用

1. 下载上方 ZIP，解压到固定目录，双击 `BambuWatch.exe`。程序未签名，建议先核对 SHA-256。图标在任务栏时钟旁，也可能收在上箭头菜单里。
2. 电脑与打印机接入同一可信局域网，等待约 15 秒。点「设备管理」核对设备，在电脑本机输入对应打印机的 8 位访问码。找不到时可手动添加。
3. 在「设置」点「测试通知」，按需打开「开机自动启动」。点面板外部可收起，后台继续监控。右键托盘图标可以退出。

**升级已有版本**　先从托盘退出旧版，再把新版解压到原目录。原有配对和偏好保存在当前 Windows 用户目录。给同事只发通用 ZIP，每人单独配对。详见[图文使用说明](docs/guide.md)。

## 快速找到需要处理的设备

| 想查看 | 在哪里操作 |
| --- | --- |
| 哪台先完成 | 悬停托盘图标，查看今天或明天的预计完成时刻。估计会随设备上报变化 |
| 哪台出问题 | 首页选「按状态」，优先显示异常和暂停。点设备名称看详情、错误码和保养提示 |
| 固定机号顺序 | 选「按名称」，数字按 1、2、3、10 排列。首页与托盘提示同步，保留上次选择 |
| 温度、层数和耗材 | 设备详情 → 实时参数，查看喷嘴、热床、腔温、阶段和 AMS 等设备上报内容 |
| 最近发生了什么 | 「事件记录」查看打印事件。「偏好设置 → 诊断日志」排查应用连接、扫码或视频问题 |

## 单台画面与全部监控

点设备右侧的相机只连接这一台。点首页「全部监控」会平铺所有已配对设备，按屏幕比例和设备数自动调整行列。每一路可单独重试。点击画面全屏，移动鼠标唤出底部控制栏。用中间的箭头或键盘左右键切换设备，点右下角的退出全屏图标或按 Esc 返回平铺，再按一次 Esc 回首页。

[![全部监控操作示意，单路点按放大，暂时无法显示画面时可单独重试](https://cdn.jsdelivr.net/gh/zhengo/BambuWatch@da09fe986b5e0a406636ed22f9c74ca312683b6b/docs/grid.webp)](https://github.com/zhengo/BambuWatch/blob/main/docs/grid.webp)

图中「返回平铺」表示退出全屏，1.6.4 的入口在右下角。全屏与平铺复用连接。退出监控后断开视频，状态订阅继续运行。相机仅按需连接，不录像、不上传画面。多人同时查看同一台打印机时，固件可能限制并发。

## 与 iPhone 双向扫码

电脑「设备管理」有两个入口。两种方向都由电脑出码，手机扫码。

- **电脑发给手机**　点左侧二维码，勾选设备并生成扫码邀请。手机点「＋」扫码，核对两端标识，电脑点「允许」。
- **手机发给电脑**　点右侧向下箭头「从手机接收」，生成接收码。手机点「＋」→「发送到电脑」，选择设备后扫码，在手机确认发送。旧版电脑若弹出请求，请先点「允许接收」。

[![示意图，电脑左侧图标发送，右侧图标接收，两个方向均由手机扫码](https://cdn.jsdelivr.net/gh/zhengo/BambuWatch@da09fe986b5e0a406636ed22f9c74ca312683b6b/docs/scan.webp)](https://github.com/zhengo/BambuWatch/blob/main/docs/scan.webp)

在线邀请限同一私有子网，有效 2 分钟，每批 1 至 16 台。访问码随所选设备加密传输。相同序列号保留已有记录，地址冲突时整批取消。手机无法直连电脑时，电脑还可选「离线加密码」，每批最多 3 台，手机扫码后输入另行显示的临时口令。详见[扫码说明](docs/PD3.md)。

## 其他平台进展

**[iPhone 版源码和构建说明](iOS/README.md)** 已支持在同一局域网内查看状态、进度、温度和提醒，按状态或名称排序。支持单路查看、多机平铺、横竖屏切换、点按放大、单路重试和双向扫码。退出监控、切入后台或达到两分钟时限会关闭视频。**尚未在 App Store 上架。**

macOS（Mac 版）、Android（安卓）、HarmonyOS（鸿蒙）均在开发中，尚未发布。

## 使用边界和故障排查

竹哨只读订阅打印机状态，不发送打印控制命令，不切换网络模式或绑定云账号。提醒依赖设备上报，电脑休眠或程序退出时无法提醒。其他机型或固件对局域网功能的支持可能不同。

- 发现不到设备时，检查局域网隔离与 UDP 1990、2021。状态与视频分别使用 TCP 8883、322。Windows N 版可能需要媒体功能包。不要把相机或打印机端口暴露到公网。
- 扫码失败时，检查本地网络权限、两端时钟和实际局域网路由。可从两端复制诊断记录核对失败阶段。请勿分享邀请、口令或访问码。
- Windows 使用当前账户的 DPAPI 保护访问码。设备名、内网地址、序列号及偏好保存在 `%LOCALAPPDATA%\BambuWatch`。打印事件可能包含任务名。请勿公开设置目录或原始日志。

## 从源码构建

需要 Rust MSVC x64 工具链、Visual Studio C++ 链接器和 Windows SDK。在项目根目录运行 PowerShell。已有工具链可直接构建，另提供可选的 [bootstrap.ps1](bootstrap.ps1) 下载本地开发依赖。

```powershell
.\build.ps1 package
```

输出位于 `releases`，包含通用 Windows ZIP 和校验文件。单独构建 EXE 可运行 `.\build.ps1 release`，图标资源已随源码提供。

[详细使用说明](packaging/使用说明.txt) · [第三方声明](packaging/第三方声明.txt) · [反馈问题](https://github.com/zhengo/BambuWatch/issues)

版权所有 © 2026 田正果。竹哨是独立社区项目，与拓竹官方无隶属关系。
