import Foundation
import VideoToolbox
import Security

func reject(_ body: () throws -> Void) {
    do { try body(); fatalError("expected rejection") } catch {}
}
let p = Printer(name:"Test",address:"192.168.1.2",serial:"UNITTEST1234567",code:"TESTONLY")
let text = #"PD1:{"devices":[{"sn":"UNITTEST1234567","ip":"192.168.1.2","name":"Test"}]}"#
let draft = try Importer.parse(text)
precondition(draft.count == 1 && draft[0].code.isEmpty)
reject { _ = try draft[0].validated(in:[]) }
reject { _ = try Importer.parse(text.replacingOccurrences(of:"192.168.1.2",with:"8.8.8.8")) }
reject { _ = try Importer.parse(text.replacingOccurrences(of:"Test\"",with:"Test\",\"code\":\"TESTONLY\"")) }
reject { _ = try Importer.parse(text+"\n") }
reject { _ = try p.validated(in:draft) }
for bad in ["172.32.0.1","127.0.0.1","10.0.1.01","10.1.2.3.4","10.0.0.256","169.254.2.3"] {
    precondition(!Printer.local(bad))
}
print("PASS pairing, local IP, duplicates, no secrets in PD1")

final class Probe: Channel {
    var writes = 0
    override func writeVerified(_ data: Data) { writes += 1 }
}
func certs(_ path: String) throws -> [SecCertificate] {
    Identity.certificates(try String(contentsOfFile:path,encoding:.utf8))
}
let dir = CommandLine.arguments[1]
let roots = try certs("Reference/printer.pem"), ca = try certs(dir+"/ca.pem"), leaf = try certs(dir+"/leaf.pem")
precondition(roots.count == 5)
func check(_ serial: String,_ anchors:[SecCertificate],_ expected:Bool) {
    var t: SecTrust?
    precondition(SecTrustCreateWithCertificates(leaf as CFArray,SecPolicyCreateBasicX509(),&t) == 0)
    let probe = Probe(p)
    probe.send(MQTT.login(p))
    precondition(probe.writes == 0)
    precondition(probe.gate.check(t!,serial:serial,roots:anchors) == expected)
    probe.send(MQTT.login(p))
    probe.send(Data("Authorization: test".utf8))
    precondition(probe.writes == (expected ? 2:0))
}
check(p.serial,ca,true)
check("WRONGTEST123456",ca,false)
check(p.serial,roots,false)
print("PASS system trust, wrong identity, foreign CA, zero pre-verification writes")

