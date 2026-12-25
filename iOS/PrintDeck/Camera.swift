import Foundation
import CryptoKit

struct Response {
    var status: Int
    var headers: [String:String]
    var body: String
}
enum Part { case rtp([UInt8]), reply(Response), skip }
struct Demux {
    var data = Data()
    mutating func next() throws -> Part? {
        let i = data.startIndex
        guard data.count >= 4 else { return nil }
        if data[i] == 36 {
            let length = 4+Int(data[i+2])*256+Int(data[i+3])
            guard data.count >= length else { return nil }
            defer { data.removeFirst(length) }
            return data[i+1] == 0 ? .rtp(Array(data[(i+4)..<(i+length)])) : .skip
        }
        guard let sep = data.range(of:Data([13,10,13,10])) else {
            if data.count > 16384 { throw LinkState.malformed }
            return nil
        }
        guard sep.upperBound-i <= 16384 else { throw LinkState.malformed }
        let lines = String(decoding:data[..<sep.lowerBound],as:UTF8.self).components(separatedBy:"\r\n")
        guard lines[0].hasPrefix("RTSP/1.0 "), let code = Int(lines[0].dropFirst(9).prefix(3)) else { throw LinkState.malformed }
        var fields = [String:String]()
        for line in lines.dropFirst() {
            guard let colon = line.firstIndex(of:":") else { throw LinkState.malformed }
            let name = line[..<colon].lowercased()
            let value = line[line.index(after:colon)...].trimmingCharacters(in:.whitespaces)
            guard value.unicodeScalars.allSatisfy({$0.value >= 32}), name != "content-length" || fields[name] == nil else { throw LinkState.malformed }
            if name == "www-authenticate" && fields[name]?.lowercased().hasPrefix("digest ") == true { continue }
            fields[name] = value
        }
        guard let n = Int(fields["content-length"] ?? "0"), (0...65536).contains(n) else { throw LinkState.malformed }
        let end = sep.upperBound+n
        guard data.endIndex >= end else { return nil }
        let body = String(decoding:data[sep.upperBound..<end],as:UTF8.self)
        data.removeFirst(end-i)
        return .reply(Response(status:code,headers:fields,body:body))
    }
}

struct Challenge {
    var value: String
    func field(_ key: String) -> String? {
        let pattern = "(?i)(?:^|[, ;])"+key+"\\s*=\\s*(\"[^\"]*\"|[^,; ]+)"
        guard let re = try? NSRegularExpression(pattern:pattern),
              let m = re.firstMatch(in:value,range:NSRange(value.startIndex...,in:value)),
              let range = Range(m.range(at:1),in:value) else { return nil }
        return value[range].trimmingCharacters(in:CharacterSet(charactersIn:"\""))
    }
    func header(_ method: String,_ url: String,_ code: String,_ count: Int) throws -> String {
        if value.lowercased().hasPrefix("basic ") { return "Basic "+Data(("bblp:"+code).utf8).base64EncodedString() }
        guard value.lowercased().hasPrefix("digest "), let realm = field("realm"), let nonce = field("nonce"),
              (field("algorithm") ?? "MD5").uppercased() == "MD5" else { throw LinkState.auth }
        func digest(_ text: String) -> String {
            Insecure.MD5.hash(data:Data(text.utf8)).map { String(format:"%02x",$0) }.joined()
        }
        var middle = "", extra = ""
        if let qop = field("qop") {
            guard qop.split(separator:",").contains(where:{$0.trimmingCharacters(in:.whitespaces) == "auth"}) else { throw LinkState.auth }
            let cn = UUID().uuidString.replacingOccurrences(of:"-",with:"")
            let nc = String(format:"%08x",count)
            middle = "\(nc):\(cn):auth:"
            extra = ", qop=auth, nc=\(nc), cnonce=\"\(cn)\""
        }
        let a = digest("bblp:\(realm):\(code)"), b = digest("\(method):\(url)")
        let response = digest("\(a):\(nonce):\(middle)\(b)")
        return "Digest username=\"bblp\", realm=\"\(realm)\", nonce=\"\(nonce)\", uri=\"\(url)\", response=\"\(response)\""+extra
    }
}

