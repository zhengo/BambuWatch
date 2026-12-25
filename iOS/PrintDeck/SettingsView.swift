import SwiftUI

struct SettingsView: View {
    @ObservedObject var fleet: Fleet
    let continueSetup: () -> Void

    var body: some View {
        List {
            Section("跨设备使用") {
                NavigationLink {
                    DesktopGuide(hasDevices: !fleet.machines.isEmpty,
                                 canContinue: fleet.problem == nil,
                                 continueSetup: continueSetup)
                } label: {
                    Label {
                        VStack(alignment: .leading, spacing: 4) {
                            Text("试用 Windows 桌面版")
                            Text("下载指南与设备配对")
                                .font(.subheadline).foregroundStyle(.secondary)
                        }
                        .padding(.vertical, 4)
                    } icon: {
                        Image(systemName: "desktopcomputer")
                    }
                }
            }
            Section("隐私与支持") {
                NavigationLink {
                    PrivacyControls(fleet: fleet)
                } label: {
                    Label("隐私与数据", systemImage: "hand.raised")
                }
                NavigationLink {
                    DiagnosticsView()
                } label: {
                    Label("诊断记录", systemImage: "list.clipboard")
                }
            }
            Section {
                NavigationLink {
                    AboutView()
                } label: {
                    Label("关于竹哨", systemImage: "info.circle")
                }
            }
        }
        .navigationTitle("设置")
    }
}

enum AppVersion {
    static let release = Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "—"
    static let build = Bundle.main.infoDictionary?["CFBundleVersion"] as? String ?? "—"
}

private struct AboutView: View {
    var body: some View {
        List {
            Section {
                VStack(spacing: 10) {
                    BrandIcon(size: 88).padding(.bottom, 6)
                    Text("竹哨").font(.title.bold())
                    Text("局域网 3D 打印看板").font(.headline)
                    Text("iOS \(AppVersion.release)（Build \(AppVersion.build)）").font(.subheadline.monospacedDigit())
                        .foregroundStyle(.secondary).textSelection(.enabled)
                }
                .frame(maxWidth: .infinity)
                .multilineTextAlignment(.center)
                .padding(.vertical, 12)
                .listRowBackground(Color.clear)
            }
            Section("功能") {
                Label("查看多台打印机的进度、剩余时间和异常提醒。", systemImage: "square.grid.2x2")
                Label("按需查看实时画面，支持多路平铺和单路全屏。", systemImage: "video")
            }
            Section("数据与隐私") {
                Label("无需注册账号。手机通过 Wi-Fi 直连打印机，仅读取状态和画面，不控制打印，也不保存视频。", systemImage: "lock.shield")
                NavigationLink {
                    PrivacyPolicyView()
                } label: {
                    Label("隐私政策", systemImage: "hand.raised")
                }
            }
        }
        .navigationTitle("关于竹哨")
        .navigationBarTitleDisplayMode(.inline)
    }
}
