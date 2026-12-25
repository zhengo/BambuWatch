import SwiftUI

@main struct PrintDeckApp: App {
    @UIApplicationDelegateAdaptor(KeyboardPolicy.self) private var keyboardPolicy
    var body: some Scene { WindowGroup { Dashboard() } }
}

enum Panel: Identifiable {
    case pair(Printer?, entry: Pairing.Entry = .standard), video, share
    var id: String { switch self { case .pair: "pair"; case .video: "video"; case .share: "share" } }
}
enum DeviceOrder:String {
    case status, name

    private func rank(_ machine:Machine) -> Int {
        switch machine.link {
        case .trust,.auth,.denied,.malformed: return 0
        case .live: break
        default: return 4
        }
        let data=machine.data
        let cancelled=[0x0300400C,0x0500400E].contains(data.error)
        if (!cancelled && (data.error != 0 || data.state == "FAILED")) ||
            data.hms.contains(where:{Reading.service[$0] == nil && !Reading.info($0)}) ||
            [17,20,21,23,27,28,32,33,34,35].contains(data.stage ?? -1) {return 0}
        if cancelled {return 3}
        if data.issue != nil {return 1}
        switch data.state {
        case "RUNNING","PREPARE","SLICING": return 2
        case "FINISH","IDLE","CANCELLED","CANCELED": return 3
        default:return 4
        }
    }

    func ordered(_ rows:[Machine]) -> [Machine] {
        // A stable display copy keeps ties in their original pairing order.
        rows.map { (machine:$0,rank:self == .status ? rank($0) : 0) }.sorted { a,b in
            if a.rank != b.rank {return a.rank < b.rank}
            return a.machine.name.compare(b.machine.name,options:[.numeric,.caseInsensitive,.widthInsensitive],
                                          locale:.current) == .orderedAscending
        }.map(\.machine)
    }
}

