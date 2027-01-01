import SwiftUI
import UserNotifications

private let jade = Color(red: 0.02, green: 0.57, blue: 0.46)

struct Panel: View {
    @ObservedObject var monitor: Monitor
    @State private var draft: Printer?
    @State private var editing = false
    @State private var error: String?
    @State private var deleting = false
    let close: () -> Void
    let checkOnly: Bool

    private func begin(_ id: UUID? = nil) {
        editing = id != nil
        draft = monitor.editor(id)
        error = nil
        deleting = false
    }

    private func cancel() {
        draft?.code = ""
        draft = nil
        deleting = false
        error = nil
    }

    var body: some View {
        VStack(spacing: 14) {
            HStack(spacing: 10) {
                Image(nsImage: NSApplication.shared.applicationIconImage)
                    .resizable().frame(width: 32, height: 32)
                Text(draft == nil ? "竹哨" : (editing ? "编辑打印机" : "添加打印机"))
                    .font(.system(size: 17, weight: .semibold))
                Spacer()
                if draft == nil && monitor.storageError == nil {
                    Button { begin() } label: { Label("添加", systemImage: "plus") }
                        .help("添加局域网打印机")
                }
                Button { cancel(); close() } label: { Image(systemName: "xmark") }
                    .buttonStyle(.plain).help("收起面板，继续监控")
            }
            if let binding = Binding($draft) {
                form(binding)
            } else if let problem = monitor.storageError {
                Text(problem).foregroundStyle(.secondary)
                Button("重新读取") { monitor.start() }
            } else {
                overview
            }
            Divider()
            HStack {
                Text("仅局域网 · 只读监控").font(.caption).foregroundStyle(.secondary)
                Spacer()
                Button("退出竹哨") { NSApp.terminate(nil) }
                    .buttonStyle(.plain).keyboardShortcut("q")
            }
        }
        .padding(16).frame(width: 366)
        .background(Color(nsColor: .windowBackgroundColor))
        .tint(jade)
        .onDisappear { cancel() }
    }

    private var overview: some View {
        VStack(spacing: 12) {
            let live = monitor.rows.filter(\.live).count
            let attention = monitor.rows.filter { $0.problem != nil }.count
            HStack {
                Circle().fill(live == 0 ? Color.secondary : jade).frame(width: 7, height: 7)
                Text("\(live)/\(monitor.rows.count) 在线")
                Spacer()
                if attention > 0 { Text("\(attention) 台需处理").foregroundStyle(.orange) }
                else { Text("局域网状态").foregroundStyle(.secondary) }
            }.font(.callout)
            if monitor.rows.isEmpty {
                VStack(spacing: 10) {
                    Image(systemName: "printer").font(.system(size: 30)).foregroundStyle(jade)
                    Text("添加第一台打印机").font(.headline)
                    Text("在打印机网络设置中查看地址和访问码。\nMac 版尚待 H2D Pro 实机验证。")
                        .multilineTextAlignment(.center).foregroundStyle(.secondary).font(.callout)
                    Button("手动添加") { begin() }.buttonStyle(.borderedProminent)
                }.frame(maxWidth: .infinity).padding(.vertical, 28)
                    .background(.background, in: RoundedRectangle(cornerRadius: 14))
            } else {
                ScrollView {
                    VStack(spacing: 0) {
                        ForEach(monitor.rows) { row in
                            if row.id != monitor.rows.first?.id { Divider().padding(.horizontal, 12) }
                            entry(row)
                        }
                    }
                }
                .frame(height: CGFloat(min(3, monitor.rows.count)) * 105)
                .background(.background, in: RoundedRectangle(cornerRadius: 14))
            }
            HStack {
                let allowed = monitor.notificationState == .authorized || monitor.notificationState == .provisional
                Label(allowed ? "异常提醒已启用" : "菜单栏会标记异常", systemImage: allowed ? "bell" : "bell.slash")
                    .font(.callout).foregroundStyle(.secondary)
                Spacer()
                if !allowed {
                    Button(monitor.notificationState == .denied ? "通知设置" : "开启通知") {
                        if !checkOnly { monitor.enableNotifications() }
                    }
                }
            }
            if monitor.notificationError {
                Text("系统通知不可用，请查看菜单栏或检查通知权限。").font(.caption).foregroundStyle(.orange)
            }
        }
    }

    private func entry(_ row: MonitorRow) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Text(row.name).font(.headline).lineLimit(1).truncationMode(.middle)
                Spacer()
                Text(row.title).foregroundStyle(row.problem != nil ? Color.orange : row.live ? jade : Color.secondary)
                Menu {
                    Button("编辑设备") { begin(row.id) }
                    Button("重新连接") { monitor.reconnect(row.id) }
                } label: { Image(systemName: "ellipsis.circle") }
                    .menuStyle(.borderlessButton).menuIndicator(.hidden).frame(width: 22)
                    .help("编辑或重新连接")
            }
            TimelineView(.periodic(from: .now, by: 30)) { _ in
                HStack(alignment: .top) {
                    Text(row.hint).font(.callout).lineLimit(2).help(row.hint)
                        .foregroundStyle(row.problem == nil ? Color.secondary : Color.orange)
                    Spacer()
                    if row.live, let percent = row.reading.percent {
                        Text("\(percent)%").monospacedDigit().fontWeight(.medium)
                    }
                }
            }
            if row.live, let percent = row.reading.percent {
                ProgressView(value: Double(percent), total: 100).progressViewStyle(.linear)
            }
        }.padding(.horizontal, 14).frame(height: 104)
    }

    private func form(_ item: Binding<Printer>) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("仅添加同一可信子网的设备。").font(.callout).foregroundStyle(.secondary)
            TextField("设备名称", text: item.name)
            TextField("局域网 IPv4 地址", text: item.address)
            TextField("打印机序列号", text: item.serial)
            SecureField(editing ? "访问码（序列号不变时可留空）" : "8 位访问码", text: item.code)
            Text("配对资料保存在此 Mac 的钥匙串。").font(.caption).foregroundStyle(.secondary)
            if let error { Text(error).foregroundStyle(.red).font(.callout) }
            HStack {
                if editing {
                    Button(deleting ? "确认移除" : "移除设备", role: .destructive) {
                        if !deleting { deleting = true; return }
                        do { try monitor.remove(item.wrappedValue.id); cancel() }
                        catch { self.error = error.localizedDescription }
                    }
                }
                Spacer()
                Button("取消") { cancel() }.keyboardShortcut(.cancelAction)
                Button("保存并连接") {
                    do { try monitor.save(item.wrappedValue); cancel() }
                    catch { self.error = error.localizedDescription }
                }.buttonStyle(.borderedProminent).keyboardShortcut(.defaultAction)
            }.padding(.top, 4)
        }.textFieldStyle(.roundedBorder)
    }
}
