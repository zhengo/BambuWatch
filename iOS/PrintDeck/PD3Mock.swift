import SwiftUI
import Network

private struct PD3Step: Decodable {
    let stage:String
    let display:String
    let count:Int
    let added:Int
    let ids:[Int]
    let wire:Data
}

// Import and export use separate, direction-checked QR initializers.
private final class PD3Session {
    private let ptr:UnsafeMutableRawPointer
    private let queue = DispatchQueue(label:"pd3.live.client")
    let target:NWEndpoint
    let expires:ContinuousClock.Instant
    init?(_ qr:String, sending:Int = 0) {
        guard qr.utf8.count <= 4096, qr.hasPrefix("PD3:") else {return nil}
        var bytes = [UInt8](repeating:0,count:7)
        guard (0...16).contains(sending) else {return nil}
        let handle = sending == 0
            ? pd3_live_new(Array(qr.utf8),qr.utf8.count,&bytes)
            : pd3_send_new(Array(qr.utf8),qr.utf8.count,UInt16(sending),&bytes)
        guard let p=handle else {return nil}
        guard let ip = IPv4Address(Data(bytes.prefix(4))),
              let port = NWEndpoint.Port(rawValue:UInt16(bytes[4])<<8 | UInt16(bytes[5])), bytes[6]>0
        else { pd3_drop(p); return nil }
        ptr = p
        target = .hostPort(host:.ipv4(ip),port:port)
        expires = .now.advanced(by:.seconds(Int(bytes[6])))
    }
    func advance(_ data:Data, reply:@escaping @MainActor (PD3Step?)->Void) {
        queue.async {
            var out = [UInt8](repeating:0,count:65536)
            let length = data.withUnsafeBytes {
                pd3_step(self.ptr,$0.bindMemory(to:UInt8.self).baseAddress,data.count,&out,65536)
            }
            let outcome = length == 0 ? nil : try? JSONDecoder().decode(PD3Step.self,from:Data(out.prefix(length)))
            DispatchQueue.main.async { reply(outcome) }
        }
    }
    func seal(_ data:Data) -> Data? {
        queue.sync {
            var encrypted = [UInt8](repeating:0,count:65536)
            let length = data.withUnsafeBytes {
                pd3_send_selected(ptr,$0.bindMemory(to:UInt8.self).baseAddress,data.count,&encrypted,65536)
            }
            return length > 0 ? Data(encrypted.prefix(length)) : nil
        }
    }
    func take() -> [LiveEntry]? {
        queue.sync {
            var bytes = Data(count:65536)
            defer { bytes.resetBytes(in:0..<bytes.count) }
            let n = bytes.withUnsafeMutableBytes {
                pd3_live_take(ptr,$0.bindMemory(to:UInt8.self).baseAddress,65536)
            }
            guard n > 0 else {return nil}
            return try? JSONDecoder().decode([LiveEntry].self,from:bytes.prefix(n))
        }
    }
    func receipt(_ added:Int32) -> Data? {
        queue.sync {
            var out = [UInt8](repeating:0,count:8192)
            let n = pd3_live_finish(ptr,added,&out,8192)
            return n > 0 ? Data(out.prefix(n)) : nil
        }
    }
    deinit { pd3_drop(ptr) }
}

// Inspect only the current OS path and interface table. No test connections.
enum PairingPath:Equatable {
    case waiting, denied, tunnel, missingIPv4, nonPrivate, invalidMask, ambiguous
    case outside, invalidHost, selected(Subnet)

