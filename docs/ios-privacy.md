# 竹哨 iPhone 版隐私政策

更新日期 2026 年 12 月 25 日 · [技术支持](ios-support.md) · [English](#privacy-policy-for-iphone)

竹哨通过局域网连接你添加的 3D 打印机，供你查看打印状态和实时画面。无需注册账号。开发者不接收你的配对资料、打印任务、视频或诊断记录。应用没有广告、第三方统计或跨应用跟踪，不出售用户数据。

## 手机上会保存什么

| 内容 | 用途和保存方式 | 如何清除 |
| --- | --- | --- |
| 打印机名称、型号、局域网地址、序列号、访问码 | 用于识别、验证和连接设备。保存在这台 iPhone 的钥匙串中，仅在解锁时可用，不通过 iCloud 钥匙串同步 | 在设备详情中选择「编辑或移除」，或到「设置 → 隐私与数据 → 移除本机全部配对」 |
| 排序偏好 | 记住按状态或名称排列的选择，保存在本机应用设置中 | 在设备页更改选择，或删除应用以清除应用偏好 |
| 可选诊断 | 默认关闭。打开后仅记录版本、时间、操作阶段和错误分类，最多保留最近 100 条，存入受保护且不备份的本机缓存 | 在「设置 → 诊断记录」中点「清空记录」。关闭记录不会删除已有内容，系统也可能清理缓存 |

卸载应用后，钥匙串中的记录可能仍在。请在卸载或转让手机前主动移除配对。移除手机配对不会修改打印机，也不会删除电脑上已有的副本。

## 本地网络和相机

- **本地网络**用于从已添加的打印机读取状态和画面，或连接你选择的电脑进行配对。应用在前台通过 Wi-Fi 验证打印机证书和序列号，使用访问码认证。任务状态、进度、层数、温度和异常信息用于本机显示，不建立云端历史记录。
- **打印任务**切换时，为避免把上一个任务的进度显示在新任务上，应用会在内存里比对打印机上报的任务编号、子任务名称和打印文件名。这些信息不会写入配对资料或诊断记录，也不会发送给开发者或配对电脑。
- **打印机摄像头**只在你打开监控时传来画面。「全部监控」同时连接多台打印机，放大一路时其他画面仍保持连接。应用不录像、不转发，单次最长两分钟，离开监控或切到后台即停止。
- **iPhone 相机**仅在你主动扫码时用于本机识别二维码，不保存照片。拒绝相机权限仍可手动添加打印机。撤销本地网络权限后，直连打印机和在线配对将不可用。

你可以从「设置 → 隐私与数据 → 管理系统权限」进入 iOS 设置，随时撤销相机或本地网络权限。请只连接获准使用的设备，在打开画面前确认你有权查看现场。

## 什么时候会向电脑发送资料

只扫描你信任的电脑生成的码。在线配对时，应用在本机检查 Wi-Fi 网络接口的局域网地址和子网掩码，确认连接路径，再与同一子网的电脑加密交换临时验证信息。电脑向手机发送时，电脑端同意后才向手机传输所选资料。离线加密码直接在手机解密，经你确认后可新增设备或更新已有记录。

从手机发送到电脑时，手机先发送临时验证信息和所选台数。只有你点「确认发送」后，所选打印机的名称、型号、序列号、局域网地址和**访问码**才会加密传给该电脑。接收方可以保存资料并使用访问码连接打印机。发送后无法在手机上远程撤回，需要在接收端另行删除。

## 复制、外部网站和联系开发者

只有点「复制脱敏记录」时，应用才会把诊断文本写入本机剪贴板，五分钟后过期。你主动粘贴到其他应用的副本由接收方管理。分享桌面版网址只会分享公开链接，不附带设备资料。

查看在线文档、项目或反馈页面会打开 GitHub。网站可能按照 [GitHub 隐私声明](https://docs.github.com/zh/site-policy/privacy-policies/github-general-privacy-statement)处理浏览器发送的网络信息。公开问题中的内容人人可见。联系开发者时，请不要发送访问码、配对二维码、设备清单、内网地址或监控截图。

你主动提供的反馈和联系方式用于回复、排查问题及处理隐私请求。开发者只在处理所需的时间内保留自己管理的副本，法律另有要求的除外。公开反馈可由你在 GitHub 编辑，或通过[技术支持](ios-support.md)联系维护者请求更正或删除。隐私政策更新时会在本页标明日期。

## Privacy policy for iPhone

Updated December 25, 2026 · [Support](ios-support.md)

竹哨 connects directly to 3D printers you add on your local network. No account is required. The developer does not receive pairing records, print jobs, video or diagnostics from the app. The app contains no ads, third-party analytics or cross-app tracking. We do not sell user data.

- Printer names, models, local addresses, serial numbers and access codes are kept in the device-only Keychain for authentication and connection. They are available only when the phone is unlocked and do not sync through iCloud Keychain. Sorting preferences are stored in app settings.
- While the app is active, it verifies the printer certificate and serial number and reads status over Wi-Fi. Live video starts only on request. The grid keeps other feeds connected while you enlarge one. Video stops on exit, in the background or after two minutes. The app does not record or forward footage.
- To distinguish consecutive print jobs, the app compares job IDs, subtask names and print file names in memory. These values are not saved in pairing records or diagnostics or sent to the developer or a paired computer.
- The phone camera reads pairing codes locally on request. No photos are saved. You can add printers manually. Revoke Camera or Local Network access in iOS Settings. Without local network access, direct monitoring and online pairing will stop working.
- Online pairing checks the Wi-Fi interface address and subnet mask locally and exchanges temporary verification data with a computer you select on the same subnet. Offline imports are decrypted locally. For transfers to a computer, the selected count is sent first. Only after you confirm does the app send the selected printer details, including access codes, over an encrypted connection. The recipient can save and use these credentials. Delete copies on the receiving computer separately.
- Remove a printer in its details or use 设置 → 隐私与数据 → 移除本机全部配对 to erase all pairings before uninstalling. Keychain records may survive removal of the app.
- Diagnostics are off by default. Up to 100 entries containing the version, time, stage and error category stay in a protected cache excluded from backups. Clear them in 设置 → 诊断记录. Copies you request expire from the local clipboard after five minutes. Pasted copies are controlled by the recipient.
- Opening online documentation or submitting feedback on GitHub is subject to [GitHub’s privacy statement](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement). Issues are public. Never post credentials, QR codes, network details or footage. We use feedback and contact details you choose to send to respond and troubleshoot. We keep our copies only as long as needed for that purpose or as required by law. [Contact support](ios-support.md) for privacy, correction or deletion requests.
