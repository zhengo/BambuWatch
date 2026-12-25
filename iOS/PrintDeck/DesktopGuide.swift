import SwiftUI

// The only share item is a public, version-independent URL. This view has
// no access to the fleet, stored credentials, or pairing sessions.
struct DesktopGuide: View {
    private static let project = URL(string: "https://github.com/zhengo/BambuWatch")!
    let hasDevices: Bool
    let canContinue: Bool
    let continueSetup: () -> Void

    var body: some View {
        List {
            Section {
                VStack(spacing: 12) {
                    Image(systemName: "display")
                        .font(.system(size: 80, weight: .light))
                        .foregroundStyle(.teal)
                        .overlay { BrandIcon(size: 36).offset(y: -6) }
                        .accessibilityHidden(true)
                    Text("竹哨 Windows 版").font(.title2.bold())
                    Text("工作时在任务栏看进度和预计完成时间。遇到异常会弹出提醒，想看现场时可以在大屏上平铺多台画面。")
                        .foregroundStyle(.secondary).font(.subheadline)
                    Text("Windows 11 x64 · 免费开源 · 免安装")
                        .font(.footnote.weight(.semibold)).foregroundStyle(.teal)
                }
                .multilineTextAlignment(.center)
                .frame(maxWidth: .infinity).padding(.vertical, 8)
                .listRowBackground(Color.clear)
                .listRowInsets(EdgeInsets(top: 0, leading: 4, bottom: 0, trailing: 4))
            }
            Section {
                ShareLink(item: Self.project,
                          preview: SharePreview("竹哨 Windows 版", image: Image("BrandMark"))) {
                    Label("分享 Windows 版链接", systemImage: "square.and.arrow.up")
                        .font(.headline).frame(maxWidth: .infinity, minHeight: 44)
                }
                .tint(Color(red: 0, green: 0.47, blue: 0.40))
                Link(destination: Self.project) {
                    VStack(alignment: .leading, spacing: 4) {
                        Label("在 GitHub 查看", systemImage: "arrow.up.right.square")
                        Text("github.com/zhengo/BambuWatch").font(.footnote)
                            .foregroundStyle(.secondary)
                    }
                }
            } header: {
                Text("把链接发给自己，在电脑上打开")
            } footer: {
                Text("只分享公开网址，不含打印机资料或访问码。手机版可独立使用。")
            }
            Section("在电脑上开始使用") {
                step(1, "下载并打开", "在电脑浏览器打开项目页，点「下载 Windows 11 x64 免安装版」。解压 ZIP，双击 BambuWatch.exe。")
                step(2, "找到竹哨", "点击任务栏时钟旁的竹哨图标。如果没有看到，展开隐藏图标。")
                if hasDevices {
                    step(3, "沿用手机里的打印机", "电脑和手机连到同一可信局域网的同一子网。在电脑「设备管理」点「从手机接收」，生成接收二维码。")
                    step(4, "扫码确认", "在手机选择打印机，点「下一步」扫码。电脑就绪后，在手机点「确认发送」以传送设备资料和访问码。旧版电脑如有提示，请先点「允许接收」。")
                } else {
                    step(3, "添加打印机", "在电脑「设备管理」完成配对。已有设备时，勾选要导入的打印机，生成扫码邀请。")
                    step(4, "在手机上导入", "两端连接同一可信局域网的同一子网。手机在设备页点「＋」→「扫码导入」，核对两端标识，在电脑点「允许」。")
                }
                if canContinue {
                    Button(action: continueSetup) {
                        Label(hasDevices ? "选择设备发到电脑" : "添加打印机或从电脑导入",
                              systemImage: hasDevices ? "desktopcomputer" : "plus.circle")
                            .font(.headline).frame(minHeight: 44)
                    }
                } else {
                    Text("钥匙串暂不可用，请在设备页重试后再配对。").foregroundStyle(.secondary)
                }
            }
            Section("其他平台") {
                Label("macOS（Mac 版）、Android（安卓）和 HarmonyOS（鸿蒙）均在开发中，尚未发布。", systemImage: "hammer")
                    .font(.subheadline).foregroundStyle(.secondary)
            }
        }
        .navigationTitle("桌面版").navigationBarTitleDisplayMode(.inline)
    }

    private func step(_ number: Int, _ title: String, _ instructions: String) -> some View {
        HStack(alignment: .top, spacing: 12) {
            Image(systemName: "\(number).circle.fill")
                .font(.title3).foregroundStyle(.teal).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 5) {
                Text(title).font(.headline)
                Text(instructions).font(.subheadline).foregroundStyle(.secondary)
            }
        }
        .padding(.vertical, 5)
        .accessibilityElement(children: .combine)
    }
}
