import Foundation

@main
struct Checks {
    static func main() {
        precondition(MonitorRow.duration(0) == "剩余不足 1 分钟")
        precondition(MonitorRow.duration(60) == "剩余 1 小时")
        precondition(MonitorRow.duration(203) == "剩余 3 小时 23 分钟")
        let mask = UInt32.max << 8
        precondition(LocalPath.onSubnet(2, local: 1, mask: mask))
        for value: UInt32 in [0, 1, 255, 256] {
            precondition(!LocalPath.onSubnet(value, local: 1, mask: mask))
        }
        precondition(!LocalPath.onSubnet(2, local: 1, mask: 0))
        precondition(!LocalPath.onSubnet(2, local: 1, mask: mask ^ 512))
        print("Duration and subnet boundaries passed")
    }
}
