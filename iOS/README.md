# 竹哨 · iPhone 版

**0.4.0（Build 26）** · iOS 17 及以上 · SwiftUI

竹哨让你在局域网内查看拓竹打印机的进度、温度、层数和异常提醒。手机可独立连接打印机，也可以和 [Windows 桌面版](../README.md)互相导入设备。只读监控，不发送打印控制指令。项目目前仅在拓竹 H2D Pro 上实机验证，其他拓竹机型尚未验证，不支持其他品牌。[机型兼容性](../docs/compatibility.md)

当前提供可自行构建的源码，尚未在 App Store 上架。

## 在手机上使用

1. 手机接入可访问打印机的可信 Wi-Fi。点设备页的「＋」→「手动添加」，在本机填写名称、私有 IPv4 地址、序列号和 8 位访问码。已有电脑端配对记录时也可扫码导入。
2. 在设备页选择「按状态」或「按名称」。打开一台设备查看详情，或点「全部监控」平铺画面。轻点画面可全屏，单路连接失败时可单独重试。
3. 「设置」提供桌面版指南、隐私与数据、诊断记录和版本信息。

## 与电脑互传设备

两个方向都由电脑生成二维码。请只扫描自己信任的电脑屏幕上的二维码，把码完整放入屏幕中上方的方框。在线配对要求手机和电脑在同一私有 IPv4 子网。每张邀请有效 120 秒，一次最多 16 台。

| 方向 | 在电脑上 | 在 iPhone 上 |
| --- | --- | --- |
| 电脑 → 手机 | 在设备管理中选择设备，生成扫码邀请。核对两端标识后点「允许」 | 点「＋」→「扫码导入」，扫码后等待电脑允许 |
| 手机 → 电脑 | 点「从手机接收」→「生成接收二维码」。旧版若提示，请点「允许接收」 | 点「＋」→「发送到电脑」，选择设备并扫码。看到「电脑已就绪」后点「确认发送」 |

确认发送会把所选设备资料和访问码加密传给电脑。在线导入会保留已有序列号对应的记录，地址冲突时拒绝整批导入。没有收到保存回执时，请先到接收端核对结果。

若企业网络不允许手机与电脑直连，可在电脑生成 PD2 离线加密码。手机扫码后输入另行显示的临时口令，核对清单再保存，每批最多 3 台。查看状态和画面仍需手机能直接访问打印机。

## 在 Mac 上构建

使用 Apple Silicon Mac、Xcode 26 或更新版本及通过 rustup 安装的 Rust stable。在仓库根目录执行以下命令，首次构建需要下载依赖。

```sh
cd iOS
export DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer
rustup target add aarch64-apple-ios
export CARGO_TARGET_DIR="$PWD/.build/target"
export IPHONEOS_DEPLOYMENT_TARGET=17.0
cargo build --locked --release --manifest-path BWPair/Cargo.toml --target aarch64-apple-ios
xcodebuild -project PrintDeck.xcodeproj -scheme PrintDeck -configuration Release \
  -destination 'generic/platform=iOS' -derivedDataPath "$PWD/.build/Release" \
  CODE_SIGNING_ALLOWED=NO build
```

上述命令验证真机构建。要安装到自己的 iPhone，请在 Xcode 打开 `PrintDeck.xcodeproj`，选中 PrintDeck target，在 Signing & Capabilities 中选择自己的团队，将示例 Bundle ID 改为自己的唯一标识，选择已配对的 iPhone 运行。修改 Bundle ID 后，新应用无法沿用其他应用的钥匙串记录。

## 源码与隐私

- [PrintDeck](PrintDeck) 包含界面、配对、钥匙串存储、MQTT 状态订阅和 RTSPS 视频。监控仅按需打开，关闭、切入后台或达到两分钟时限会释放画面。
- [BWPair](BWPair) 包含 Rust 配对模块、Swift 桥接头和[第三方声明](BWPair/NOTICES.txt)。[Verification](Verification) 中的验证工具不打包进应用。
- [printer.pem](Reference/printer.pem) 是来自 Bambu Studio `resources/cert/printer.cer` 的公开打印机 CA 证书集，配合设备序列号校验使用。
- 配对资料仅保存在本机钥匙串。诊断默认关闭，开启后仅在本机保留最近 100 条脱敏事件。反馈问题时请勿上传真实配对码、访问码、设备清单或监控截图。

竹哨是独立社区项目，与拓竹官方无隶属关系。项目采用 [MIT 许可](../LICENSE)。
