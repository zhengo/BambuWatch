import Foundation
import Security

struct Printer: Codable, Identifiable, Equatable {
    var id = UUID()
    var name = ""
    var address = ""
    var serial = ""
    var code = ""
    var model: String?

    static func local(_ ip: String) -> Bool {
        let parts = ip.components(separatedBy: ".")
        let bytes = parts.compactMap(UInt8.init)
        guard bytes.count == 4, bytes.map({String($0)}) == parts else { return false }
        return bytes[0] == 10 || bytes[0] == 172 && (16...31).contains(bytes[1])
            || bytes[0] == 192 && bytes[1] == 168
    }

    func resolvingCode(from previous: Printer?) -> Printer {
        var result = self
        if code.isEmpty, let previous, previous.id == id,
           serial.trimmingCharacters(in:.whitespacesAndNewlines).uppercased() == previous.serial {
            result.code = previous.code
        }
        return result
    }

    func validated(in list: [Printer], requireCode: Bool = true) throws -> Printer {
        var p = self
        p.name = name.trimmingCharacters(in: .whitespacesAndNewlines)
        p.address = address.trimmingCharacters(in: .whitespacesAndNewlines)
        p.serial = serial.trimmingCharacters(in: .whitespacesAndNewlines)
        guard p.name.rangeOfCharacter(from:.controlCharacters) == nil, (1...32).contains(p.name.count) else { throw Problem("请输入 1 至 32 个字符的名称") }
        guard Self.local(p.address) else { throw Problem("请输入局域网私有 IPv4 地址") }
        guard p.serial.range(of: #"^[A-Za-z0-9]{10,24}\z"#, options: .regularExpression) != nil else {
            throw Problem("请检查序列号，仅限 10 至 24 位英文字母和数字")
        }
        guard !requireCode || p.code.range(of: #"^[a-zA-Z0-9]{8}\z"#, options: .regularExpression) != nil else {
            throw Problem("请填写 8 位访问码")
        }
        p.serial = p.serial.uppercased()
        let others = list.filter { $0.id != id }
        guard !others.contains(where: { $0.serial == p.serial }) else { throw Problem("该序列号已添加") }
        guard !others.contains(where: { $0.address == p.address }) else { throw Problem("该 IP 地址已添加") }
        return p
    }
}

struct Problem: LocalizedError {
    let message: String
    init(_ message: String) { self.message = message }
    var errorDescription: String? { message }
}

enum Vault {
#if BAMBUWATCH_MAC
    private static let service = "BambuWatch.macOS.local.v1"
#else
    private static let service = "PrintDeck.local.v3"
#endif
    static var key: [String:Any] {
        [kSecClass as String:kSecClassGenericPassword,
         kSecAttrService as String:service,
         kSecAttrAccount as String:"printers",
         kSecAttrSynchronizable as String:false]
    }
    static func read() throws -> [Printer] {
        var q = key
        q[kSecReturnData as String] = true
        var value: CFTypeRef?
        let status = SecItemCopyMatching(q as CFDictionary, &value)
        if status == errSecItemNotFound { return [] }
        guard status == errSecSuccess, let bytes = value as? Data,
              let list = try? JSONDecoder().decode([Printer].self, from: bytes),
              Set(list.map(\.id)).count == list.count,
              list.allSatisfy({ (try? $0.validated(in:list)) == $0 }) else {
            throw Problem("无法读取钥匙串，请解锁后重试")
        }
        return list
    }
    static func erase() throws {
        let status=SecItemDelete(key as CFDictionary)
        guard status == errSecSuccess || status == errSecItemNotFound else {
            throw Problem("无法移除本机配对")
        }
    }
    static func write(_ list: [Printer]) throws {
        if list.isEmpty {try erase(); return}
        let fields: [String:Any] = [kSecValueData as String:try JSONEncoder().encode(list),
            kSecAttrAccessible as String:kSecAttrAccessibleWhenUnlockedThisDeviceOnly]
        var status = SecItemUpdate(key as CFDictionary, fields as CFDictionary)
        if status == errSecItemNotFound {
            status = SecItemAdd(key.merging(fields) { $1 } as CFDictionary, nil)
        }
        guard status == errSecSuccess else { throw Problem("钥匙串保存失败，请解锁后重试") }
    }
}

enum LinkState: String {
    case busy = "相机忙", connecting = "连接中", waiting = "等待上报", live = "已连接", stale = "数据过期"
    case offline = "连接中断", auth = "认证失败", denied = "权限不足", trust = "证书不匹配"
    case wifi = "等待 Wi-Fi", suspended = "已断开", malformed = "报文异常"
    var hint: String? {
        switch self {
        case .busy: "相机忙，请关闭其他预览后重试"
        case .trust: "请核对设备序列号、地址和证书。已停止连接。"
        case .auth: "请核对打印机访问码。"
        case .denied: "请检查本地网络权限和打印机的只读访问权限。"
        case .wifi: "请连接打印机所在的 Wi-Fi。"
        case .offline: "检查设备和网络，正在自动重连。"
        case .stale: "未收到新数据，以下为上次读数。"
        case .malformed: "无法解析设备回复，正在重连。"
        default: nil
        }
    }
}


