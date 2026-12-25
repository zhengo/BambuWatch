import Foundation
import Network
import Darwin

@main struct ScanRegression {
    @MainActor static func main() {
        testSubnets()
        let fleet = Fleet() // never activated
        let client = PD3Client()
        var route = ScanRoute.form
        var starts = 0
        var addresses = 0
        func deliver(_ id:UUID,_ text:String?,active:Bool=true) {
            route.receive(text,id:id,active:active,connect:{ qr in
                starts += 1
                client.start(qr,fleet:fleet)
            },fill:{addresses = $0.count})
        }
        let first = UUID(),retry = UUID()
        route = .camera(first)
        deliver(first,"PD3:invalid")
        guard case .live = route, !client.busy, !client.message.isEmpty else {fatalError()}
        client.stop("")
        route = .camera(retry)
        deliver(first,nil)
        guard case .camera(let id,_) = route,id == retry else {fatalError()}
        let fixture:[String:Any] = ["v":1,"mode":"live","host":"192.168.17.2","port":50001,
            "issued":Int(Date().timeIntervalSince1970),"sid":String(repeating:"a",count:32),
            "token":String(repeating:"b",count:64),"pin":String(repeating:"c",count:64)]
        let qr="PD3:"+(try! JSONSerialization.data(withJSONObject:fixture)).base64EncodedString()
        deliver(retry,qr)
        deliver(retry,qr)
        guard case .live = route,client.busy,!client.message.isEmpty,
              client.stage=="检查 Wi-Fi 和子网",starts==2 else {fatalError()}
        route.interrupt(background:false)
        client.stop("授权中断")
        guard case .live = route,!client.busy,!client.message.isEmpty else {fatalError()}
        route = .camera(first)
        route = .camera(first,offlineOnly:true)
        deliver(first,qr)
        guard case .failure = route, starts == 2 else {fatalError()}
        route = .camera(first,offlineOnly:true)
        deliver(first,"PD2:synthetic")
        guard case .password = route,starts==2 else {fatalError()}
        route.interrupt(background:true)
        guard case .form = route else {fatalError()}
        route = .camera(retry)
        deliver(retry,#"PD1:{"devices":[{"name":"Synthetic","sn":"SYNTHETIC0001","ip":"10.0.0.2"}]}"#)
        guard case .addresses = route,addresses==1 else {fatalError()}
        for invalid:String? in [nil,"bad qr",String(repeating:"x",count:4097)] {
            route = .camera(first)
            deliver(first,invalid)
            guard case .failure(let reason) = route,!reason.isEmpty else {fatalError()}
        }
        route = .camera(first)
        deliver(first,qr,active:false)
        guard case .failure = route,starts==2 else {fatalError()}
        route = .form
        deliver(first,qr)
        guard case .form = route, starts==2 else {fatalError()}
        print("PASS iOS scanner routing, live start before network, PD2 prompt, PD1 address form, stale/duplicate callback, cancel, failure, retry and interruption")
    }
}

extension ScanRegression {
    static func testSubnets() {
        // Fill Darwin address structures from wire octets, without querying interfaces.
        func read(_ raw:[UInt8],mask:Bool=false,short:Bool=false) -> UInt32? {
            var value=sockaddr_in()
            value.sin_family=sa_family_t(short ? AF_UNSPEC : AF_INET)
            value.sin_len=UInt8(short ? 7 : MemoryLayout<sockaddr_in>.size)
            withUnsafeMutableBytes(of:&value.sin_addr){$0.copyBytes(from:raw)}
            return withUnsafePointer(to:&value) {
                $0.withMemoryRebound(to:sockaddr.self,capacity:1){Subnet.word($0,mask:mask)}
            }
        }
        let addr=read([10,8,13,21])!
        let mask=read([255,255,252,0],mask:true)!
        precondition(addr == 0x0A080D15 && mask == 0xfffffc00)
        precondition(read([255,255,252,0],mask:true,short:true)==mask)
        let wifi=Subnet(addr:addr,mask:mask,index:4)
        let narrow=Subnet(addr:addr,mask:0xffffff00,index:4)
        let spare=Subnet(addr:0xc0a80204,mask:0xffffff00,index:6)
        let overlap=Subnet(addr:addr+1,mask:mask,index:6)
        let other=Subnet(addr:0xa9fe0001,mask:0xffff0000,index:7)
        let malformed=Subnet(addr:addr,mask:0xff00ff00,index:4)
        func gate(_ rows:Set<Subnet>,_ ip:String="10.8.15.20",ready:Bool=true,
                  denied:Bool=false,tunnel:Bool=false)->PairingPath {
            PairingPath.evaluate(target:.hostPort(host:.ipv4(IPv4Address(ip)!),port:50123),
                                 ready:ready,denied:denied,tunnel:tunnel,rows:rows)
        }
        precondition(gate([wifi],ready:false) == .waiting)
        precondition(gate([]) == .missingIPv4)
        precondition(gate([other]) == .nonPrivate)
        precondition(gate([malformed]) == .invalidMask)
        precondition(gate([wifi],denied:true) == .denied)
        precondition(gate([wifi],tunnel:true) == .tunnel)
        precondition(gate([wifi,spare,other]) == .selected(wifi))
        precondition(gate([wifi,overlap]) == .ambiguous)
        precondition(gate([wifi,narrow]) == .ambiguous)
        precondition(gate([wifi]) == .selected(wifi))
        precondition(gate([narrow]) == .outside)
        precondition(gate([narrow],"10.8.13.2") == .selected(narrow))
        for ip in ["10.8.12.1","10.8.13.255","10.8.14.0","10.8.15.254"] {
            precondition(gate([wifi],ip) == .selected(wifi))
        }
        for ip in ["10.8.11.255","10.8.16.1"] {
            precondition(gate([wifi],ip) == .outside)
        }
        for ip in ["10.8.12.0","10.8.15.255","10.8.13.21","203.0.113.11"] {
            precondition(gate([wifi],ip) == .invalidHost)
        }
        precondition(Printer.local("172.31.255.1") && !Printer.local("172.32.0.1"))
        print("PASS Darwin byte order, compact mask, /22 boundaries across octets, /24 isolation, readiness, private IPv4, permission, tunnel, unique and ambiguous Wi-Fi")
    }
}