struct Dashboard: View {
    @AppStorage("dashboard.order") private var order:DeviceOrder = .status
    @StateObject private var fleet = Fleet()
    @Environment(\.scenePhase) private var phase
    @Environment(\.isSceneCaptured) private var captured
    @State private var panel: Panel?
    @State private var showingWall=false
    var issues: [Machine] { fleet.machines.filter{$0.warning != nil} }
    var body: some View {
        TabView {
            NavigationStack {
                Group {
                    if let error = fleet.problem {
                        ContentUnavailableView {
                            Label("钥匙串不可用",systemImage:"lock")
                        } description: { Text(error) } actions: { Button("重试"){ fleet.activate(true) } }
                    } else if fleet.machines.isEmpty {
                        ScrollView {
                            VStack(spacing:16) {
                                Image("PrintGreen").resizable().scaledToFit().frame(height:140)
                                    .accessibilityHidden(true)
                                Text("添加第一台打印机").font(.title2.bold())
                                Text("连接公司 Wi-Fi，查看 H2D Pro 的打印状态和实时画面。")
                                    .foregroundStyle(.secondary).multilineTextAlignment(.center)
                                MainAction(title:"添加打印机",icon:"plus") { panel = .pair(nil) }
                                Label("局域网直连 · 只读",systemImage:"lock.shield").foregroundStyle(.secondary).font(.footnote)
                            }
                            .padding(22).frame(maxWidth:460).frame(maxWidth:.infinity)
                        }.scrollBounceBehavior(.basedOnSize)
                    } else {
                        ScrollView {
                            LazyVStack(spacing:14) {
                                HStack {
                                    Text("打印机 · \(fleet.machines.count) 台")
                                    Spacer()
                                    Button {
                                        guard phase == .active, !captured, !showingWall, panel == nil else {return}
                                        fleet.watchAll()
                                        showingWall=fleet.wall.running
                                    } label:{
                                        Label("全部监控",systemImage:"rectangle.split.2x2.fill")
                                            .font(.subheadline.weight(.semibold)).frame(minHeight:44)
                                    }.foregroundStyle(.teal)
                                    .accessibilityHint("同时打开所有已配对打印机的实时画面")
                                }.font(.subheadline).foregroundStyle(.secondary).padding(.horizontal,5)
                                Picker("设备排序",selection:$order) {
                                    Text("按状态").tag(DeviceOrder.status)
                                    Text("按名称").tag(DeviceOrder.name)
                                }.pickerStyle(.segmented)
                                ForEach(order.ordered(fleet.machines)) { m in MachineCard(machine:m){ watch(m.id) } }
                            }.padding(16).frame(maxWidth:620).frame(maxWidth:.infinity)
                        }
                    }
                }
                .background(Color(uiColor:.systemGroupedBackground).ignoresSafeArea())
                .safeAreaInset(edge: .top, spacing: 0) { deviceHeader }
                .toolbar(.hidden, for: .navigationBar)
                .navigationDestination(for:UUID.self) { id in
                    detail(id).toolbar(.visible, for: .navigationBar)
                }
            }.tabItem { Label("设备",systemImage:"square.grid.2x2.fill") }
            NavigationStack {
                List(issues) { m in
                    NavigationLink(value:m.id) {
                        VStack(alignment:.leading,spacing:8) {
                            Text(m.name).font(.headline)
                            Text(m.warning ?? "").foregroundStyle(.secondary).font(.subheadline)
                        }
                    }
                }
                .overlay { if issues.isEmpty { ContentUnavailableView("暂无提醒",systemImage:"bell") } }
                .navigationTitle("设备提醒").navigationDestination(for:UUID.self) { detail($0) }
            }.tabItem { Label("提醒",systemImage:"bell.fill") }.badge(issues.count)
            NavigationStack {
                SettingsView(fleet:fleet) {
                    guard phase == .active, !captured, panel == nil, fleet.problem == nil else {return}
                    panel = fleet.machines.isEmpty ? .pair(nil) : .share
                }
            }.tabItem { Label("设置",systemImage:"gearshape") }
        }
        .tint(.teal)
        .protectContent()
        .sheet(item:$panel,onDismiss:{ fleet.stopVideo() }) { selection in
            switch selection {
            case .pair(let item, let entry): Pairing(fleet:fleet,existing:item,entry:entry).protectContent()
            case .share: ShareView(fleet:fleet).protectContent()
            case .video: MonitorView(fleet:fleet).protectContent()
            }
        }
        .fullScreenCover(isPresented:$showingWall,onDismiss:{fleet.wall.stop()}) {
            AllMonitors(fleet:fleet,wall:fleet.wall,order:order).protectContent()
        }
        .onChange(of:phase,initial:true) { _,state in
            fleet.activate(state == .active && !captured)
            if state != .active {showingWall=false}
            if state == .background { panel = nil; fleet.discardDisplay() }
        }
        .onChange(of:captured) { _,hidden in
            fleet.activate(!hidden && phase == .active)
            if hidden {showingWall=false; panel = nil; fleet.discardDisplay()}
        }
        .onReceive(NotificationCenter.default.publisher(for:UIApplication.protectedDataWillBecomeUnavailableNotification)) { _ in
            fleet.activate(false); showingWall=false; panel = nil; fleet.discardDisplay()
        }
    }
    // Reserve the full wordmark width outside the compact navigation bar.
    private var deviceHeader: some View {
        HStack(alignment: .center, spacing: 10) {
            BrandIcon(size: 42)
            VStack(alignment: .leading, spacing: 1) {
                Text("竹哨")
                    .font(.title3.bold())
                    .foregroundStyle(.primary)
                Text(verbatim: "v" + AppVersion.release)
                    .font(.caption.weight(.medium).monospacedDigit())
                    .foregroundStyle(.secondary)
            }
            .dynamicTypeSize(...DynamicTypeSize.xxxLarge)
            .fixedSize(horizontal: true, vertical: true)
            .accessibilityElement(children: .combine)
            .accessibilityAddTraits(.isHeader)
            Spacer(minLength: 8)
            if #available(iOS 26.0, *) {
                addMenu.glassEffect(.regular.interactive(), in: Circle())
            } else {
                addMenu.background(.regularMaterial, in: Circle())
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 4)
        .frame(maxWidth: .infinity)
        .background(Color(uiColor: .systemGroupedBackground))
    }
    private var addMenu: some View {
        Menu {
            Button("手动添加", systemImage: "square.and.pencil") {
                panel = .pair(nil, entry: .manual)
            }
            Button("扫码导入", systemImage: "qrcode.viewfinder") {
                panel = .pair(nil, entry: .scan)
            }
            Button("发送到电脑", systemImage: "desktopcomputer") {
                panel = .share
            }
            .disabled(fleet.machines.isEmpty)
        } label: {
            Label("添加或发送设备", systemImage: "plus")
                .labelStyle(.iconOnly)
                .font(.title3.weight(.medium))
                .foregroundStyle(.primary)
                .frame(minWidth: 44, minHeight: 44)
        }
        .menuOrder(.fixed)
        .disabled(fleet.problem != nil)
    }
    func watch(_ id: UUID) { fleet.watch(id); panel = .video }
    @ViewBuilder func detail(_ id: UUID) -> some View {
        if let m = fleet.machines.first(where:{$0.id == id}) {
            MachineDetail(machine:m){ watch(id) }
                .toolbar {
                    Menu {
                        Button("重新连接",systemImage:"arrow.clockwise"){ fleet.reconnect(id) }
                        Button("编辑或移除",systemImage:"pencil"){ panel = .pair(fleet.printer(id)) }
                    } label: { Label("管理设备",systemImage:"ellipsis") }
                }
        } else { ContentUnavailableView("设备已移除",systemImage:"cube") }
    }
}

struct StatusLabel: View {
    let machine: Machine
    var body: some View {
        HStack(spacing:5) {
            Circle().fill(machine.tint).frame(width:7,height:7)
            Text(machine.status)
        }.font(.caption.weight(.semibold)).padding(.vertical,6).padding(.horizontal,10)
            .background(machine.tint.opacity(0.12),in:Capsule())
    }
}
struct MainAction: View {
    let title: String
    let icon: String
    let action: () -> Void

    private var button: some View {
        Button(action: action) {
            Label(title, systemImage: icon)
                .font(.headline)
                .frame(maxWidth: .infinity, minHeight: 32)
        }
        .controlSize(.large)
        .tint(Color(red: 0.0, green: 0.47, blue: 0.40))
    }

    @ViewBuilder var body: some View {
        #if compiler(>=6.2)
        if #available(iOS 26.0, *) {
            button.buttonStyle(.glassProminent)
        } else {
            button.buttonStyle(.borderedProminent).buttonBorderShape(.capsule)
        }
        #else
        button.buttonStyle(.borderedProminent).buttonBorderShape(.capsule)
        #endif
    }
}

struct BrandIcon:View {
    let size:CGFloat
    private var shape:RoundedRectangle {
        RoundedRectangle(cornerRadius:size * 0.23,style:.continuous)
    }
    private var mark:some View {
        Image("BrandMark").resizable().frame(width:size,height:size)
            .clipShape(shape).accessibilityHidden(true)
    }
    @ViewBuilder var body:some View {
        if #available(iOS 26.0, *) {
            mark.glassEffect(.clear,in:shape)
        } else {
            mark
        }
    }
}