    var failureEvent:DiagnosticEvent {
        switch self {
        case .waiting:return .wifi
        case .denied:return .permission
        case .tunnel:return .tunnel
        case .missingIPv4:return .ipv4
        case .nonPrivate:return .privateIP
        case .invalidMask:return .mask
        case .ambiguous:return .ambiguous
        case .outside:return .outside
        case .invalidHost:return .host
        case .selected:return .unknown
        }
    }
    var explanation:String { explanation(sending:false) }
    func explanation(sending:Bool) -> String {
        switch self {
        case .waiting:return "Wi-Fi 路径尚未就绪。请连接公司 Wi-Fi，等待连接稳定后重新出码。"
        case .denied:return "本地网络访问受限。请在系统设置中允许竹哨访问本地网络，再重新出码。"
        case .tunnel:return sending ? "电脑连接使用了隧道或其他非 Wi-Fi 路径，无法发送。请确认公司网络允许直连。" : "通往电脑的连接使用了 VPN 或其他非 Wi-Fi 路径，无法确认直连。请改用离线加密码。"
        case .missingIPv4:return "Wi-Fi 尚未获得 IPv4 地址。请等待网络分配地址后重试。"
        case .nonPrivate:return "Wi-Fi 没有可用的私有 IPv4 地址。请确认已连接公司 Wi-Fi。"
        case .invalidMask:return sending ? "无法确认 Wi-Fi 子网掩码，请检查网络配置。" : "无法确认 Wi-Fi 子网掩码。请检查网络配置或改扫离线加密码。"
        case .ambiguous:return sending ? "多个 Wi-Fi 地址可能通往电脑，无法确认唯一直连路径。" : "多个 Wi-Fi 地址可能通往电脑，无法确认唯一直连路径。请改扫离线加密码。"
        case .outside:return sending ? "电脑不在手机 Wi-Fi 子网内。请在电脑选择同网段网卡重新出码。" : "按手机的 Wi-Fi 掩码判断，电脑地址不在同一子网。请在电脑选择同网段网卡重新出码，或改扫离线加密码。"
        case .invalidHost:return "配对地址是本机、网络地址或广播地址。请在电脑检查网卡并重新出码。"
        case .selected:return ""
        }
    }

    static func evaluate(target:NWEndpoint, ready:Bool, denied:Bool, tunnel:Bool,
                         rows:Set<Subnet>) -> PairingPath {
        if denied {return .denied}
        if tunnel {return .tunnel}
        guard ready else {return .waiting}
        guard !rows.isEmpty else {return .missingIPv4}
        let local=rows.filter{Subnet.privateIP($0.addr)}
        guard !local.isEmpty else {return .nonPrivate}
        let usable=local.filter(\.usable)
        guard !usable.isEmpty else {return .invalidMask}
        guard case .hostPort(.ipv4(let address),_)=target else {return .invalidHost}
        let ip=address.rawValue.reduce(UInt32(0)){$0 << 8 | UInt32($1)}
        guard Subnet.privateIP(ip), !rows.contains(where:{$0.addr == ip}) else {return .invalidHost}
        let candidates=usable.filter{$0.contains(target)}
        guard let selected=candidates.first else {
            if usable.contains(where:{($0.addr & $0.mask) == (ip & $0.mask)}) {return .invalidHost}
            return local.contains(where:{!$0.validMask}) ? .invalidMask : .outside
        }
        guard candidates.count == 1,local.filter({$0.index == selected.index}).count == 1 else {return .ambiguous}
        return .selected(selected)
    }
}

