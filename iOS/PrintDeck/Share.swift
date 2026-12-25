import SwiftUI
import Network
import Darwin
import AVFoundation
import VisionKit

#if DEBUG
struct FixtureShareView: View {
    let items:[PreviewItem]
    @State private var selected:Set<UUID>
    @State private var mode = 0
    @State private var preview = false
    @State private var approvedNetwork = false
    @State private var compare = false
    @StateObject private var demo = DemoSender()
    @Environment(\.scenePhase) private var phase
    @Environment(\.dismiss) private var dismiss
    init(items:[PreviewItem],recent:Set<UUID>) {
        self.items = items
        _selected = State(initialValue:recent.intersection(items.map(\.id)))
    }
    var body: some View {
        NavigationStack {
            Form {
                Picker("用途",selection:$mode) {
                    Text("设备预览").tag(0)
                    Text("模拟联调").tag(1)
                }.pickerStyle(.segmented).disabled(demo.running)
                if mode == 0 {
                    Section {
                        ForEach(items) { item in
                            Button {
                                if !selected.insert(item.id).inserted { selected.remove(item.id) }
                            } label: {
                                HStack {
                                    VStack(alignment:.leading) {
                                        Text(item.name).foregroundStyle(.primary)
                                        Text("\(item.model) · 尾号 \(item.suffix)").foregroundStyle(.secondary).font(.caption)
                                    }
                                    Spacer()
                                    Image(systemName:selected.contains(item.id) ? "checkmark.circle.fill":"circle")
                                }
                            }.disabled(selected.count >= 16 && !selected.contains(item.id))
                        }
                        Button("预览已选设备（\(selected.count)）"){ preview = true }.disabled(selected.isEmpty)
                    } footer: { Text("真实设备仅供本机预览。模拟联调只发送两条内置虚构数据，不会使用此处的选择。") }
                } else {
                    simulation
                }
            }
            .navigationTitle("发送到电脑").navigationBarTitleDisplayMode(.inline)
            .toolbar { Button("关闭"){ demo.stop(); dismiss() } }
            .sheet(isPresented:$preview) {
                NavigationStack {
                    List(items.filter{selected.contains($0.id)}) { p in
                        LabeledContent(p.name,value:"\(p.model) · 尾号 \(p.suffix)")
                    }.navigationTitle("仅本机预览")
                    .toolbar { Button("完成"){preview = false} }
                }.privacySensitive()
            }
        }
        .privacySensitive().opacity(phase == .active ? 1:0)
        .onChange(of:phase) { _,new in
            if new != .active { demo.stop(); compare = false; approvedNetwork = false; preview = false }
        }
        .onDisappear { demo.stop() }
    }
    @ViewBuilder private var simulation: some View {
        Section("仅限模拟接收端") {
            Label("模拟设备 1、模拟设备 2",systemImage:"desktopcomputer")
            Text("只在公司 Wi-Fi 下使用 Windows 隔离联调版。电脑不得保存到正式配置或连接模拟地址。").font(.footnote)
            if !demo.running {
                Toggle("我已确认公司网络和模拟接收端",isOn:$approvedNetwork)
                Button("开始模拟配对"){ compare = false; approvedNetwork = false; demo.begin() }
                    .disabled(!approvedNetwork)
            }
        }
        if !demo.message.isEmpty {
            Section {
                Text(demo.message)
                if !demo.code.isEmpty {
                    Text(demo.code).font(.system(.title2,design:.monospaced).bold()).minimumScaleFactor(0.6).lineLimit(1)
                }
                if !demo.display.isEmpty {
                    LabeledContent("两端核对字符",value:demo.display).monospaced()
                }
                if demo.running { Label("剩余 \(demo.seconds) 秒",systemImage:"timer") }
            }
        }
        if demo.canConfirm {
            Section("电脑选择") {
                ForEach(demo.choices,id:\.number) { choice in
                    LabeledContent("模拟设备 \(choice.number)",value:choice.title)
                }
                Toggle("核对字符一致，且电脑选择无误",isOn:$compare)
                Button("确认发送模拟数据"){ demo.confirm() }.disabled(!compare)
            }
        }
        if demo.running { Button("取消配对",role:.destructive){demo.stop()} }
    }
}

private struct SimulationStep: Decodable {
    struct Choice:Decodable {
        let number:Int
        let action:String
        var title:String { ["add":"新增","update":"仅更新资料","replaceAccess":"替换模拟访问码"][action] ?? "未知" }
    }
    let seq:Int
    let wire:Data
    let display:String
    let choices:[Choice]
}

