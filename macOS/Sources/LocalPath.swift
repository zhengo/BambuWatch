import Darwin
import Foundation
import Network

// Pin each socket to a physical LAN interface. A private VPN route alone is not a LAN.
final class LocalPath {
    private static let lock = NSLock()
    private static var interfaces = [NWInterface]()
    private let monitor = NWPathMonitor()

    func start(changed: @escaping () -> Void) {
        monitor.pathUpdateHandler = { path in
            let available = path.availableInterfaces.filter { nic in
                (nic.type == .wifi || nic.type == .wiredEthernet) && nic.name.hasPrefix("en")
            }
            Self.lock.withLock { Self.interfaces = available }
            DispatchQueue.main.async { changed() }
        }
        monitor.start(queue: DispatchQueue(label: "BambuWatch.network"))
    }

    func stop() { monitor.cancel() }

    static func onSubnet(_ target: UInt32, local: UInt32, mask: UInt32) -> Bool {
        let hostMask = ~mask
        return mask != 0 && (hostMask & (hostMask &+ 1)) == 0 &&
            target != local && (target & mask) == (local & mask) &&
            (target & hostMask) != 0 && (target & hostMask) != hostMask
    }

    static func interface(for address: String) -> NWInterface? {
        var target = in_addr()
        guard Printer.local(address), inet_pton(AF_INET, address, &target) == 1 else { return nil }
        var list: UnsafeMutablePointer<ifaddrs>?
        guard getifaddrs(&list) == 0, let first = list else { return nil }
        defer { freeifaddrs(first) }
        let candidates = lock.withLock { interfaces }
        var cursor: UnsafeMutablePointer<ifaddrs>? = first
        var selected: NWInterface?
        while let node = cursor {
            let entry = node.pointee
            cursor = entry.ifa_next
            guard let addr = entry.ifa_addr, let mask = entry.ifa_netmask,
                  addr.pointee.sa_family == sa_family_t(AF_INET),
                  entry.ifa_flags & UInt32(IFF_UP) != 0,
                  entry.ifa_flags & UInt32(IFF_LOOPBACK | IFF_POINTOPOINT) == 0,
                  let nic = candidates.first(where: { $0.name == String(cString: entry.ifa_name) })
            else { continue }
            let local = UnsafeRawPointer(addr).assumingMemoryBound(to: sockaddr_in.self).pointee.sin_addr
            let net = UnsafeRawPointer(mask).assumingMemoryBound(to: sockaddr_in.self).pointee.sin_addr
            if onSubnet(UInt32(bigEndian: target.s_addr), local: UInt32(bigEndian: local.s_addr),
                        mask: UInt32(bigEndian: net.s_addr)) {
                if let selected, selected.name != nic.name { return nil }
                selected = nic
            }
        }
        return selected
    }
}