final class Camera: Channel {
    var demux = Demux(), rtp = RTP(), decoder = AVC()
    var challenge: Challenge?
    var seq = 0, count = 0, payload: UInt8 = 96
    var session = "", method = "", target = "", extra = ""
    var retry = false, playing = false
    var ping = 0.0, interval = 20.0, lastFrame = 0.0
    var url: String { "rtsps://\(device.address):322/streaming/live/1" }
    override func ready() {
        do { try request("DESCRIBE",url,"Accept: application/sdp\r\n") }
        catch { end(.malformed) }
    }
    override func cleanup() { decoder.close(); decoder.output = nil; demux = Demux(); rtp = RTP() }
    override func tick() {
        if age >= 120 { return end(.suspended) }
        if age-lastFrame > 14 { return end(.offline) }
        if playing && age-ping >= interval {
            do { try request("OPTIONS",url,""); ping = age }
            catch { end(.malformed) }
        }
    }
    func request(_ verb: String,_ path: String,_ headers: String) throws {
        guard path.utf8.allSatisfy({$0 > 32 && $0 != 34 && $0 < 127}), !path.contains("@"),
              !session.contains("\r"), !session.contains("\n") else { throw LinkState.malformed }
        // A control URI is only an RTSP request target. Never open another socket or follow redirects.
        method = verb; target = path; extra = headers; seq += 1
        var text = "\(verb) \(path) RTSP/1.0\r\nCSeq: \(seq)\r\nUser-Agent: BambuWatch\r\n"+headers
        if !session.isEmpty { text += "Session: \(session)\r\n" }
        if let challenge {
            count += 1
            text += "Authorization: "+(try challenge.header(verb,path,device.code,count))+"\r\n"
        }
        send(Data((text+"\r\n").utf8))
    }
    func describe(_ response: Response) throws -> String {
        var video = false, track: String?, pt: UInt8?
        for line in response.body.split(whereSeparator:\.isNewline).map(String.init) {
            if line.hasPrefix("m=") {
                if video { break }
                video = line.hasPrefix("m=video ")
            }
            guard video else { continue }
            if line.hasPrefix("a=rtpmap:"), line.uppercased().contains("H264/") {
                pt = UInt8(line.dropFirst(9).prefix(while:{$0.isNumber}))
            }
            if line.hasPrefix("a=control:") { track = String(line.dropFirst(10)).trimmingCharacters(in:.whitespaces) }
            if let r = line.range(of:"sprop-parameter-sets=") {
                for raw in line[r.upperBound...].prefix(while:{$0 != ";"}).split(separator:",") {
                    if let nal = Data(base64Encoded:raw.trimmingCharacters(in:.whitespaces)), let byte = nal.first {
                        if byte&31 == 7 { decoder.sps = nal }
                        if byte&31 == 8 { decoder.pps = nal }
                    }
                }
            }
        }
        guard let pt, let track, !track.isEmpty else { throw LinkState.malformed }
        payload = pt
        if track.hasPrefix("rtsp://") || track.hasPrefix("rtsps://") { return track }
        let base = response.headers["content-base"] ?? url
        return base+(base.hasSuffix("/") ? "" : "/")+track
    }
    func reply(_ r: Response) throws {
        if let c = r.headers["cseq"], Int(c) != seq { throw LinkState.malformed }
        if r.status == 401, !retry, let value = r.headers["www-authenticate"] {
            retry = true; challenge = Challenge(value:value); count = 0
            return try request(method,target,extra)
        }
        if r.status == 401 { throw LinkState.auth }
        if [453,503].contains(r.status) { throw LinkState.busy }
        if r.status == 403 { throw LinkState.denied }
        guard r.status == 200 else { throw LinkState.offline }
        retry = false
        switch method {
        case "DESCRIBE":
            try request("SETUP",describe(r),"Transport: RTP/AVP/TCP;unicast;interleaved=0-1\r\n")
        case "SETUP":
            guard let field = r.headers["session"], let token = field.split(separator:";").first else { throw LinkState.malformed }
            session = String(token)
            if let n = Double(Challenge(value:field).field("timeout") ?? ""), n.isFinite { interval = min(20,max(3,n/2)) }
            try request("PLAY",url,"Range: npt=0.000-\r\n")
            playing = true; ping = age
        default: break
        }
    }
    override func consume(_ bytes: Data) throws {
        demux.data.append(bytes)
        while let part = try demux.next() {
            switch part {
            case .reply(let r): try reply(r)
            case .rtp(let b):
                if playing, b.count >= 12, b[1]&127 == payload, let unit = try rtp.packet(b) {
                    try decoder.decode(unit)
                }
            default: break
            }
        }
    }
}
