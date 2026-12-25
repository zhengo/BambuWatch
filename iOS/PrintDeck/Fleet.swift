import SwiftUI

struct Machine: Identifiable {
    let id: UUID
    var name: String
    var model = "H2D Pro"
    var link = LinkState.connecting
    var data = Reading()
    var status: String { link == .live ? data.title : link.rawValue }
    var warning: String? { link == .live ? data.issue : link.hint }
    var tint: Color { warning != nil ? .orange : link == .live ? .teal : .secondary }
    var illustration: String { warning != nil ? "PrintOrange" : link == .live ? "PrintGreen" : "PrintGray" }
    var progress: String { data.percent.map{"\($0)%"} ?? "—" }
    var note: String {
        guard link == .live else { return data.updated == nil ? "暂无读数" : "上次读数" }
        guard data.title == "打印中", data.issue == nil else { return "剩余时间未知" }
        return data.minutes.map{"剩余 \($0) 分钟"} ?? "剩余时间未知"
    }
    var updated: String { data.updated?.formatted(date:.omitted,time:.standard) ?? "尚未更新" }
}

@MainActor final class Fleet: ObservableObject {
    @Published var machines = [Machine]()
    @Published var problem: String?
    @Published var frame: CGImage?
    @Published var message = ""
    @Published var viewing: UUID?
    @Published var remaining = 0
    private(set) var pairingRevision = UUID()
    private var list = [Printer]() { didSet { pairingRevision = UUID() } }
    private(set) var lastAdded = Set<UUID>()
    private var streams = [UUID:Reports]()
    private var retries = [UUID:Task<Void,Never>]()
    private var delays = [UUID:Int]()
    let wall = VideoWall()
    private var camera: Camera?
    private var timer: Task<Void,Never>?
    private var start: ContinuousClock.Instant?
    private var active = false
    func printer(_ id: UUID) -> Printer? { list.first{$0.id == id} }
    func activate(_ value: Bool) {
        if !value {
            active = false
            stopVideo("已离开应用，画面已关闭")
            for p in list { disconnect(p.id) }
            list = []
            for i in machines.indices { machines[i].link = .suspended }
            return
        }
        guard !active else { return }
        do {
            list = try Vault.read()
            active = true; problem = nil
            machines = list.map { Machine(id:$0.id,name:$0.name,model:$0.model ?? "H2D Pro") }
            for p in list { connect(p) }
        } catch { problem = error.localizedDescription }
    }
    func discardDisplay() {
        machines.removeAll()
        viewing=nil
        lastAdded.removeAll()
    }
    func forgetAll() throws {
        guard active else {throw Problem("请解锁后重试")}
        try Vault.erase()
        activate(false)
        discardDisplay()
        activate(true)
    }
    func matchedName(_ serial:String) -> String? { list.first{$0.serial == serial}?.name }
    func importConfirmed(_ transfer:Transfer) throws {
        guard active else { throw Problem("请解锁后重试") }
        let next = try transfer.merged(with:list)
        try transfer.verify()
        let changed = next.filter { printer($0.id) != $0 }
        guard !changed.isEmpty else { return }
        try Vault.write(next)
        lastAdded = Set(changed.filter { printer($0.id) == nil }.map(\.id))
        list = next
        for p in changed {
            disconnect(p.id)
            let m = Machine(id:p.id,name:p.name,model:p.model ?? "H2D Pro")
            if let i = machines.firstIndex(where:{$0.id == p.id}) { machines[i] = m }
            else { machines.append(m) }
            connect(p)
        }
    }
    func save(_ values: [Printer], deleting: UUID? = nil) throws {
        guard active else { throw Problem("请解锁并重新打开应用") }
        var next = list.filter{$0.id != deleting}
        for value in values {
            let item = try value.resolvingCode(from:printer(value.id)).validated(in:next)
            if let i = next.firstIndex(where:{$0.id == item.id}) { next[i] = item }
            else { next.append(item) }
        }
        try Vault.write(next)
        lastAdded = Set(next.filter { printer($0.id) == nil }.map(\.id))
        list = next
        if let deleting { disconnect(deleting); machines.removeAll{$0.id == deleting} }
        for p in next where values.contains(where:{$0.id == p.id}) {
            disconnect(p.id)
            let m = Machine(id:p.id,name:p.name,model:p.model ?? "H2D Pro")
            if let i = machines.firstIndex(where:{$0.id == p.id}) { machines[i] = m }
            else { machines.append(m) }
            connect(p)
        }
    }
    func disconnect(_ id: UUID) {
        retries.removeValue(forKey:id)?.cancel()
        streams.removeValue(forKey:id)?.stop()
        delays[id] = nil
    }
    func reconnect(_ id: UUID) {
        if let p = printer(id) { disconnect(id); connect(p) }
    }
    private func connect(_ p: Printer) {
        guard active, let i = machines.firstIndex(where:{$0.id == p.id}) else { return }
        let stream = Reports(p)
        streams[p.id] = stream
        machines[i].link = .connecting
        machines[i].data.minutes = nil
        let id = p.id
        stream.notify = { [weak self,weak stream] state,reading in
            DispatchQueue.main.async {
                guard let self, let stream, self.streams[id] === stream,
                      let index = self.machines.firstIndex(where:{$0.id == id}) else { return }
                if let event=DiagnosticEvent.link(state,video:false) {Diagnostics.record(event)}
                self.machines[index].link = state
                if state != .live { self.machines[index].data.minutes = nil }
                if state == .waiting { self.machines[index].data = Reading() }
                if let reading { self.machines[index].data = reading; self.delays[id] = nil }
            }
        }
        stream.failed = { [weak self,weak stream] state in
            DispatchQueue.main.async {
                guard let self, let stream, self.streams[id] === stream,
                      let index = self.machines.firstIndex(where:{$0.id == id}) else { return }
                if let event=DiagnosticEvent.link(state,video:false) {Diagnostics.record(event)}
                self.machines[index].link = state
                if state != .live { self.machines[index].data.minutes = nil }
                self.streams[id] = nil
                guard ![.trust,.auth,.denied].contains(state) else { return }
                let delay = min(60,(self.delays[id] ?? 1)*2)
                self.delays[id] = delay
                self.retries[id] = Task { [weak self] in
                    try? await Task.sleep(for:.seconds(delay))
                    guard !Task.isCancelled, let p = self?.printer(id) else { return }
                    self?.connect(p)
                }
            }
        }
        stream.open(port:8883)
    }
    func watchAll() {
        guard active, !list.isEmpty, !wall.running else {return}
        stopVideo()
        viewing=nil
        wall.start(list)
    }
    func retryTile(_ id:UUID) {
        guard active, let p=printer(id) else {return}
        wall.retry(p)
    }
    func stopVideo(_ reason: String = "画面已关闭") {
        timer?.cancel(); timer = nil
        wall.stop()
        camera?.stop(); camera = nil
        frame = nil; start = nil; remaining = 0; message = reason
    }
    func watch(_ id: UUID) {
        guard active, let p = printer(id) else { return }
        let origin = start ?? .now
        stopVideo("正在连接相机…")
        viewing = id
        start = origin
        remaining = max(0,120-Int(Channel.seconds(origin)))
        guard remaining > 0 else { return stopVideo("本次查看已满 2 分钟") }
        let c = Camera(p)
        camera = c
        c.decoder.output = { [weak c,weak self] image in
            guard let c else { return }
            c.lastFrame = c.age
            DispatchQueue.main.async {
                guard let self, self.camera === c, Channel.seconds(origin) < 120 else { return }
                self.frame = image
            }
        }
        c.failed = { [weak self,weak c] state in
            DispatchQueue.main.async {
                guard let self, let c, self.camera === c else { return }
                if let event=DiagnosticEvent.link(state,video:true) {Diagnostics.record(event)}
                self.stopVideo(state == .malformed ? "视频格式或解码异常" :
                    state == .offline ? "视频连接中断，请检查局域网实况权限" : state.hint ?? "已关闭")
            }
        }
        timer = Task { [weak self] in
            while !Task.isCancelled {
                let left = max(0,120-Int(Channel.seconds(origin)))
                if left == 0 { self?.stopVideo("本次查看已满 2 分钟"); return }
                if self?.remaining != left { self?.remaining = left }
                try? await Task.sleep(for:.milliseconds(200))
            }
        }
        c.open(port:322)
    }
}