@MainActor final class PD3Client:ObservableObject {
    @Published private(set) var stage = "识别二维码"
    @Published private(set) var busy = false
    @Published private(set) var left = 0
    @Published private(set) var message = ""
    @Published private(set) var display = ""
    @Published private(set) var canSend = false
    @Published private(set) var awaitingReceipt = false
    @Published private(set) var finishedSending = false
    private var outbound = [UUID]()
    private var revision:UUID?
    private weak var fleet:Fleet?
    private var pending:LiveBatch?
    private var session:PD3Session?
    private var monitor:NWPathMonitor?
    private var wifiPath:NWPath?
    private var verifiedTransport = false
    private var checkingSince:ContinuousClock.Instant?
    private var openedAt:ContinuousClock.Instant?
    private var socket:NWConnection?
    private var timer:Task<Void,Never>?
    private var network:Subnet?
    private var wifi:NWInterface?
    private var lastPhase:DiagnosticEvent?
    private func recordPhase(_ next:DiagnosticEvent) {
        guard next != lastPhase else {return}
        lastPhase=next
        Diagnostics.record(next)
    }
    func stop(_ reason:String, event:DiagnosticEvent = .cancel) {
        if busy { Diagnostics.record(awaitingReceipt ? .receipt : event) }
        let sending = !outbound.isEmpty
        canSend=false
        outbound=[]; revision=nil
        lastPhase=nil
        let c=socket
        socket=nil; session=nil; network=nil; wifi=nil; fleet=nil
        timer?.cancel(); timer=nil
        monitor?.cancel(); monitor=nil
        wifiPath=nil; verifiedTransport=false; checkingSince=nil; openedAt=nil
        c?.cancel()
        busy=false; display=""
        if awaitingReceipt {
            stage="发送结果未确认"
            message="未收到有效回执，电脑可能已保存。请在电脑核对，不会自动重发。"
        } else if sending && !finishedSending {
            stage="未完成发送"
            message=reason
        } else {message=reason}
        awaitingReceipt=false
        if let batch=pending {
            pending=nil
            do {try batch.rollback(using:Vault.write)}
            catch {Diagnostics.record(.rollback);message="回滚未完成，请解锁后重新打开应用核对设备。"}
        }
    }
    func start(_ text:String, fleet:Fleet) {
        begin(text,ids:[],fleet:fleet)
    }
    func beginSending(_ text:String,ids:[UUID],fleet:Fleet) {
        guard !busy else {return}
        guard (1...16).contains(ids.count), Set(ids).count==ids.count else {
            stage="无法发送"; message="请重新选择 1 至 16 台设备。";return
        }
        begin(text,ids:ids,fleet:fleet)
    }
    private func begin(_ text:String,ids:[UUID],fleet:Fleet) {
        guard !busy else {return}
        finishedSending=false
        Diagnostics.record(.pd3)
        stage="验证正式配对码"
        guard let current=PD3Session(text,sending:ids.count) else {
            Diagnostics.record(.badQR)
            if !ids.isEmpty {
                stage="接收码无效"
                message="请在电脑「从手机接收」中生成新的接收二维码。导入码、已用或过期的码无法发送。";return
            }
            message="二维码无效、已用或超时。请核对两端时间，在电脑重新生成正式配对码。";return
        }
        outbound=ids
        revision=fleet.pairingRevision
        self.fleet=fleet
        stage="检查 Wi-Fi 和子网"
        session=current; busy=true; message="正在确认电脑与手机处于同一公司子网…"
        #if SCAN_TEST
        return // Simulator regression stops before creating a monitor or socket.
        #else
        checkingSince = .now
        timer=Task { [weak self,weak current] in
            while !Task.isCancelled {
                guard let self,let current,self.session === current else {return}
                let d=ContinuousClock.now.duration(to:current.expires)
                guard d > .zero else {self.stop("本次配对已过期",event:.expired);return}
                if self.socket == nil {
                    self.checkPath()
                    guard self.session === current else {return}
                }
                if self.display.isEmpty, let openedAt=self.openedAt, openedAt.duration(to:.now) >= .seconds(15) {
                    self.stop("未能及时与电脑建立安全连接。请检查电脑配对窗口，或向管理员确认 VPN 与公司网络是否允许局域网直连。",event:.timeout);return
                }
                self.left=Int(d.components.seconds)+(d.components.attoseconds>0 ? 1:0)
                do {try await Task.sleep(for:.milliseconds(250))} catch {return}
            }
        }
        // The Wi-Fi monitor supplies candidate interfaces only. Neither it nor
        // the default Internet route describes the connection to the QR host.
        let scoped=NWPathMonitor(requiredInterfaceType:.wifi)
        monitor=scoped
        scoped.pathUpdateHandler={ [weak self,weak scoped] path in
            MainActor.assumeIsolated {
                guard let self,let scoped,self.monitor === scoped else {return}
                self.wifiPath=path
                self.checkPath()
            }
        }
        scoped.start(queue:.main)
        #endif
    }
    private func checkPath() {
        guard let current=session, let checkingSince else {return}
        let interfaces=wifiPath?.availableInterfaces.filter{$0.type == .wifi} ?? []
        let ready = !interfaces.isEmpty
        let result=PairingPath.evaluate(target:current.target,ready:ready,
            denied:wifiPath?.status == .unsatisfied && wifiPath?.unsatisfiedReason == .localNetworkDenied,
            tunnel:false, rows:ready ? Subnet.rows(interfaces) : [])
        if case .selected(let net)=result, let selected=interfaces.first(where:{$0.index==net.index}) {
            if let network {
                if net != network || selected.name != wifi?.name {stop("Wi-Fi 路径发生变化，请重新出码。",event:.changed)}
                return // repeated unchanged path notification
            }
            network=net; wifi=selected; openedAt = .now
            open(current)
            return
        }
        // Only wait for initial address assignment. Never reconnect or migrate.
        if network != nil || result == .denied ||
            checkingSince.duration(to:.now) >= .seconds(5) {
            stop(result.explanation(sending:!outbound.isEmpty),event:result.failureEvent)
        }
    }
    private func open(_ current:PD3Session) {
        guard current.expires > .now else {stop("配对码已过期",event:.expired);return}
        let params=NWParameters.tcp
        // Let the OS apply managed routes and proxy policy. Do not bind a
        // physical interface to bypass them. No app bytes until both gates pass.
        params.prohibitedInterfaceTypes = [.cellular,.wiredEthernet,.loopback]
        params.includePeerToPeer=false
        (params.defaultProtocolStack.internetProtocol as? NWProtocolIP.Options)?.version = .v4
        let c=NWConnection(to:current.target,using:params)
        recordPhase(.connect)
        stage="连接电脑"
        message="正在直连电脑。首次使用时请允许竹哨访问本地网络。"
        socket=c
        c.pathUpdateHandler={ [weak self,weak c] path in
            MainActor.assumeIsolated {
                guard let self,let c,self.socket === c,self.verifiedTransport else {return}
                if let reason=self.routeFailure(path) {self.stop(reason.message,event:reason.event)}
            }
        }
        c.stateUpdateHandler={ [weak self,weak c] state in
            MainActor.assumeIsolated {
                guard let self,let c,self.socket === c else {return}
                switch state {
                case .ready:
                    guard !self.verifiedTransport else {return}
                    self.verifyTransport(c)
                case .waiting(let error),.failed(let error):
                    if c.currentPath?.unsatisfiedReason == .localNetworkDenied {
                        self.stop(PairingPath.denied.explanation,event:.permission)
                    } else if c.currentPath?.usesInterfaceType(.other) == true {
                        self.stop(PairingPath.tunnel.explanation(sending:!self.outbound.isEmpty),event:.tunnel)
                    } else if error == .posix(.EPERM) || error == .posix(.EACCES) {
                        self.stop("系统拒绝连接。请检查竹哨的本地网络权限，或向管理员确认 VPN 和网络访问策略。",event:.policy)
                    } else {
                        self.stop("子网检查通过，但无法连接电脑。请检查配对窗口及公司网络或 VPN 是否允许局域网直连。",event:.unreachable)
                    }
                case .cancelled:self.stop("连接已取消",event:.disconnect)
                default:break
                }
            }
        }
        c.start(queue:.main)
    }
    private func routeFailure(_ path:NWPath?) -> (message:String,event:DiagnosticEvent)? {
        let unclear="无法确认手机经唯一的 Wi-Fi 接口直连这台电脑，已停止配对。"
        guard let path else {return (unclear,.unknown)}
        if path.status == .unsatisfied && path.unsatisfiedReason == .localNetworkDenied {
            return (PairingPath.denied.explanation,.permission)
        }
        if path.usesInterfaceType(.other) {return (PairingPath.tunnel.explanation(sending:!outbound.isEmpty),.tunnel)}
        if path.usesInterfaceType(.cellular) {return ("配对不能使用蜂窝网络。请确认公司 Wi-Fi 可以直连电脑。",.cell)}
        guard let wifi,let network,let session,session.expires > .now,
              path.status == .satisfied,path.usesInterfaceType(.wifi),
              !path.usesInterfaceType(.wiredEthernet), !path.usesInterfaceType(.loopback),
              path.availableInterfaces.contains(where:{
                  $0.type == .wifi && $0.index == network.index && $0.name == wifi.name
              }),
              Subnet.current(wifi) == network,network.contains(session.target),
              case .hostPort(.ipv4(let remote),let port) = path.remoteEndpoint,
              case .hostPort(.ipv4(let expected),let expectedPort) = session.target,
              remote.rawValue == expected.rawValue,port == expectedPort,
              case .hostPort(.ipv4(let local),_) = path.localEndpoint,
              local.rawValue.reduce(UInt32(0),{ $0 << 8 | UInt32($1) }) == network.addr
        else {return (unclear,.unknown)}
        return nil
    }