// Own the opaque Rust session on a single queue. No printer data can be passed to this API.
private final class FixturePeer {
    private let queue = DispatchQueue(label:"BWPair.fixture",qos:.userInitiated)
    private var handle: UnsafeMutableRawPointer?
    init?(sid:[UInt8], digits:[UInt8]) {
        guard sid.count == 16, digits.count == 12, let p = bw_new(sid,digits) else { return nil }
        handle = p
    }
    func step(_ bytes:Data?, completion:@escaping (SimulationStep?)->Void) {
        queue.async {
            guard let p = self.handle else { return }
            var output = [UInt8](repeating:0,count:131072)
            let input = bytes ?? Data()
            let n = input.withUnsafeBytes { raw in
                bw_step(p,raw.bindMemory(to:UInt8.self).baseAddress,input.count,&output,131072)
            }
            let step = n > 0 ? try? JSONDecoder().decode(SimulationStep.self,from:Data(output.prefix(n))) : nil
            DispatchQueue.main.async { completion(step) }
        }
    }
    deinit { if let handle { bw_drop(handle) } }
}

#endif

struct ShareView:View {
    private enum Page:Equatable { case choose, review, scan(UUID), progress }
    @ObservedObject var fleet:Fleet
    @StateObject private var client=PD3Client()
    @Environment(\.dismiss) private var dismiss
    @Environment(\.scenePhase) private var phase
    @State private var selection:Set<UUID>
    @State private var page=Page.choose
    @State private var notice=""
    @State private var permissionRequest:UUID?
    @State private var items:[PreviewItem]