struct PreviewItem: Identifiable, Equatable {
    let id: UUID
    let name: String
    let model: String
    let suffix: String
}
extension Fleet {
    // The share view holds only IDs and redacted labels until both users agree.
    func encodeSelection(_ ids:[UUID], revision:UUID, local:(String)->Bool) throws -> Data {
        guard active, pairingRevision == revision, (1...16).contains(ids.count),
              Set(ids).count == ids.count else {throw LiveBatch.Failure.invalid}
        let selected = list.filter { ids.contains($0.id) }
        guard selected.map(\.id) == ids, selected.allSatisfy({local($0.address)}) else {
            throw LiveBatch.Failure.invalid
        }
        return try JSONEncoder().encode(selected.map {
            LiveEntry(name:$0.name,model:$0.model ?? "H2D Pro",sn:$0.serial,ip:$0.address,code:$0.code)
        })
    }
    var previewItems: [PreviewItem] {
        list.map { PreviewItem(id:$0.id,name:$0.name,model:$0.model ?? "H2D Pro",suffix:String($0.serial.suffix(4))) }
    }
}

struct LiveEntry: Codable {
    let name, model, sn, ip, code: String
}

struct LiveBatch {
    enum Failure: Error { case conflict, invalid }
    let original: [Printer]
    let additions: [Printer]