    private func verifyTransport(_ c:NWConnection) {
        stage="核验电脑连接"
        message="正在确认本次连接使用局域网 Wi-Fi 直连…"
        if let reason=routeFailure(c.currentPath) {stop(reason.message,event:reason.event);return}
        c.requestEstablishmentReport(queue:.main) { [weak self,weak c] report in
            MainActor.assumeIsolated {
                guard let self,let c,self.socket === c,!self.verifiedTransport else {return}
                guard let report else {self.stop("无法确认连接是否使用代理，配对已停止。",event:.unknown);return}
                guard !report.usedProxy,report.proxyEndpoint == nil else {
                    self.stop("本次连接经过代理，已停止配对。",event:.proxy);return
                }
                if let reason=self.routeFailure(c.currentPath) {self.stop(reason.message,event:reason.event);return}
                self.verifiedTransport=true
                self.recordPhase(.tls)
                self.stage="安全握手"
                self.message="正在核验电脑的临时证书…"
                self.step(c,Data())
            }
        }
    }

    private func direct(_ c:NWConnection)->Bool {
        guard verifiedTransport,socket === c else {return false}
        if let reason=routeFailure(c.currentPath) {stop(reason.message,event:reason.event);return false}
        return true
    }
    private func step(_ c:NWConnection,_ data:Data) {
        guard direct(c),let session else {return}
        session.advance(data) { [weak self,weak c] result in
            guard let self,let c,self.socket === c else {return}
            guard self.direct(c) else {return}
            guard let result else {self.stop("会话校验失败或过期",event:self.lastPhase == .tls ? .tlsFail : .invalid);return}
            self.display=result.display
            switch result.stage {
            case "request":
                if self.outbound.isEmpty {
                    self.recordPhase(.request); self.stage="发送配对请求"; self.message="正在等待电脑回应…"
                } else {
                    self.recordPhase(.sendRequest)
                    self.stage="等待电脑就绪"
                    self.message="尚未发送设备资料。若旧版电脑弹出请求，请点「允许接收」。"
                }
            case "accepted":
                guard !self.awaitingReceipt, !self.outbound.isEmpty, self.outbound.count == result.count,
                      self.fleet?.pairingRevision == self.revision, result.display.count == 8 else {
                    self.stop("选择已失效，请重新选择设备并扫码。",event:.invalid);return
                }
                self.recordPhase(.grant)
                self.stage="电脑已就绪"
                self.message="点「确认发送」后，将把下列设备资料和访问码加密发送到这台电脑。"
                self.canSend=true
            case "received":
                guard self.awaitingReceipt, result.count == self.outbound.count,
                      (0...result.count).contains(result.added) else {
                    self.stop("无法核实电脑回执。",event:.invalid);return
                }
                self.awaitingReceipt=false
                self.finishedSending=true
                self.stage="发送完成"
                self.stop("电脑已确认，新增 \(result.added) 台，跳过 \(result.count-result.added) 台。",event:.delivered)
                return
            case "saveFailed":
                self.awaitingReceipt=false
                self.stop("电脑保存失败，请检查桌面端后重新出码。",event:.saveFail);return
            case "conflict" where !self.outbound.isEmpty, "invalid" where !self.outbound.isEmpty:
                self.awaitingReceipt=false
                self.stop(result.stage=="conflict" ? "电脑上的设备记录有冲突，请核对后再试。" : "电脑拒绝了这批资料，请检查设备信息。",event:result.stage=="conflict" ? .conflict : .invalid)
                return
            case "pending": self.recordPhase(.pending); self.stage="等待电脑允许"; self.message="等待电脑允许导入 \(result.count) 台设备，请核对字符。"
            case "approved":
                guard self.outbound.isEmpty else {self.stop("配对方向错误",event:.invalid);return}
                self.recordPhase(.grant)
                self.stage="保存配对记录"
                self.save(c,count:result.count)
                return
            case "cancelled":self.stop("电脑已取消",event:.closed);return
            case "expired":self.stop("配对码已过期",event:.expired);return
            default:break
            }
            if result.wire.isEmpty { self.next(c,result);return }
            c.send(content:result.wire,completion:.contentProcessed { [weak self,weak c] error in
                MainActor.assumeIsolated {
                    guard let self,let c,self.socket === c else {return}
                    if error != nil {self.stop("连接中断",event:.disconnect);return}
                    self.next(c,result)
                }
            })
        }
    }
    // The accept step already has one receive pending for cancellation or result.
    // Never start another receive here, including after a failed send.
    func confirmSending() {
        guard canSend,busy,!awaitingReceipt,!outbound.isEmpty,
              let c=socket,direct(c),let session,let network,let fleet,let revision else {return}
        canSend=false
        do {
            var data = try fleet.encodeSelection(outbound,revision:revision) { ip in
                guard let addr=IPv4Address(ip) else {return false}
                return network.contains(.hostPort(host:.ipv4(addr),port:8883))
            }
            defer {data.resetBytes(in:0..<data.count)}
            guard let wire=session.seal(data),direct(c) else {
                if busy {stop("授权已失效或设备资料不符合要求，未发送。",event:.invalid)}
                return
            }
            awaitingReceipt=true
            recordPhase(.sent)
            stage="等待电脑保存"
            message="已提交加密资料，正在等待电脑回执。请保持应用打开。"
            c.send(content:wire,completion:.contentProcessed { [weak self,weak c] error in
                MainActor.assumeIsolated {
                    guard let self,let c,self.socket === c,error != nil else {return}
                    self.stop("连接中断",event:.disconnect)
                }
            })
        } catch {
            stop("设备已变化或不在同一子网，未发送。请重新选择。",event:.invalid)
        }
    }
    private func save(_ c:NWConnection,count:Int) {
        guard direct(c) else {return}
        guard let session,let network,let fleet,
              let rows=session.take(),rows.count == count else {stop("本次导入已中止",event:.invalid);return}
        recordPhase(.save)
        var outcome=DiagnosticEvent.saveFail
        var added:Int32 = -1
        var reason="保存失败，请检查钥匙串权限"
        do {
            let batch = try fleet.prepare(rows) { ip in
                guard let addr=IPv4Address(ip) else {return false}
                return network.contains(.hostPort(host:.ipv4(addr),port:8883))
            }
            pending=batch
            added=Int32(batch.additions.count)
            outcome = .done
            reason="导入完成，新增 \(added) 台，跳过 \(count-Int(added)) 台。"
        } catch LiveBatch.Failure.conflict {
            added = -2
            outcome = .conflict
            reason="序列号重复或地址冲突，原记录未变"
        } catch LiveBatch.Failure.invalid {
            outcome = .invalid
            reason="设备资料无效或打印机与手机不在同一子网，本批未保存。"
        } catch {}
        guard direct(c) else {return}
        guard let wire=session.receipt(added) else {stop("会话已失效，未完成导入",event:.expired);return}
        let notice=reason, finalEvent=outcome
        c.send(content:wire,completion:.contentProcessed { [weak self,weak c] error in
            MainActor.assumeIsolated {
                guard let self,let c,self.socket === c else {return}
                guard error == nil else {self.stop("回执发送失败，请重新扫码",event:.receipt);return}
                if let batch=self.pending {
                    self.pending=nil
                    self.fleet?.complete(batch)
                    self.stage="导入完成"
                }
                self.stop(notice,event:finalEvent)
            }
        })
    }
    private func next(_ c:NWConnection,_ result:PD3Step) {
        switch result.stage {
        case "invalid","conflict":stop("记录无效或冲突，原记录未变",event:result.stage == "conflict" ? .conflict : .invalid)
        default:
            c.receive(minimumIncompleteLength:1,maximumLength:16384) { [weak self,weak c] bytes,_,_,error in
                MainActor.assumeIsolated {
                    guard let self,let c,self.socket === c else {return}
                    guard let bytes,!bytes.isEmpty,error==nil else {self.stop("电脑已断开",event:.disconnect);return}
                    self.step(c,bytes)
                }
            }
        }
    }
}