    init(fleet:Fleet) {
        self.fleet=fleet
        let rows=fleet.previewItems
        _items=State(initialValue:rows)
        let recent=rows.filter {fleet.lastAdded.contains($0.id)}
        _selection=State(initialValue:recent.count<=16 ? Set(recent.map(\.id)) : [])
    }
    private var chosen:[PreviewItem] {items.filter{selection.contains($0.id)}}
    var body:some View {
        NavigationStack {
            Group {
                switch page {
                case .choose: picker
                case .review: review
                case .scan(let id):
                    Scanner(prompt: "将电脑的接收二维码放入框内") { text in
                        guard page == .scan(id),phase == .active else {return}
                        guard let text else {
                            notice="无法识别二维码，请检查相机权限并重试。"
                            page = .review
                            return
                        }
                        guard items == fleet.previewItems else {
                            items=fleet.previewItems
                            selection=[]
                            page = .choose
                            notice="设备清单已变化，请重新选择。"
                            return
                        }
                        page = .progress
                        client.beginSending(text,ids:chosen.map(\.id),fleet:fleet)
                    }.id(id)
                case .progress: progress
                }
            }
            .navigationTitle("发送到电脑")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement:.cancellationAction) {
                    if page == .review {
                        Button("重新选择") {notice=""; permissionRequest=nil; page = .choose}
                    } else if case .scan = page {
                        Button("取消扫码") {page = .review}
                    } else {
                        Button(client.finishedSending ? "完成" : client.busy ? "取消" : "关闭") {
                            client.stop("已关闭")
                            dismiss()
                        }.disabled(client.awaitingReceipt)
                    }
                }
            }
        }
        .interactiveDismissDisabled(client.busy)
        .onDisappear { permissionRequest=nil; client.stop("已关闭") }
        .onChange(of:phase) { _, state in
            guard state != .active else {return}
            if client.busy { client.stop("已离开应用，请在电脑重新生成接收码。",event:.interrupted) }
            if case .scan = page {page = .review}
        }
    }
    private func label(_ item:PreviewItem)->some View {
        VStack(alignment:.leading,spacing:4) {
            Text(item.name).font(.headline).foregroundStyle(.primary)
            Text("\(item.model) · 尾号 \(item.suffix)").font(.subheadline).foregroundStyle(.secondary)
        }.padding(.vertical,3)
    }
    private var picker:some View {
        List {
            Section {
                if !notice.isEmpty {Text(notice).foregroundStyle(.orange)}
                ForEach(items) { item in
                    let selected=selection.contains(item.id)
                    Button {
                        if selected {selection.remove(item.id)}
                        else if selection.count<16 {selection.insert(item.id)}
                    } label:{
                        HStack {
                            label(item)
                            Spacer()
                            Image(systemName:selected ? "checkmark.circle.fill":"circle")
                                .font(.title2).foregroundStyle(selected ? Color.teal : Color.secondary)
                        }.contentShape(Rectangle())
                    }.buttonStyle(.plain)
                    .disabled(!selected && selection.count>=16)
                    .accessibilityValue(selected ? "已选择":"未选择")
                }
                if items.isEmpty {Text("请先在设备页点「＋」添加打印机。")}
            } header:{Text("选择打印机 · 已选 \(selection.count) / 16")}
            footer:{Text("每次最多发送 16 台。电脑会跳过已有序列号，保留原记录。")}
        }
        .safeAreaInset(edge:.bottom) {
            MainAction(title:"下一步",icon:"arrow.right") { notice=""; page = .review }
                .disabled(chosen.isEmpty).padding().background(.bar)
        }
    }
    private var review:some View {
        List {
            Section("连接受信任的电脑") {
                Label("在桌面版「设备管理」中点「从手机接收」，再点「生成接收二维码」。",systemImage:"desktopcomputer")
                Text("请在同一公司子网使用，只扫描自己信任的电脑。扫码后先验证连接和台数，你点「确认发送」后才会发送所选设备资料及访问码。")
                if !notice.isEmpty {Text(notice).foregroundStyle(.orange)}
            }
            selectedSection
        }
        .safeAreaInset(edge:.bottom) {
            MainAction(title:"扫描接收二维码",icon:"qrcode.viewfinder") {scan()}
                .disabled(permissionRequest != nil).padding().background(.bar)
        }
    }
    private var selectedSection:some View {
        Section("已选 \(chosen.count) 台") {ForEach(chosen) {item in label(item)}}
    }
    private var progress:some View {
        List {
            Section {
                HStack {
                    if client.finishedSending {Image(systemName:"checkmark.circle.fill").foregroundStyle(.green)}
                    else if client.busy && !client.canSend {ProgressView()}
                    Text(client.stage).font(.headline)
                    Spacer()
                    if client.busy {Text("\(client.left) 秒").monospacedDigit().foregroundStyle(.secondary)}
                }
                Text(client.message)
                if !client.busy && !client.finishedSending {
                    Button("重新扫码") {notice=""; page = .review}
                }
            }
            selectedSection
        }
        .safeAreaInset(edge:.bottom) {
            if client.canSend {
                MainAction(title:"确认发送 \(chosen.count) 台",icon:"lock.fill") {
                    guard phase == .active else {return}
                    client.confirmSending()
                }.padding().background(.bar)
            }
        }
    }
    private func scan() {
        let id=UUID()
        permissionRequest=id
        notice=""
        Diagnostics.record(.scan)
        Task { @MainActor in
            let allowed=await AVCaptureDevice.requestAccess(for:.video)
            guard permissionRequest==id,page == .review else {return}
            permissionRequest=nil
            guard allowed,DataScannerViewController.isSupported,DataScannerViewController.isAvailable else {
                Diagnostics.record(.camera)
                notice="相机不可用，请检查竹哨的相机权限。"
                return
            }
            guard phase == .active else {notice="请回到应用后再次点扫码。";return}
            page = .scan(id)
        }
    }
}

struct Subnet:Hashable {
    let addr:UInt32
    let mask:UInt32
    let index:Int

