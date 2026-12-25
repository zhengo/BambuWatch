import Foundation

// Synthetic input only. No scanner, network, persistent storage or Keychain.
let t = Int(Date().timeIntervalSince1970)
func check(_ mode:String,_ issued:Int)->Bool {
    let mock: [String:Any] = ["v":1,"mode":mode,"issued":issued,"host":"192.168.17.2","port":50321,
        "sid":String(repeating:"1",count:32),"token":String(repeating:"2",count:64),
        "pin":String(repeating:"3",count:64)]
    let bytes = Array(("PD3:"+(try! JSONSerialization.data(withJSONObject:mock)).base64EncodedString()).utf8)
    return pd3_check(bytes,bytes.count)==1
}
precondition(check("mock",t))
precondition(!check("real",t))
precondition(!check("mock",t-120))
var output = [UInt8](repeating:0,count:8)
precondition(pd3_demo(&output)==1)
precondition(output.allSatisfy { "0123456789ABCDEF".utf8.contains($0) })
print("PASS Swift/Rust offline PD3 scan and synthetic TLS grant")

// Exercise the same network-facing FFI without connecting to an endpoint.
let mock:[String:Any] = ["v":1,"mode":"mock","issued":t,"host":"192.168.17.2","port":50321,
    "sid":String(repeating:"5",count:32),"token":String(repeating:"6",count:64),"pin":String(repeating:"7",count:64)]
let testQR=Array(("PD3:"+(try! JSONSerialization.data(withJSONObject:mock)).base64EncodedString()).utf8)
var endpoint=[UInt8](repeating:0,count:7)
let session=pd3_new(testQR,testQR.count,0,&endpoint)!
defer { pd3_drop(session) }
precondition(Array(endpoint.prefix(4))==[192,168,17,2] && Int(endpoint[4])*256+Int(endpoint[5])==50321)
precondition(pd3_new(testQR,testQR.count,0,&endpoint)==nil)
var bytes=[UInt8](repeating:0,count:65536)
let n=pd3_step(session,nil,0,&bytes,bytes.count)
let state=try! JSONSerialization.jsonObject(with:Data(bytes.prefix(n))) as! [String:Any]
precondition(state["stage"] as? String=="tls" && state["display"] as? String=="")
let hello=Data(base64Encoded:state["wire"] as! String)!
precondition(hello.first==22 && hello.range(of:Data(String(repeating:"6",count:64).utf8))==nil)
print("PASS one-use mock session, endpoint, TLS ClientHello only, no socket")

var candidate=mock
candidate["sid"]=String(repeating:"9",count:32)
func invite(_ source:[String:Any])->[UInt8] {
    Array(("PD3:"+(try! JSONSerialization.data(withJSONObject:source)).base64EncodedString()).utf8)
}
let fake=invite(candidate)
precondition(pd3_live_new(fake,fake.count,&endpoint)==nil)
candidate["mode"]="live"
let live=invite(candidate)
precondition(pd3_new(live,live.count,0,&endpoint)==nil)
let livePointer=pd3_live_new(live,live.count,&endpoint)!
defer {pd3_drop(livePointer)}
precondition(pd3_live_new(live,live.count,&endpoint)==nil)
precondition(pd3_live_take(livePointer,&bytes,bytes.count)==0)
precondition(pd3_live_finish(livePointer,1,&bytes,bytes.count)==0)
print("PASS live/mock isolation, single use and no early grant or receipt")
