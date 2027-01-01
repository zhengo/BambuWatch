import Foundation
import Network
import Security

enum Identity {
    static func certificates(_ pem: String) -> [SecCertificate] {
        pem.components(separatedBy:"-----BEGIN CERTIFICATE-----").dropFirst().compactMap {
            guard let raw = Data(base64Encoded:$0.components(separatedBy:"-----END CERTIFICATE-----")[0],
                                 options:.ignoreUnknownCharacters) else { return nil }
            return SecCertificateCreateWithData(nil, raw as CFData)
        }
    }
    static let anchors: [SecCertificate] = {
        guard let url = Bundle.main.url(forResource:"printer", withExtension:"pem"),
              let text = try? String(contentsOf:url, encoding:.utf8) else { return [] }
        return certificates(text)
    }()
    static func verify(_ trust: SecTrust, serial: String, roots: [SecCertificate], printerProfile: Bool = false) -> Bool {
        guard !roots.isEmpty, serial.range(of: #"^[A-Z0-9]{10,24}\z"#,options:.regularExpression) != nil,
              SecTrustSetPolicies(trust, printerProfile ? SecPolicyCreateBasicX509() : SecPolicyCreateSSL(true,nil)) == errSecSuccess,
              SecTrustSetNetworkFetchAllowed(trust,false) == errSecSuccess,
              SecTrustSetAnchorCertificates(trust,roots as CFArray) == errSecSuccess,
              SecTrustSetAnchorCertificatesOnly(trust,true) == errSecSuccess,
              SecTrustEvaluateWithError(trust,nil),
              let chain = SecTrustCopyCertificateChain(trust) as? [SecCertificate],
              chain.count >= 2, let leaf = chain.first, let last = chain.last,
              roots.contains(where:{ CFEqual(last,$0) }) else { return false }
        if printerProfile {
            guard PrinterProfile.matches(leaf), !roots.contains(where:{ CFEqual(leaf,$0) }) else { return false }
        } else {
            guard SecTrustSetPolicies(trust,SecPolicyCreateSSL(true,serial as CFString)) == errSecSuccess,
                  SecTrustEvaluateWithError(trust,nil) else { return false }
        }
        // Printer identity is the exact serial in the verified leaf, not a DNS name.
        var commonName: CFString?
        guard SecCertificateCopyCommonName(leaf,&commonName) == errSecSuccess,
              let commonName else { return false }
        return (commonName as String).utf8.elementsEqual(serial.utf8)
    }
}

extension LinkState: Error {}

// The TLS verifier and the connection callbacks run on different queues.
// Both .ready and all writes require an affirmative result for this socket.
final class TrustGate {
    private let lock = NSLock()
    private var accepted = false
    var allowed: Bool { lock.withLock { accepted } }
    func check(_ trust: SecTrust, serial: String, roots: [SecCertificate], printerProfile: Bool = false) -> Bool {
        lock.withLock { accepted = false }
        let result = Identity.verify(trust,serial:serial,roots:roots) ||
            (printerProfile && Identity.verify(trust,serial:serial,roots:roots,printerProfile:true))
        lock.withLock { accepted = result }
        return result
    }
}

// Every connection owns a serial queue. Cancel drains the queue before the next camera starts.
class Channel {
    let device: Printer
    let queue = DispatchQueue(label:"local.printer.io",qos:.userInitiated)
    var failed: ((LinkState)->Void)?
    let gate = TrustGate()
    private var socket: NWConnection?
    private var timer: DispatchSourceTimer?
    private var stopped = false
    private var connected = false
    private var started = ContinuousClock.now
    var age: Double { Self.seconds(started) }
    static func seconds(_ start: ContinuousClock.Instant) -> Double {
        let c = start.duration(to:.now).components
        return Double(c.seconds)+Double(c.attoseconds)/1e18
    }
    init(_ device: Printer) { self.device = device }
    func open(port: UInt16) {
        queue.async { [weak self] in self?.connect(port) }
    }
    private func connect(_ port: UInt16) {
        guard !stopped, socket == nil, [8883,322].contains(port), Printer.local(device.address),
              let ip = IPv4Address(device.address) else { return end(.denied) }
        let tls = NWProtocolTLS.Options()
        let serial = device.serial, gate = self.gate
        let printerProfile = true
        sec_protocol_options_set_min_tls_protocol_version(tls.securityProtocolOptions,.TLSv12)
        // A resumed session can omit the peer certificate. Require a fresh verification.
        sec_protocol_options_set_tls_resumption_enabled(tls.securityProtocolOptions,false)
        sec_protocol_options_set_tls_tickets_enabled(tls.securityProtocolOptions,false)
        sec_protocol_options_set_verify_block(tls.securityProtocolOptions,{ _, trust, done in
            let roots = Identity.anchors
            done(roots.count == 5 && gate.check(sec_trust_copy_ref(trust).takeRetainedValue(),
                                                     serial:serial,roots:roots,printerProfile:printerProfile))
        },DispatchQueue.global(qos:.userInitiated))
        let params = NWParameters(tls:tls)
#if BAMBUWATCH_MAC
        guard port == 8883, let nic = LocalPath.interface(for: device.address) else { return end(.wifi) }
        params.requiredInterface = nic
#else
        params.requiredInterfaceType = .wifi
#endif
        params.preferNoProxies = true
        let stream = NWConnection(host:.ipv4(ip),port:NWEndpoint.Port(rawValue:port)!,using:params)
        socket = stream
        stream.stateUpdateHandler = { [weak self] state in
            guard let self, !self.stopped else { return }
            switch state {
            case .ready:
                guard self.gate.allowed else { return self.end(.trust) }
                self.connected = true
                self.ready()
                self.receive()
            case .waiting(let e), .failed(let e):
                if case .tls = e { self.end(.trust) }
                else if self.socket?.currentPath?.unsatisfiedReason == .localNetworkDenied ||
                            e == .posix(.EPERM) || e == .posix(.EACCES) { self.end(.denied) }
                else if self.socket?.currentPath?.status == .unsatisfied { self.end(.wifi) }
                else { self.end(.offline) }
            default: break
            }
        }
        stream.start(queue:queue)
        let clock = DispatchSource.makeTimerSource(queue:queue)
        timer = clock
        clock.schedule(deadline:.now()+1,repeating:1)
        clock.setEventHandler { [weak self] in
            guard let self, !self.stopped else { return }
            if !self.connected && self.age >= 12 { self.end(.offline) }
            else if self.connected { self.tick() }
        }
        clock.resume()
    }
    func ready() {}
    func tick() {}
    func consume(_ bytes: Data) throws {}
    func cleanup() {}
    private func receive() {
        socket?.receive(minimumIncompleteLength:1,maximumLength:65536) { [weak self] data,_,done,error in
            guard let self, !self.stopped else { return }
            do { if let data { try self.consume(data) } }
            catch let reason as LinkState { return self.end(reason) }
            catch { return self.end(.malformed) }
            if done || error != nil { self.end(.offline) }
            else { self.receive() }
        }
    }
    func send(_ data: Data) {
        guard gate.allowed, !stopped else { return }
        writeVerified(data)
    }
    func writeVerified(_ data: Data) {
        socket?.send(content:data,completion:.contentProcessed { [weak self] error in
            if error != nil { self?.end(.offline) }
        })
    }
    func end(_ state: LinkState? = nil) {
        guard !stopped else { return }
        stopped = true
        socket?.forceCancel()
        socket = nil
        timer?.cancel()
        timer = nil
        cleanup()
        if let state { failed?(state) }
        failed = nil
    }
    func stop() { queue.sync { end() } }
}

// Additional explicit, per-printer private-PKI profile. SecTrust first validates
// signatures, time, constraints and the pinned chain. Only inspect the verified leaf.
// This profile is limited to RSA/SHA-256, no SAN, no EKU, a non-CA leaf,
// and exactly 3650 days. Other certificate shapes require the normal SSL policy.
enum PrinterProfile {
    struct DER {
        var bytes: ArraySlice<UInt8>
        mutating func read(_ tag:UInt8) throws -> DER {
            guard bytes.popFirst() == tag, let first = bytes.popFirst() else { throw LinkState.trust }
            var n = Int(first)
            if n >= 128 {
                let count = n-128
                guard (1...3).contains(count), bytes.count >= count, bytes.first != 0 else { throw LinkState.trust }
                n = bytes.prefix(count).reduce(0){$0*256+Int($1)}
                bytes = bytes.dropFirst(count)
                guard n >= 128 else { throw LinkState.trust }
            }
            guard bytes.count >= n else { throw LinkState.trust }
            defer { bytes = bytes.dropFirst(n) }
            return DER(bytes:bytes.prefix(n))
        }
        mutating func date() throws -> Date {
            guard let tag = bytes.first, [23,24].contains(tag) else { throw LinkState.trust }
            let raw = try read(tag).bytes
            guard raw.count == (tag == 23 ? 13 : 15),raw.last == 90 else { throw LinkState.trust }
            let f = DateFormatter()
            f.locale = Locale(identifier:"en_US_POSIX")
            f.timeZone = TimeZone(secondsFromGMT:0)
            f.dateFormat = "yyyyMMddHHmmss'Z'"
            let prefix = tag == 23 ? (raw.first! < 53 ? "20" : "19") : ""
            guard let d = f.date(from:prefix+String(decoding:raw,as:UTF8.self)) else { throw LinkState.trust }
            return d
        }
    }
    static func matches(_ leaf:SecCertificate) -> Bool {
        guard let key = SecCertificateCopyKey(leaf), SecKeyGetBlockSize(key) == 256,
              SecKeyIsAlgorithmSupported(key,.verify,.rsaSignatureMessagePKCS1v15SHA256) else { return false }
        do {
            var der = DER(bytes:Array(SecCertificateCopyData(leaf) as Data)[...])
            var cert = try der.read(48)
            var tbs = try cert.read(48)
            var alg = try cert.read(48)
            guard try alg.read(6).bytes.elementsEqual([42,134,72,134,247,13,1,1,11]) else { return false }
            guard tbs.bytes.first == 2 else { return false } // v1 omits the version field
            _ = try tbs.read(2)
            _ = try tbs.read(48)
            _ = try tbs.read(48)
            var validity = try tbs.read(48)
            let start = try validity.date(), end = try validity.date()
            guard end > start, end.timeIntervalSince(start) == 3650*86400 else { return false }
            _ = try tbs.read(48)
            _ = try tbs.read(48)
            return tbs.bytes.isEmpty // v1, no extensions or unique identifiers
        } catch { return false }
    }
}
