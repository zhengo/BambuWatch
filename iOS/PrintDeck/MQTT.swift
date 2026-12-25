import Foundation

struct Reading {
    var state = ""
    private var estimate: Int?
    private var estimatedAt: ContinuousClock.Instant?
    private var taskKey = [String:String]()
    var minutes: Int? {
        get {
            guard let estimatedAt, Channel.seconds(estimatedAt) < 120 else { return nil }
            return estimate
        }
        set { estimate = newValue; estimatedAt = newValue == nil ? nil : .now }
    }
    var percent: Int?, layer: Int?, total: Int?, stage: Int?
    var temps = [Int?](repeating:nil,count:5)
    var error: UInt32 = 0
    var hms: [String] = []
    var updated: Date?
    var title: String {
        if [0x0300400C,0x0500400E].contains(error) { return "已取消" }
        return ["RUNNING":"打印中","PREPARE":"准备中","PAUSE":"已暂停","PAUSED":"已暂停",
                "SLICING":"切片中","FINISH":"已完成","FAILED":"打印失败","IDLE":"空闲",
                "CANCELLED":"已取消","CANCELED":"已取消"][state] ?? "等待状态"
    }
    static let service = ["0501040000030002":"丝杆润滑","0501040000030003":"光杆清洁润滑","0501040000030004":"导轨清洁润滑"]
    static func info(_ h: String) -> Bool {
        ["0C0003000003000B","0500040000030054","0500040000030057"].contains(h) || h.dropFirst(8).prefix(4) == "0004"
    }
    var notices: [String] {
        hms.compactMap { code in
            if let service = Self.service[code] { return "保养 · "+service }
            return Self.info(code) ? "信息 · "+code : nil
        }
    }
    var issue: String? {
        var list = [String]()
        if state == "FAILED" || title == "已暂停" { list.append(title) }
        if let stage, let reason = [5:"程序暂停",6:"耗材用尽",16:"手动暂停",17:"工具头前盖脱落",
            20:"喷嘴温控异常",21:"热床温控异常",23:"电机丢步",26:"AMS 离线",27:"风扇转速过低",
            28:"腔温异常",30:"切片预设暂停",32:"喷嘴裹料",33:"切刀异常",34:"首层异常",35:"喷嘴堵塞"][stage] {
            list.append(reason)
        }
        if error != 0 { list.append(String(format:"错误 %08X",error)) }
        list += hms.filter { Self.service[$0] == nil && !Self.info($0) }.map { "HMS "+$0 }
        return list.isEmpty ? nil : list.joined(separator:"\n")
    }
    mutating func merge(_ data: Data) -> Bool {
        typealias Map = [String:Any]
        guard let root = try? JSONSerialization.jsonObject(with:data) as? Map,
              let p = root["print"] as? Map,
              (p["command"] as? String ?? "push_status") == "push_status" || p["gcode_state"] != nil else { return false }
        func number(_ v: Any?) -> Int? {
            guard let v, CFGetTypeID(v as CFTypeRef) != CFBooleanGetTypeID(),
                  let n = Double(String(describing:v)), (-1000...4294967295).contains(n) else { return nil }
            return Int(n.rounded())
        }
        func word(_ v: Any?) -> UInt32? {
            if let n = number(v) { return UInt32(exactly:n) }
            if let s = v as? String { return UInt32(s.lowercased().replacingOccurrences(of:"0x",with:""),radix:16) }
            return nil
        }
        func unpack(_ x: Any?) -> Int? {
            guard let n = word(x), n >> 16 <= 550, n & 65535 <= 550 else { return nil }
            return Int(n & 65535)
        }
        var changed = false
        // Retain only task identifiers in memory to recognize a new job between reports.
        let incoming = ["task_id","subtask_id","gcode_file","subtask_name"].reduce(into:[String:String]()) { keys,k in
            if let v = p[k] as? String, !v.isEmpty { keys[k] = String(v.prefix(256)) }
        }
        if incoming.contains(where:{ key,v in taskKey[key].map { $0 != v } ?? false }) {
            minutes = nil; percent = nil; layer = nil; total = nil; stage = nil; error = 0
            taskKey.removeAll()
            changed = true
        }
        taskKey.merge(incoming){ _,new in new }
        if let s = (p["gcode_state"] as? String)?.uppercased(), !s.isEmpty {
            if ["RUNNING","PREPARE"].contains(s), !["RUNNING","PAUSE","PAUSED","PREPARE","SLICING"].contains(state) {
                percent = nil; minutes = nil; layer = nil; total = nil; stage = nil; error = 0
            }
            state = String(s.prefix(32)); changed = true
        }
        func update(_ key: String, _ field: inout Int?, _ range: ClosedRange<Int>) {
            if let n = number(p[key]) { field = range.contains(n) ? n : nil; changed = true }
        }
        update("mc_percent",&percent,0...100)
        if p.keys.contains("mc_remaining_time") {
            minutes = nil
            if state == "RUNNING" { update("mc_remaining_time",&minutes,0...99999) }
            changed = true
        }
        update("layer_num",&layer,0...1000000)
        update("total_layer_num",&total,1...1000000)
        update("stg_cur",&stage,0...254)
        update("bed_temper",&temps[2],-50...550)
        update("chamber_temper",&temps[3],-50...550)
        update("nozzle_temper",&temps[4],-50...550)
        let d = p["device"] as? Map
        if let tips = (d?["extruder"] as? Map)?["info"] as? [Map] {
            for tip in tips {
                if let i = number(tip["id"]), (0...1).contains(i), let t = tip["temp"] {
                    temps[i] = unpack(t); changed = true
                }
            }
        }
        if let info = (d?["ctc"] as? Map)?["info"] as? Map, let t = unpack(info["temp"]) {
            temps[3] = t; changed = true
        }
        if let n = word(p["print_error"]) { error = n; changed = true }
        if let items = p["hms"] as? [Map] {
            hms = Array(Set(items.prefix(128).compactMap { item -> String? in
                guard let a = word(item["attr"]), let b = word(item["code"]), b != 0 else { return nil }
                return String(format:"%08X%08X",a,b)
            })).sorted()
            changed = true
        }
        if title != "打印中" || issue != nil { minutes = nil }
        guard changed, !state.isEmpty || error != 0 || !hms.isEmpty || percent != nil || temps.contains(where:{$0 != nil}) else { return false }
        updated = Date()
        return true
    }
}