    // sockaddr_in and NWEndpoint use network-order bytes. Darwin can omit
    // trailing zero octets in the mask. Never read past sa_len.
    static func word(_ ptr:UnsafePointer<sockaddr>?, mask:Bool) -> UInt32? {
        guard let ptr else {return nil}
        let family = Int32(ptr.pointee.sa_family)
        guard family == AF_INET || (mask && family == AF_UNSPEC) else {return nil}
        let offset = MemoryLayout<sockaddr_in>.offset(of: \.sin_addr)!
        let size = min(4,Int(ptr.pointee.sa_len)-offset)
        guard size > 0, mask || size == 4 else {return nil}
        let bytes = UnsafeRawBufferPointer(start:UnsafeRawPointer(ptr).advanced(by:offset),count:size)
        return bytes.reduce(UInt32(0)) { $0 << 8 | UInt32($1) } << (8*(4-size))
    }
    static func privateIP(_ ip:UInt32) -> Bool {
        Printer.local([24,16,8,0].map{String((ip >> $0) & 255)}.joined(separator:"."))
    }
    var validMask:Bool {
        let prefix = mask.nonzeroBitCount
        return (8...30).contains(prefix) && mask == (UInt32.max << (32-prefix))
    }
    func unicast(_ ip:UInt32) -> Bool {
        let host = ip & ~mask
        return host != 0 && host != ~mask && Self.privateIP(ip)
    }
    var usable:Bool { validMask && unicast(addr) }
    static func rows(_ interfaces:[NWInterface]) -> Set<Subnet> {
        var first:UnsafeMutablePointer<ifaddrs>?
        guard getifaddrs(&first)==0,let first else {return []}
        defer {freeifaddrs(first)}
        var result = Set<Subnet>()
        for ptr in sequence(first:first,next:{$0.pointee.ifa_next}) {
            let row=ptr.pointee
            guard row.ifa_flags & UInt32(IFF_UP) != 0,
                  row.ifa_flags & UInt32(IFF_LOOPBACK | IFF_POINTOPOINT) == 0,
                  let name=row.ifa_name,
                  let interface=interfaces.first(where:{$0.type == .wifi && $0.name == String(cString:name)}),
                  let address=word(row.ifa_addr,mask:false) else {continue}
            result.insert(Subnet(addr:address,mask:word(row.ifa_netmask,mask:true) ?? 0,index:interface.index))
        }
        return result
    }
    static func current(_ interface:NWInterface) -> Subnet? {
        let matches=rows([interface]).filter(\.usable)
        return matches.count == 1 ? matches.first : nil
    }
    func contains(_ endpoint:NWEndpoint)->Bool {
        guard usable,case .hostPort(.ipv4(let address),_) = endpoint else {return false}
        let ip = address.rawValue.reduce(UInt32(0)) { $0 << 8 | UInt32($1) }
        return ip != addr && (ip & mask) == (addr & mask) && unicast(ip)
    }
}