    // The TLS parser has already checked the exact PD3 schema and source order.
    init(_ entries: [LiveEntry], saved: [Printer], local: (String)->Bool) throws {
        guard (1...16).contains(entries.count) else { throw Failure.invalid }
        var seen = [Printer]()
        for row in entries {
            guard local(row.ip), !row.sn.hasPrefix("SIMULATED"), row.sn == row.sn.uppercased(),
                  !row.model.isEmpty, row.model.count <= 64 else { throw Failure.invalid }
            let p = Printer(name:row.name,address:row.ip,serial:row.sn,code:row.code,model:row.model)
            guard try p.validated(in:[]) == p else { throw Failure.invalid }
            guard !seen.contains(where:{$0.serial == p.serial || $0.address == p.address}),
                  !saved.contains(where:{$0.address == p.address && $0.serial != p.serial})
            else { throw Failure.conflict }
            seen.append(p)
        }
        original = saved
        additions = seen.filter { p in !saved.contains(where:{$0.serial == p.serial}) }
    }
    func persist(using write: ([Printer]) throws -> Void) throws {
        if !additions.isEmpty { try write(original + additions) }
    }
    func rollback(using write: ([Printer]) throws -> Void) throws {
        if !additions.isEmpty { try write(original) }
    }
}

extension Fleet {
    func prepare(_ rows:[LiveEntry], local:(String)->Bool) throws -> LiveBatch {
        guard active else {throw LiveBatch.Failure.invalid}
        let batch = try LiveBatch(rows,saved:list,local:local)
        try batch.persist(using:Vault.write)
        return batch
    }
    func complete(_ batch:LiveBatch) {
        guard active, list == batch.original, !batch.additions.isEmpty else {return}
        lastAdded = Set(batch.additions.map(\.id))
        list += batch.additions
        for p in batch.additions {
            machines.append(Machine(id:p.id,name:p.name,model:p.model ?? "H2D Pro"))
            connect(p)
        }
    }
}