struct MQTT {
    var buffer = [UInt8]()
    static func field(_ value: String) -> [UInt8] {
        let n = value.utf8.count
        return [UInt8(n>>8),UInt8(n&255)] + value.utf8
    }
    static func frame(_ type: UInt8,_ body: [UInt8]) -> Data {
        var data = Data([type]), n = body.count
        repeat {
            let low = UInt8(n%128)
            n /= 128
            data.append(n == 0 ? low : low | 128)
        } while n > 0
        data.append(contentsOf:body)
        return data
    }
    static func login(_ p: Printer) -> Data {
        var b: [UInt8] = [0,4,77,81,84,84,4,194,0,30]
        b += field("bw"+UUID().uuidString.prefix(18))
        b += field("bblp")
        b += field(p.code)
        return frame(16,b)
    }
    static func subscribe(_ topic: String) -> Data { frame(130,[0,1]+field(topic)+[0]) }
    mutating func next() throws -> (UInt8,[UInt8])? {
        var length = 0
        for i in 1...4 {
            guard buffer.count > i else { return nil }
            length |= Int(buffer[i]&127) << (7*(i-1))
            guard length <= 524288 else { throw LinkState.malformed }
            if buffer[i] < 128 {
                let end = i+1+length
                guard buffer.count >= end else { return nil }
                defer { buffer.removeFirst(end) }
                return (buffer[0],Array(buffer[(i+1)..<end]))
            }
        }
        throw LinkState.malformed
    }
}

final class Reports: Channel {
    var notify: ((LinkState,Reading?)->Void)?
    var parser = MQTT(), reading = Reading()
    var subscribed = false, authorized = false, awaiting = false, stale = false
    var last = 0.0, ping = 0.0
    var topic: String { "device/\(device.serial)/report" }
    override func ready() { send(MQTT.login(device)); last = age; ping = age }
    override func tick() {
        if !subscribed && age-last > 12 || age-last >= 40 { return end(.offline) }
        if age-ping >= 12 {
            if awaiting { return end(.offline) }
            send(Data([192,0])); ping = age; awaiting = true
        }
        if !stale && reading.updated != nil && age-last >= 20 { stale = true; notify?(.stale,nil) }
    }
    override func consume(_ bytes: Data) throws {
        parser.buffer += bytes
        while let (k,b) = try parser.next() {
            switch k {
            case 32:
                guard !authorized, b.count == 2, b[0] == 0 else { throw LinkState.malformed }
                if b[1] == 4 { throw LinkState.auth }
                if b[1] == 5 { throw LinkState.denied }
                guard b[1] == 0 else { throw LinkState.offline }
                authorized = true
                send(MQTT.subscribe(topic))
            case 144:
                guard authorized, b == [0,1,0] else { throw LinkState.denied }
                subscribed = true; last = age; notify?(.waiting,nil)
            case 208: awaiting = false
            case 48:
                let prefix = MQTT.field(topic)
                guard subscribed, b.starts(with:prefix) else { continue }
                if reading.merge(Data(b.dropFirst(prefix.count))) {
                    last = age; stale = false; notify?(.live,reading)
                }
            default: continue // Ignore retained, non-QoS0 and unrelated traffic.
            }
        }
    }
}
