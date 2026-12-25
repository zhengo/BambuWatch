import SwiftUI
import UIKit

// Credentials and serial numbers should never be offered to keyboard extensions.
final class KeyboardPolicy:NSObject, UIApplicationDelegate {
    func application(_ application:UIApplication,
                     shouldAllowExtensionPointIdentifier identifier:UIApplication.ExtensionPointIdentifier) -> Bool {
        identifier != .keyboard
    }
}

private struct PrivacyShield:ViewModifier {
    @Environment(\.scenePhase) private var phase
    @Environment(\.isSceneCaptured) private var captured

    func body(content:Content) -> some View {
        let hidden = phase != .active || captured
        content.privacySensitive()
            .opacity(hidden ? 0:1)
            .accessibilityHidden(hidden)
            .allowsHitTesting(!hidden)
            .overlay {
                if hidden {
                    ZStack {
                        Color(uiColor:.systemBackground).ignoresSafeArea()
                        VStack(spacing:12) {
                            BrandIcon(size:52)
                            Text("竹哨").font(.title2.bold())
                            if captured {
                                Text("录屏或屏幕共享期间已隐藏内容").foregroundStyle(.secondary)
                            }
                        }
                    }
                }
            }
            .transaction {if hidden {$0.disablesAnimations=true}}
    }
}

extension View {
    func protectContent() -> some View {modifier(PrivacyShield())}
}

struct PrivacyPolicyView:View {
    var body:some View {
        List {
            Section {
                Label("竹哨 · iOS",systemImage:"lock.shield").font(.headline)
                Text("竹哨是局域网内的只读打印看板。无需注册账号，不使用广告、第三方统计或跨应用跟踪。开发者不接收配对资料、打印任务、监控画面或诊断记录。")
            }
            Section("扫码与导入") {
                Text("只有主动扫码才请求相机权限。竹哨在手机上识别二维码，不保存照片。也可手动添加设备。")
                Text("请只扫描自己信任的电脑生成的码。在线配对会通过加密连接向同一子网的电脑发送本次邀请的临时验证信息。电脑允许后，手机保存新增设备。同一序列号保留原记录。")
                Text("离线加密码在本机解密。确认后保存设备，已有记录可能更新地址和访问码。取消或退到后台会丢弃未确认内容。")
            }
            Section("桌面版介绍") {
                Text("介绍页在本机显示。点「在 GitHub 查看」会打开外部网站。系统分享只提供项目公开网址，不附带打印机资料、访问码或诊断记录。")
            }
            Section("发送到电脑") {
                Text("扫描受信任电脑的接收二维码后，手机先通过加密连接发送本次临时验证信息和所选台数。电脑就绪后，只有你在手机点「确认发送」才会发送所选打印机名称、型号、序列号、局域网地址和访问码。")
                Text("接收方可以使用这些访问码连接打印机。电脑会保存新增设备，已有序列号跳过。发送后无法远程撤回，删除手机配对也不会删除电脑上的记录。")
            }
            Section("本机存储与连接") {
                Text("首页排序偏好保存在本机应用设置中，不包含设备资料。")
                Text("名称、型号、局域网地址、序列号和访问码保存在本机钥匙串，仅在解锁后可用，不随 iCloud 钥匙串同步。请在换机或卸载前移除不再需要的配对。")
                Text("应用在前台通过 Wi-Fi 直接连接已添加的打印机，验证设备证书与序列号，并使用访问码认证。状态数据只用于本机展示和识别任务变化。")
                Text("仅在你打开监控时接收画面。「全部监控」同时连接所有已配对相机，放大时其他相机保持连接。不录像、不转发。单次最长两分钟，退出监控或离开应用即关闭。")
            }
            Section("可选诊断与分享") {
                Text("本机诊断默认关闭。开启后最多保留 100 条版本、时间、阶段及故障分类，存入受保护且排除备份的缓存。可随时关闭、清空。")
                Text("点击复制才会将脱敏记录放入本机剪贴板，5 分钟后过期。你主动粘贴到其他应用的副本由接收方管理。")
            }
            Section("撤销权限与删除") {
                Text("在 iOS 设置中可撤销竹哨的相机和本地网络权限。撤销权限后相关功能将无法使用。")
                Text("在设备详情的管理菜单中移除单台设备，或在「隐私与数据」中移除本机全部配对。卸载应用可能仍保留钥匙串记录。移除配对不会改变电脑或打印机的设置。")
            }
        }
        .navigationTitle("隐私政策").navigationBarTitleDisplayMode(.inline)
    }
}

struct PrivacyControls:View {
    @ObservedObject var fleet:Fleet
    @State private var confirm=false
    @State private var result=""
    var body:some View {
        List {
            Section {
                NavigationLink { PrivacyPolicyView() } label: {
                    Label("隐私政策",systemImage:"hand.raised")
                }
                Button("管理系统权限",systemImage:"gear") {
                    if let url=URL(string:UIApplication.openSettingsURLString) {
                        UIApplication.shared.open(url)
                    }
                }
            } footer: {
                Text("录屏或屏幕共享时隐藏应用内容。请避免在设备信息和配对页面截屏。")
            }
            Section {
                Button("移除本机全部配对",role:.destructive){confirm=true}
                    .disabled(fleet.machines.isEmpty)
                if !result.isEmpty {Text(result)}
            } footer: {
                Text("此操作会从本机钥匙串删除所有打印机配对和访问码。如需清空诊断记录，请前往「设置 → 诊断记录」。")
            }
        }
        .navigationTitle("隐私与数据").navigationBarTitleDisplayMode(.inline)
        .confirmationDialog("移除本机全部配对？",isPresented:$confirm,titleVisibility:.visible) {
            Button("确认移除全部配对",role:.destructive) {
                do { try fleet.forgetAll(); result="已移除本机全部配对。" }
                catch { result="删除失败。请解锁手机后重试。" }
            }
            Button("取消",role:.cancel){}
        } message:{Text("删除后需要重新添加。电脑和打印机上的资料不受影响。")}
    }
}