#if DEBUG
@MainActor private final class DemoSender:ObservableObject {
    @Published var message = ""
    @Published var seconds = 0
    @Published var code = ""
    @Published var display = ""
    @Published var running = false
    @Published var canConfirm = false
    @Published var choices = [SimulationStep.Choice]()
    private var monitor:NWPathMonitor?
    private var listener:NWListener?
    private var socket:NWConnection?
    private var peer:FixturePeer?
    private var timer:Task<Void,Never>?
    private var subnet:Subnet?
    private var interface:NWInterface?
    private var started = ContinuousClock.now, connected = ContinuousClock.now
    private var sid = [UInt8]()
    private var failures = 0
    private var sent = false
    private var valid:Bool {
        running && Channel.seconds(started)<120 && (socket == nil || !display.isEmpty || Channel.seconds(connected)<10)
    }
    func begin() {
        stop("")
        running = true; failures = 0; seconds = 120; started = .now
        message = "检查公司 Wi-Fi…"
        let m = NWPathMonitor()
        monitor = m
        m.pathUpdateHandler = { [weak self,weak m] path in
            DispatchQueue.main.async {
                guard let self, let m, self.monitor === m else {return}
                let wifi = path.availableInterfaces.filter{$0.type == .wifi}
                guard path.status == .satisfied, path.usesInterfaceType(.wifi), !path.usesInterfaceType(.other),
                      wifi.count == 1, let net = Subnet.current(wifi[0]) else {
                    self.stop("请使用公司 Wi-Fi，并检查本地网络权限。"); return
                }
                if self.subnet != nil { self.stop("网络发生变化，请重新配对"); return }
                self.subnet = net; self.interface = wifi[0]
                self.listen(wifi[0])
            }
        }
        m.start(queue:.main)
        timer = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for:.milliseconds(250))
                guard !Task.isCancelled, let self else {return}
                let left = 120-Int(Channel.seconds(self.started))
                if left <= 0 { self.stop("验证码已过期"); return }
                if left != self.seconds { self.seconds = left }
                if !self.valid { self.failure() }
            }
        }
    }
    private func listen(_ wifi:NWInterface) {
        let params = NWParameters.tcp
        params.requiredInterface = wifi
        params.preferNoProxies = true
        (params.defaultProtocolStack.internetProtocol as? NWProtocolIP.Options)?.version = .v4
        guard let l = try? NWListener(using:params,on:.any) else { stop("无法开始模拟配对"); return }
        listener = l
        sid = (0..<16).map{_ in UInt8.random(in:0...255)}
        let hint = String(format:"%04d",Int.random(in:0..<10000))
        let pin = String(format:"%08d",Int.random(in:0..<100000000))
        code = hint+"-"+pin.prefix(4)+"-"+pin.suffix(4)
        let txt = NWTXTRecord(["v":"1","sid":sid.map{String(format:"%02x",$0)}.joined(),"hint":hint])
        l.service = NWListener.Service(name:UUID().uuidString,type:"_bwpair._tcp",domain:"local.",txtRecord:txt)
        l.stateUpdateHandler = { [weak self,weak l] state in
            MainActor.assumeIsolated {
                guard let self, let l, self.listener === l else {return}
                switch state {
                case .ready: self.message = "在电脑模拟接收端输入一次性验证码"
                case .failed,.waiting: self.stop("配对不可用，请检查 Wi-Fi 和本地网络权限")
                default: break
                }
            }
        }
        l.newConnectionHandler = { [weak self,weak l] connection in
            MainActor.assumeIsolated {
                guard let self, let l, self.listener === l, self.valid, self.socket == nil,
                      self.subnet?.contains(connection.endpoint) == true else {connection.cancel();return}
                self.accept(connection)
            }
        }
        l.start(queue:.main)
    }
    private func accept(_ c:NWConnection) {
        socket=c; connected = .now
        message="正在验证电脑…"
        c.stateUpdateHandler = { [weak self,weak c] state in
            MainActor.assumeIsolated {
                guard let self,let c,self.socket === c else {return}
                switch state {
                case .ready:
                    guard self.onNetwork(c), let instance = FixturePeer(sid:self.sid,digits:Array(self.code.filter(\.isNumber).utf8)) else {
                        self.failure();return
                    }
                    self.peer = instance
                    self.receive(c)
                case .failed,.waiting,.cancelled: self.failure()
                default:break
                }
            }
        }
        c.start(queue:.main)
    }
    private func onNetwork(_ c:NWConnection)->Bool {
        guard let interface, let subnet, valid, c.currentPath?.usesInterfaceType(.wifi) == true else {return false}
        return Subnet.current(interface)==subnet && subnet.contains(c.endpoint)
    }
    private func receive(_ c:NWConnection) {
        c.receive(minimumIncompleteLength:1,maximumLength:16384) { [weak self,weak c] data,_,done,error in
            MainActor.assumeIsolated {
                guard let self, let c, self.socket === c else {return}
                guard let data,!data.isEmpty,error == nil else {self.failure();return}
                self.process(c,data)
            }
        }
    }
    func confirm() {
        guard canConfirm,let socket else {return}
        canConfirm = false; sent = true
        process(socket,nil)
    }
    private func process(_ c:NWConnection,_ data:Data?) {
        guard onNetwork(c), let peer else {failure();return}
        peer.step(data) { [weak self,weak c] result in
            guard let self, let c,self.socket === c else {return}
            guard let result,self.onNetwork(c) else {self.failure();return}
            if result.seq >= 5 && self.display.isEmpty {
                self.listener?.cancel();self.listener=nil;self.code=""
                self.display=result.display
                self.message="请核对两端字符，等待电脑选择模拟设备。"
            }
            if result.seq == 6 && !self.sent {
                self.choices=result.choices;self.canConfirm=true
                self.message="请确认电脑请求的模拟操作"
            }
            if result.seq == 7 { self.message="已发送模拟数据，等待回执" }
            if result.seq == 8 {
                self.sent=false;self.stop("电脑已确认接收模拟数据，真实设备未传输。");return
            }
            if !result.wire.isEmpty {
                c.send(content:result.wire,completion:.contentProcessed { [weak self,weak c] e in
                    MainActor.assumeIsolated {
                        guard let self,let c,self.socket === c,e != nil else {return}
                        self.failure()
                    }
                })
            }
            if data != nil { self.receive(c) }
        }
    }
    private func failure() {
        failures += 1
        let c=socket;socket=nil;c?.forceCancel();peer=nil
        if !display.isEmpty || failures>=3 {stop("配对中断，请重新开始");return}
        message="验证未完成，请在电脑重试（\(failures)/3）"
    }
    func stop(_ reason:String="已取消模拟配对") {
        timer?.cancel();timer=nil;monitor?.cancel();monitor=nil
        listener?.cancel();listener=nil
        let c=socket;socket=nil;c?.forceCancel();peer=nil
        subnet=nil;interface=nil;sid=[];code="";display="";choices=[]
        running=false;canConfirm=false
        message=sent ? "结果未确认，请在电脑核对" : reason
        sent=false
    }
}

#endif
