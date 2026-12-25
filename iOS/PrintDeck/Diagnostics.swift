import SwiftUI
#if os(iOS)
import UIKit
#endif

// No string, endpoint, error or payload parameter is accepted by the recorder.
enum DiagnosticEvent: String, Codable {
    case sendRequest = "SEND.REQUEST"
    case sent = "SEND.GRANT"
    case delivered = "DONE.SEND"
    case scan = "QR.START"
    case camera = "QR.CAMERA"
    case badQR = "QR.INVALID"
    case pd1 = "QR.PD1"
    case pd2 = "QR.PD2"
    case pd3 = "QR.PD3"
    case decrypt = "QR.DECRYPT"
    case decryptFail = "QR.REJECT"
    case wifi = "NET.WIFI"
    case ipv4 = "NET.IPV4"
    case privateIP = "NET.PRIVATE"
    case mask = "NET.MASK"
    case ambiguous = "NET.AMBIGUOUS"
    case outside = "NET.SUBNET"
    case host = "NET.HOST"
    case permission = "NET.PERMISSION"
    case policy = "NET.POLICY"
    case tunnel = "NET.TUNNEL"
    case cell = "NET.CELLULAR"
    case proxy = "NET.PROXY"
    case unknown = "NET.UNVERIFIED"
    case changed = "NET.CHANGE"
    case connect = "NET.CONNECT"
    case unreachable = "NET.UNREACHABLE"
    case timeout = "NET.TIMEOUT"
    case tls = "TLS.START"
    case tlsFail = "TLS.FAIL"
    case request = "WAIT.REQUEST"
    case pending = "WAIT.APPROVAL"
    case grant = "GRANT.OK"
    case invalid = "GRANT.INVALID"
    case conflict = "SAVE.CONFLICT"
    case save = "SAVE.START"
    case saveFail = "SAVE.FAIL"
    case rollback = "SAVE.ROLLBACK"
    case receipt = "END.RECEIPT"
    case done = "DONE.IMPORT"
    case offlineDone = "DONE.PD2"
    case expired = "END.EXPIRED"
    case cancel = "END.CANCEL"
    case interrupted = "END.PAUSE"
    case disconnect = "END.DROP"
    case closed = "END.PEER"
    case stale = "STATUS.STALE"
    case statusTrust = "STATUS.TRUST"
    case statusAuth = "STATUS.AUTH"
    case statusDenied = "STATUS.PERMISSION"
    case statusWifi = "STATUS.WIFI"
    case statusFormat = "STATUS.FORMAT"
    case statusDrop = "STATUS.OFFLINE"
    case videoBusy = "VIDEO.BUSY"
    case videoTrust = "VIDEO.TRUST"
    case videoAuth = "VIDEO.AUTH"
    case videoDenied = "VIDEO.PERMISSION"
    case videoWifi = "VIDEO.WIFI"
    case videoFormat = "VIDEO.FORMAT"
    case videoDrop = "VIDEO.OFFLINE"

