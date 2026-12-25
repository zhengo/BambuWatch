import Foundation
import Security

@main struct IdentityTests {
    final class Probe: Channel {
        var writes = 0
        override func writeVerified(_ data: Data) { writes += 1 }
    }
    static func main() throws {
        let base = CommandLine.arguments[1]
        func cert(_ name: String) throws -> [SecCertificate] {
            Identity.certificates(try String(contentsOfFile:base+"/"+name+".pem",encoding:.utf8))
        }
        let ca = try cert("ca"), official = try cert("printer")
        let sn = "UNITTEST1234567"
        precondition(official.count == 5)
        for name in ["san","cn","other","wrong","client","wild","shortNoEKU","longEKU","longSAN"] {
            let leaf = try cert(name)
            func trust() -> SecTrust {
                var t: SecTrust?
                precondition(SecTrustCreateWithCertificates(leaf as CFArray,SecPolicyCreateBasicX509(),&t) == 0)
                return t!
            }
            let legacy = trust()
            SecTrustSetPolicies(legacy,SecPolicyCreateSSL(true,sn as CFString))
            SecTrustSetAnchorCertificates(legacy,ca as CFArray)
            SecTrustSetAnchorCertificatesOnly(legacy,true)
            SecTrustSetNetworkFetchAllowed(legacy,false)
            let old = SecTrustEvaluateWithError(legacy,nil)
            let accepted = TrustGate().check(trust(),serial:sn,roots:ca,printerProfile:true)
            if name == "cn" || name == "shortNoEKU" {
                let ssl = trust()
                SecTrustSetPolicies(ssl,SecPolicyCreateSSL(true,nil))
                SecTrustSetAnchorCertificates(ssl,ca as CFArray)
                SecTrustSetAnchorCertificatesOnly(ssl,true)
                SecTrustSetNetworkFetchAllowed(ssl,false)
                var error: CFError?
                precondition(!SecTrustEvaluateWithError(ssl,&error))
            }
            print(name,"SSL hostname:",old,"app:",accepted)
            #if !BASELINE
            precondition(accepted == ["san","cn"].contains(name))
            for (identity,roots) in [(sn,official),("UNITTEST123456",ca),("unittest1234567",ca),("X"+sn,ca),(sn,ca)] {
                let probe = Probe(Printer())
                func attempt() {
                    probe.send(MQTT.login(Printer(code:"TESTONLY")))
                    probe.send(Data("Authorization: synthetic".utf8))
                }
                attempt()
                precondition(probe.writes == 0)
                let ok = probe.gate.check(trust(),serial:identity,roots:roots,printerProfile:true)
                precondition(ok == (accepted && identity == sn && roots.count == 1))
                attempt()
                precondition(probe.writes == (ok ? 2 : 0))
                let fresh = Probe(Printer())
                fresh.send(Data([16]))
                precondition(!fresh.gate.allowed && fresh.writes == 0)
            }
            let expired = trust()
            SecTrustSetVerifyDate(expired,Date(timeIntervalSinceNow:86400*3700) as CFDate)
            precondition(!Identity.verify(expired,serial:sn,roots:ca,printerProfile:true))
            #endif
        }
    }
}
