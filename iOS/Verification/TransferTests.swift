import Foundation

@main struct TransferTests {
    static func reject(_ block:() throws -> Void) {
        do { try block(); fatalError("unexpected success") } catch {}
    }
    static func main() throws {
        guard let vector = readLine(), let secret = readLine() else { fatalError("Missing synthetic fixture") }
        let now: Int64 = 1800000010
        let transfer = try Transfer.decrypt(vector,password:secret,now:now)
        precondition(transfer.devices.count == 1 && transfer.devices[0].code.count == 8)
        let normalized = try Transfer.decrypt(vector,password:secret.lowercased()+"- ",now:now)
        precondition(normalized.devices[0].serial == transfer.devices[0].serial)
        reject { _ = try Transfer.decrypt(vector,password:String(repeating:"Z",count:12),now:now) }
        var raw = Data(base64Encoded:String(vector.dropFirst(4)))!
        raw[32] ^= 1
        reject { _ = try Transfer.decrypt("PD2:"+raw.base64EncodedString(),password:secret,now:now) }
        reject { try transfer.verify(now+291) }
        reject { try transfer.verify(now-41) }
        var original = transfer.devices[0]
        original.id = UUID(); original.name = "Retained"; original.code = "TESTONLY"
        let unrelated = Printer(name:"Other",address:"10.2.3.4",serial:"SYNTHETIC123",code:"TESTONLY")
        let saved = [original,unrelated]
        let proposed = try transfer.merged(with:saved,now:now)
        precondition(proposed.count == 2 && proposed[0].id == original.id && proposed[0].name == original.name)
        precondition(proposed[1] == unrelated && saved[0] == original)
        reject { _ = try transfer.merged(with:saved,now:now+291) }
        let item = #"{"name":"Unit","sn":"UNITTEST1234567","ip":"10.2.3.4","code":"TESTONLY"}"#
        let bad = "{\"issued\":1800000000,\"devices\":[\(item),\(item)]}"
        reject { _ = try Transfer.decode(Data(bad.utf8),now:now) }
        print("PASS PD2 fixture, normalization, wrong key, tamper, time, duplicates, nonmutating merge and cancel")
    }
}