    var title:String {
        switch self {
        case .sendRequest: return "等待电脑接收"
        case .sent: return "等待电脑保存回执"
        case .delivered: return "电脑已确认保存"
        case .scan: return "打开扫码"
        case .camera: return "相机不可用或未授权"
        case .badQR: return "配对码无效或已过期"
        case .pd1: return "识别地址列表"
        case .pd2: return "识别离线加密码"
        case .pd3: return "识别免口令配对码"
        case .decrypt: return "离线解密成功"
        case .decryptFail: return "离线解密或时效校验失败"
        case .wifi: return "Wi-Fi未就绪"
        case .ipv4: return "未获得IPv4地址"
        case .privateIP: return "无私网地址"
        case .mask: return "子网掩码不可用"
        case .ambiguous: return "无法确定唯一接口"
        case .outside: return "电脑与手机不在同一子网"
        case .host: return "配对地址不可用"
        case .permission: return "本地网络权限受限"
        case .policy: return "系统策略拒绝连接"
        case .tunnel: return "目标连接使用隧道或其他路径"
        case .cell: return "目标连接使用蜂窝网络"
        case .proxy: return "目标连接使用代理"
        case .unknown: return "无法核实直连路径"
        case .changed: return "网络路径已改变"
        case .connect: return "子网通过，开始连接"
        case .unreachable: return "无法连接电脑"
        case .timeout: return "连接超时"
        case .tls: return "直连已核实，开始证书握手"
        case .tlsFail: return "握手或证书校验未通过"
        case .request: return "开始发送配对请求"
        case .pending: return "等待电脑允许"
        case .grant: return "收到电脑授权"
        case .invalid: return "会话或授权数据无效"
        case .conflict: return "记录冲突"
        case .save: return "开始保存"
        case .saveFail: return "保存失败"
        case .rollback: return "回滚失败"
        case .receipt: return "未完成回执确认"
        case .done: return "在线导入完成"
        case .offlineDone: return "离线导入完成"
        case .expired: return "配对超时"
        case .cancel: return "配对已取消"
        case .interrupted: return "配对被中断"
        case .disconnect: return "配对连接中断"
        case .closed: return "电脑取消配对"
        case .stale: return "打印状态过期"
        case .statusTrust: return "状态证书校验失败"
        case .statusAuth: return "状态认证失败"
        case .statusDenied: return "订阅或本地网络权限受限"
        case .statusWifi: return "状态连接等待Wi-Fi"
        case .statusFormat: return "状态报文格式异常"
        case .statusDrop: return "状态连接中断"
        case .videoBusy: return "相机忙"
        case .videoTrust: return "视频证书校验失败"
        case .videoAuth: return "视频认证失败"
        case .videoDenied: return "视频或本地网络权限受限"
        case .videoWifi: return "视频连接等待Wi-Fi"
        case .videoFormat: return "视频格式或解码异常"
        case .videoDrop: return "视频连接中断"
        }
    }

    static func link(_ state:LinkState, video:Bool) -> Self? {
        switch state {
        case .trust: return video ? .videoTrust : .statusTrust
        case .auth: return video ? .videoAuth : .statusAuth
        case .denied: return video ? .videoDenied : .statusDenied
        case .wifi: return video ? .videoWifi : .statusWifi
        case .malformed: return video ? .videoFormat : .statusFormat
        case .offline: return video ? .videoDrop : .statusDrop
        case .busy: return video ? .videoBusy : nil
        case .stale: return video ? nil : .stale
        default: return nil
        }
    }
}

#if os(iOS)
struct DiagnosticRecord: Codable {
    let time:Date
    let event:DiagnosticEvent
    let major,minor,patch,build:UInt16

    init(_ event:DiagnosticEvent) {
        time = Date()
        self.event = event
        let info=Bundle.main.infoDictionary
        let parts = ((info?["CFBundleShortVersionString"] as? String) ?? "").split(separator:".").compactMap{UInt16($0)} + [0,0,0]
        major=parts[0]; minor=parts[1]; patch=parts[2]
        build=UInt16(info?["CFBundleVersion"] as? String ?? "") ?? 0
    }
    var version:String { "竹哨 iOS \(major).\(minor).\(patch) (\(build))" }
    var stamp:String {
        time.formatted(.dateTime.year().month(.twoDigits).day().hour().minute().second().locale(Locale(identifier:"zh_CN")))
    }
    var line:String { "\(stamp) | \(version) | \(event.rawValue) | \(event.title)" }
}

@MainActor final class Diagnostics:ObservableObject {
    static let shared=Diagnostics()
    static func record(_ event:DiagnosticEvent) {
        #if !SCAN_TEST
        if shared.enabled { shared.append(event) }
        #endif
    }

    @Published var enabled=false
    @Published private(set) var entries=[DiagnosticRecord]()
    @Published private(set) var storageProblem=false
    private let limit=100
    private let folder=URL.cachesDirectory.appending(path:"PairingDiagnostics",directoryHint:.isDirectory)
    private var file:URL {folder.appending(path:"events.json")}
    private var loaded=false

    private init() {}
    func load() {
        guard !loaded else {return}
        do {
            let size=try file.resourceValues(forKeys:[.fileSizeKey]).fileSize
            guard let size, size <= 65536 else { storageProblem=true; return }
            let data=try Data(contentsOf:file)
            let prior=try JSONDecoder().decode([DiagnosticRecord].self,from:data)
            entries=Array(prior.suffix(limit))
            loaded=true
            storageProblem=false
        } catch CocoaError.fileReadNoSuchFile {
            loaded=true
        } catch {
            storageProblem=true
        }
    }