let reports = Reports(p)
var events = [LinkState]()
reports.notify = { state,_ in events.append(state) }
let topic = MQTT.field(reports.topic)
let status = #"{"print":{"gcode_state":"RUNNING","mc_remaining_time":"42","mc_percent":24,"layer_num":15,"total_layer_num":60,"device":{"extruder":{"info":[{"id":1,"temp":14418140},{"id":0,"temp":145}]}}}}"#
let report = MQTT.frame(48,topic+Array(status.utf8))
for b in Data([32,2,0,0,144,3,0,1,0])+report { try reports.consume(Data([b])) }
precondition(events == [.waiting,.live] && reports.reading.minutes == 42)
precondition(reports.reading.temps[1] == 220 && reports.reading.temps[0] == 145)
try reports.consume(MQTT.frame(48,topic+Array(#"{"print":{"mc_percent":25}}"#.utf8)))
precondition(reports.reading.percent == 25 && reports.reading.layer == 15 && reports.reading.minutes == 42)
var maintenance = Reading()
precondition(maintenance.merge(Data(#"{"print":{"gcode_state":"RUNNING","task_id":"1","mc_remaining_time":38,"hms":[{"attr":"0x05010400","code":"0x00030002"},{"attr":1,"code":"0x00040001"}]}}"#.utf8)))
precondition(maintenance.issue == nil && maintenance.notices.count == 2 && maintenance.minutes == 38)
precondition(maintenance.merge(Data(#"{"print":{"bed_temper":55}}"#.utf8)) && maintenance.minutes == 38)
var nextJob = maintenance
precondition(nextJob.merge(Data(#"{"print":{"task_id":"2"}}"#.utf8)) && nextJob.minutes == nil)
precondition(maintenance.merge(Data(#"{"print":{"gcode_state":"PAUSE"}}"#.utf8)) && maintenance.minutes == nil)
var other = p
other.serial = "OTHER1234567"
reject { _ = try other.validated(in:draft) }
other.address = "192.168.1.3"
other.serial = "123456789"
reject { _ = try other.validated(in:[]) }
print("PASS service and informational HMS, temperature delta, task change, pause, duplicate IP")
for state in ["PAUSE","IDLE","FINISH","CANCELLED","FAILED"] {
    var data = Reading()
    precondition(data.merge(Data(status.utf8)))
    precondition(data.merge(Data("{\"print\":{\"gcode_state\":\"\(state)\",\"mc_remaining_time\":2}}".utf8)))
    precondition(data.minutes == nil)
}
var machine = Machine(id:p.id,name:"Test")
_ = machine.data.merge(Data(status.utf8))
for link in [LinkState.offline,.stale,.waiting,.auth] {
    machine.link = link; precondition(!machine.note.contains("42"))
}
try reports.consume(MQTT.frame(48,MQTT.field("other")+Array(status.utf8)))
precondition(reports.reading.percent == 25)
reject { try Reports(p).consume(Data([32,2,0,4])) }
reject { try Reports(p).consume(Data([32,2,0,0,144,3,0,1,128])) }
reject { try Reports(p).consume(Data([48,255,255,255,255])) }
precondition(MQTT.login(p).first == 16 && MQTT.subscribe(reports.topic).first == 130)
print("PASS MQTT framing, incremental data, temperatures, remaining time, auth and bounds")

let cam = Camera(p)
cam.ready()
try cam.consume(Data("RTSP/1.0 401 Unauthorized\r\nWWW-Authenticate: Digest realm=\"local\", nonce=\"abc\", qop=\"auth\"\r\n\r\n".utf8))
precondition(cam.count == 1)
let sdp = "m=video 0 RTP/AVP 96\r\na=rtpmap:96 H264/90000\r\na=control:track1\r\n"
let desc = "RTSP/1.0 200 OK\r\nContent-Length: \(sdp.utf8.count)\r\n\r\n"+sdp
for b in desc.utf8 { try cam.consume(Data([b])) }
precondition(cam.method == "SETUP" && cam.target.hasSuffix("/track1"))
try cam.consume(Data("RTSP/1.0 200 OK\r\nSession: token;timeout=20\r\n\r\n".utf8))
precondition(cam.playing && cam.interval == 10)
for code in [453,503] {
    do { try cam.reply(Response(status:code,headers:[:],body:"")); fatalError() }
    catch LinkState.busy {}
}
reject { var parser = Demux(data:Data("RTSP/1.0 200 OK\r\nContent-Length: 999999\r\n\r\n".utf8)); _ = try parser.next() }
func packet(_ seq: UInt8,_ bytes: [UInt8],_ marker: Bool=true) -> [UInt8] {
    [128,marker ? 224 : 96,0,seq,0,0,0,1,0,0,0,1]+bytes
}
var assembler = RTP()
let a = try assembler.packet(packet(1,[124,133,1],false))
let b = try assembler.packet(packet(2,[124,69,2]))
let c = try assembler.packet(packet(4,[65,3]))
let d = try assembler.packet(packet(5,[24,0,2,101,1]))
precondition(a == nil && b == [Data([101,1,2])] && c == nil && d != nil)
print("PASS RTSPS challenge, SDP, busy, STAP-A, FU-A and packet loss")

// Encode an in-memory synthetic image and pass the resulting AVC NALs through the real demux.
var encoder: VTCompressionSession?, pixel: CVPixelBuffer?, encoded: CMSampleBuffer?
precondition(VTCompressionSessionCreate(allocator:nil,width:64,height:64,codecType:kCMVideoCodecType_H264,
    encoderSpecification:nil,imageBufferAttributes:nil,compressedDataAllocator:nil,
    outputCallback:nil,refcon:nil,compressionSessionOut:&encoder) == 0)
precondition(CVPixelBufferCreate(nil,64,64,kCVPixelFormatType_32BGRA,nil,&pixel) == 0)
CVPixelBufferLockBaseAddress(pixel!,[])
memset(CVPixelBufferGetBaseAddress(pixel!)!,123,CVPixelBufferGetBytesPerRow(pixel!)*64)
CVPixelBufferUnlockBaseAddress(pixel!,[])
precondition(VTCompressionSessionEncodeFrame(encoder!,imageBuffer:pixel!,presentationTimeStamp:.zero,
    duration:.invalid,frameProperties:nil,infoFlagsOut:nil) { status,_,sample in
        if status == 0 { encoded = sample }
    } == 0)
VTCompressionSessionCompleteFrames(encoder!,untilPresentationTimeStamp:.invalid)
VTCompressionSessionInvalidate(encoder!)
let sample = encoded!
var nals = [[UInt8]]()
for i in 0..<2 {
    var ptr: UnsafePointer<UInt8>?, n = 0
    precondition(CMVideoFormatDescriptionGetH264ParameterSetAtIndex(sample.formatDescription!,parameterSetIndex:i,
        parameterSetPointerOut:&ptr,parameterSetSizeOut:&n,parameterSetCountOut:nil,nalUnitHeaderLengthOut:nil) == 0)
    nals.append(Array(UnsafeBufferPointer(start:ptr!,count:n)))
}
let block = sample.dataBuffer!
var bytes = [UInt8](repeating:0,count:CMBlockBufferGetDataLength(block))
let length = bytes.count
CMBlockBufferCopyDataBytes(block,atOffset:0,dataLength:length,destination:&bytes)
while !bytes.isEmpty {
    let n = bytes.prefix(4).reduce(0){$0*256+Int($1)}
    nals.append(Array(bytes[4..<(4+n)])); bytes.removeFirst(4+n)
}
var decoded = false
cam.decoder.output = { image in decoded = image.width == 64 && image.height == 64 }
for (i,nal) in nals.enumerated() {
    let r = packet(UInt8(i),nal,i == nals.count-1)
    let wire = [36,0,UInt8(r.count>>8),UInt8(r.count&255)]+r
    for byte in wire { try cam.consume(Data([byte])) }
}
try cam.consume(Data("RTSP/1.0 200 OK\r\nCSeq: 4\r\n\r\n".utf8))
precondition(decoded)
cam.stop()
print("PASS VideoToolbox synthetic H.264 encode → RTP before PLAY reply → hardware decode")

reports.last = reports.age - 21
reports.tick()
precondition(events.last == .stale)
var failure: LinkState?
reports.failed = { failure = $0 }
reports.last = reports.age - 41
reports.tick()
precondition(failure == .offline)
let silent = Camera(p)
silent.failed = { failure = $0 }
silent.lastFrame = silent.age - 15
failure = nil
silent.tick()
precondition(failure == .offline && silent.decoder.output == nil)
for (code,reason) in [(4,LinkState.auth),(5,LinkState.denied)] {
    do { try Reports(p).consume(Data([32,2,0,UInt8(code)])); fatalError() }
    catch let state as LinkState { precondition(state == reason) }
}
let sampleInfo = ["0C0003000003000B","0500040000030054","0500040000030057","1234567800040123"]
precondition(sampleInfo.allSatisfy(Reading.info))
var service = Reading()
service.hms = Array(Reading.service.keys)+sampleInfo
precondition(service.issue == nil && service.notices.count == 7)
service.hms.append("0501040000011234")
precondition(service.issue != nil)
print("PASS stale reports, offline and video silence, authorization errors, HMS classification")

var edit = p
edit.code = ""
edit.address = "192.168.1.3"
precondition(edit.resolvingCode(from:p).code == p.code)
edit.serial = "DIFFERENT123456"
precondition(edit.resolvingCode(from:p).code.isEmpty)
edit.serial = p.serial
edit.id = UUID()
precondition(edit.resolvingCode(from:p).code.isEmpty)
print("PASS stored access code restricted to same local record and serial")

func unit(_ n:Int) -> Printer {
    Printer(name:"Device \(n)",address:"10.3.1.\(n)",serial:"SYNTHETIC000\(n)",code:"TESTONLY")
}
let firstBatch = (1...3).map(unit)
let manualFourth = try unit(4).validated(in:firstBatch)
let initial = firstBatch+[manualFourth]
let epoch = Transfer.current()
let restored = try JSONDecoder().decode([Printer].self,from:JSONEncoder().encode(initial))
precondition(restored == initial)
let secondBatch = Transfer(issued:epoch,devices:(5...7).map(unit))
let seven = try secondBatch.merged(with:restored)
let ten = try Transfer(issued:epoch,devices:(8...10).map(unit)).merged(with:seven)
precondition(Array(ten.prefix(4)) == initial && ten.count == 10)
let repeated = try secondBatch.merged(with:ten)
precondition(repeated == ten)
var updated = unit(4)
updated.name = "Ignore this"
updated.address = "10.3.1.20"
let merged = try Transfer(issued:epoch,devices:[updated]).merged(with:ten)
precondition(merged[3].name == manualFourth.name && merged[3].id == manualFourth.id && merged[3].address == updated.address)
updated.address = ten[1].address
reject { _ = try Transfer(issued:epoch,devices:[updated]).merged(with:ten) }
reject { _ = try Transfer(issued:epoch,devices:initial).merged(with:[]) }
reject { _ = try Transfer(issued:epoch,devices:[updated,updated]).merged(with:ten) }
precondition(ten[3] == manualFourth)
print("PASS fourth manual entry, 10 devices, multi-batch import, serialization, idempotency, conflict rollback")

func syntheticEntry(_ i:Int) -> LiveEntry {
    LiveEntry(name:String(format:"%02d 号机",i),model:"H2D Pro",sn:unit(i).serial,ip:unit(i).address,code:"TEST1234")
}
let incoming = (4...19).map(syntheticEntry)
let plan = try LiveBatch(incoming,saved:initial,local:{$0.hasPrefix("10.3.1.")})
var simulatedStore = initial
try plan.persist {simulatedStore=$0}
precondition(simulatedStore.count == 19 && Array(simulatedStore.prefix(4)) == initial)
precondition(simulatedStore.last?.name == "19 号机" && simulatedStore.last?.model == "H2D Pro")
let retryPlan = try LiveBatch(incoming,saved:simulatedStore,local:{_ in true})
try retryPlan.persist {_ in fatalError("unexpected duplicate write")}
try plan.rollback {simulatedStore=$0}
precondition(simulatedStore == initial)
reject {try plan.persist {_ in throw Problem("synthetic write failure")}}
reject {_ = try LiveBatch(incoming,saved:initial,local:{_ in false})}
reject {_ = try LiveBatch(incoming + [syntheticEntry(20)],saved:[],local:{_ in true})}
let conflictEntry = LiveEntry(name:"20 号机",model:"H2D Pro",sn:unit(20).serial,ip:unit(1).address,code:"TEST1234")
reject {_ = try LiveBatch([syntheticEntry(6),conflictEntry],saved:initial,local:{_ in true})}
reject {_ = try LiveBatch([incoming[0],incoming[0]],saved:initial,local:{_ in true})}
precondition(simulatedStore == initial)
print("PASS live import 16 entries, preserve prior keys, repeated SN, subnet, conflict, write failure and rollback")
