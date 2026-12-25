# 竹哨 BambuWatch

免费的 Windows 11 多台拓竹 3D 打印机局域网监控工具。适用于需要同时关注多台打印机的工作室、实验室和小型打印农场。已在三台 H2D Pro 同时在线的环境验证。

在系统托盘里查看进度，区分保养和打印故障。支持中文故障说明、双喷嘴、层数、AMS、断线提醒和本地事件记录。点击设备手动查看实时参数。程序不发送打印控制命令。

![多机概览示例](docs/概览示例.png)

* 运行 Windows 11 x64 版 EXE，在同网段自动发现设备。每位使用者在自己电脑上独立配对。
* 访问码由 Windows DPAPI 保护。设备信息和日志位于当前用户的 LocalAppData/BambuWatch 目录，勿上传。
* 构建依赖 Rust MSVC 工具链、Visual Studio C++ 链接器及 Windows SDK。运行 `./build.ps1 test` 测试，`./build.ps1 release` 构建。
* 独立社区项目。应用源代码使用 MIT 许可证，依赖及公开的 Bambu Lab 打印机 CA 证书归各自权利人所有。示例使用虚构设备。