    private func append(_ event:DiagnosticEvent) {
        if !loaded {load()}
        guard loaded else {return}
        // Suppress retry storms without keeping device-specific counters.
        if event.rawValue.hasPrefix("STATUS."), entries.suffix(30).contains(where:{
            $0.event == event && abs($0.time.timeIntervalSinceNow)<60
        }) {return}
        entries.append(DiagnosticRecord(event))
        if entries.count>limit {entries.removeFirst(entries.count-limit)}
        do {
            var url=folder
            try FileManager.default.createDirectory(at:url,withIntermediateDirectories:true,
                attributes:[.protectionKey:FileProtectionType.complete])
            var values=URLResourceValues()
            values.isExcludedFromBackup=true
            try url.setResourceValues(values)
            try JSONEncoder().encode(entries).write(to:file,options:[.atomic,.completeFileProtection])
            storageProblem=false
        } catch {storageProblem=true}
    }

    func clear() -> Bool {
        do {try FileManager.default.removeItem(at:file)}
        catch CocoaError.fileNoSuchFile { }
        catch {storageProblem=true;return false}
        entries.removeAll()
        loaded=true
        storageProblem=false
        return true
    }
}

struct DiagnosticsView:View {
    @ObservedObject private var store=Diagnostics.shared
    @Environment(\.scenePhase) private var phase
    @State private var confirming=false
    @State private var notice=""
    var body:some View {
        List {
            Section {
                Label("iOS · 本机诊断",systemImage:"lock.shield")
                    .font(.headline)
                Toggle("本次运行记录诊断",isOn:$store.enabled)
                Text("默认关闭。开启后仅记录新事件，应用进程结束后自动关闭。关闭不会删除已有记录。")
                    .font(.footnote).foregroundStyle(.secondary)
                Text("仅记录竹哨版本、本地时间、操作阶段和错误类别。最多保留最近 100 条，不上传、不备份。系统可能清理缓存。")
                Text("不记录设备资料、网络地址、二维码、口令、打印内容、画面或原始错误。相同状态故障会合并。")
                    .foregroundStyle(.secondary)
                if store.storageProblem {
                    Label("本机存储异常，记录可能不完整。",systemImage:"exclamationmark.triangle")
                        .foregroundStyle(.orange)
                }
                Button("复制脱敏记录",systemImage:"doc.on.doc") {
                    let text = store.entries.map(\.line).joined(separator:"\n")
                    UIPasteboard.general.setItems([["public.utf8-plain-text":text]],
                        options:[.localOnly:true,.expirationDate:Date().addingTimeInterval(300)])
                    notice="已复制到本机剪贴板，5 分钟后过期。"
                }.disabled(store.entries.isEmpty)
                Button("清空记录",systemImage:"trash",role:.destructive){confirming=true}
                    .disabled(store.entries.isEmpty && !store.storageProblem)
                if !notice.isEmpty {Text(notice).foregroundStyle(.secondary)}
            } footer: {
                Text("只在你点复制时写入本机剪贴板。分享前请核对内容。")
            }
            Section("最近记录 · \(store.entries.count) / 100") {
                if store.entries.isEmpty {Text("暂无记录").foregroundStyle(.secondary)}
                ForEach(Array(store.entries.enumerated().reversed()),id:\.offset) { _, item in
                    VStack(alignment:.leading,spacing:5) {
                        Text(item.event.title).font(.body.weight(.medium))
                        Text(item.event.rawValue).font(.caption.monospaced()).foregroundStyle(.teal)
                        Text("\(item.stamp) · \(item.version)").font(.caption).foregroundStyle(.secondary)
                    }.padding(.vertical,3)
                }
            }
        }
        .navigationTitle("诊断记录")
        .navigationBarTitleDisplayMode(.inline)
        .confirmationDialog("清空本机诊断记录？",isPresented:$confirming,titleVisibility:.visible) {
            Button("清空记录",role:.destructive){notice=store.clear() ? "已清空诊断记录" : "清空失败，请解锁后重试"}
            Button("取消",role:.cancel){}
        } message:{Text("不会移除打印机或更改配对信息。已复制的内容仍会在原定时间过期。")}
        .onAppear{store.load()}
        .privacySensitive().opacity(phase == .active ? 1 : 0)
    }
}
#else
// Command-line tools do not create diagnostic files.
@MainActor enum Diagnostics { static func record(_ event:DiagnosticEvent) {} }
#endif