enum Importer {
    static func parse(_ raw: String) throws -> [Printer] {
        let invalid = Problem("二维码格式不正确，请使用 PD1 配对文本")
        guard raw.utf8.count <= 4096, raw.hasPrefix("PD1:"), !raw.contains(where: \.isNewline),
              let root = try? JSONSerialization.jsonObject(with:Data(raw.dropFirst(4).utf8)) as? [String:Any],
              root.count == 1, let devices = root["devices"] as? [[String:String]],
              (1...3).contains(devices.count) else { throw invalid }
        var result = [Printer]()
        for item in devices {
            guard item.count == 3, let name = item["name"], let ip = item["ip"], let sn = item["sn"] else { throw invalid }
            let p = Printer(name:name,address:ip,serial:sn)
            result.append(try p.validated(in:result,requireCode:false))
        }
        return result
    }
}

import CryptoKit
import CommonCrypto

struct Transfer: Sendable {
    var issued: Int64
    var devices: [Printer]
    static let invalid = Problem("配对码格式错误、内容损坏或临时口令不正确")
    static func current() -> Int64 { Int64(Date().timeIntervalSince1970) }
    func verify(_ now: Int64 = current()) throws {
        guard issued >= now-300, issued <= now+30 else {
            throw Problem("配对码已过期或两端时间不一致，请重新生成")
        }
    }
    static func decrypt(_ input: String, password: String, now: Int64? = nil) throws -> Transfer {
        let raw = password.filter { $0 != "-" && $0 != " " }
        let normalized = raw.uppercased()
        guard raw.utf8.count == 12, raw.utf8.allSatisfy({$0 < 128}), normalized.count == 12,
              normalized.allSatisfy({"ABCDEFGHJKLMNPQRSTUVWXYZ23456789".contains($0)}),
              input.hasPrefix("PD2:"), input.utf8.count <= 4096,
              let box = Data(base64Encoded:String(input.dropFirst(4))), box.count > 44,
              box.base64EncodedString() == input.dropFirst(4) else { throw invalid }
        var key = [UInt8](repeating:0,count:32)
        defer { _ = key.withUnsafeMutableBytes { $0.initializeMemory(as:UInt8.self,repeating:0) } }
        let status = box.withUnsafeBytes { bytes in
            normalized.withCString { chars in
                CCKeyDerivationPBKDF(CCPBKDFAlgorithm(kCCPBKDF2),chars,12,
                    bytes.bindMemory(to:UInt8.self).baseAddress!,16,CCPseudoRandomAlgorithm(kCCPRFHmacAlgSHA256),600000,&key,32)
            }
        }
        guard status == kCCSuccess, let sealed = try? AES.GCM.SealedBox(combined:Data(box.dropFirst(16))),
              var plain = try? AES.GCM.open(sealed,using:SymmetricKey(data:key),authenticating:Data("PD2:".utf8)) else { throw invalid }
        defer { plain.resetBytes(in:0..<plain.count) }
        return try decode(plain,now:now ?? current())
    }
    static func decode(_ plain: Data,now: Int64) throws -> Transfer {
        guard String(data:plain,encoding:.utf8) != nil,
              let root = try? JSONSerialization.jsonObject(with:plain) as? [String:Any], root.count == 2,
              let issued = root["issued"] as? NSNumber,
              ["i","q"].contains(String(cString:issued.objCType)),
              let devices = root["devices"] as? [[String:String]], (1...3).contains(devices.count) else { throw invalid }
        var result = Transfer(issued:issued.int64Value,devices:[])
        try result.verify(now)
        for item in devices {
            guard item.count == 4, let name = item["name"], let ip = item["ip"], let sn = item["sn"],
                  let code = item["code"] else { throw invalid }
            let p = try Printer(name:name,address:ip,serial:sn,code:code).validated(in:result.devices)
            result.devices.append(p)
        }
        return result
    }
    func merged(with list:[Printer], now:Int64 = current()) throws -> [Printer] {
        try verify(now)
        guard (1...3).contains(devices.count), Set(devices.map(\.serial)).count == devices.count,
              Set(devices.map(\.address)).count == devices.count else { throw Self.invalid }
        var next = list
        for var p in devices {
            if let i = next.firstIndex(where:{$0.serial == p.serial}) {
                p.id = next[i].id
                p.name = next[i].name
                p.model = next[i].model
                next[i] = p
            } else { next.append(p) }
        }
        guard Set(next.map(\.id)).count == next.count else { throw Self.invalid }
        return try next.map { try $0.validated(in:next) }
    }
}
