import Foundation

struct MonitorRow: Identifiable {
    let id: UUID
    let name: String
    var link: LinkState = .connecting
    var reading = Reading()
    private var lastIssue: String?
    private var running = false

    init(id: UUID, name: String) {
        self.id = id
        self.name = name
    }

    var live: Bool { link == .live }
    var title: String {
        if live { return reading.title }
        return link == .wifi ? "等待局域网" : link.rawValue
    }
    var problem: String? {
        if live { return reading.title == "已取消" ? nil : reading.issue }
        switch link {
        case .connecting, .waiting: return lastIssue
        case .auth, .denied, .trust: return link.hint
        case .stale, .offline, .malformed, .wifi:
            return running ? "任务进行中，打印机上报已中断" : nil
        default: return nil
        }
    }
    var hint: String {
        if let problem { return problem }
        if link == .wifi { return "需在同一 Wi-Fi 或有线子网，检查是否有重复路由。" }
        if !live { return link.hint ?? "等待打印机上报状态" }
        if let minutes = reading.minutes {
            return Self.duration(minutes)
        }
        if let service = reading.notices.first { return service }
        return reading.state == "RUNNING" ? "剩余时间估算中" : "暂无剩余时间"
    }
    static func duration(_ value: Int) -> String {
        if value == 0 { return "剩余不足 1 分钟" }
        let hours = value / 60, minutes = value % 60
        return "剩余 " + (hours > 0 ? "\(hours) 小时" : "") +
            (minutes != 0 ? (hours > 0 ? " " : "") + "\(minutes) 分钟" : "")
    }

    // Reconnection alone does not resolve an incident. Only fresh printer data can re-arm it.
    mutating func update(_ state: LinkState, _ data: Reading?) -> String? {
        link = state
        if let data, live {
            reading = data
            running = ["RUNNING", "SLICING", "PREPARE"].contains(data.state) && data.title != "已取消"
        }
        guard let issue = problem else {
            if live { lastIssue = nil }
            return nil
        }
        guard lastIssue != issue else { return nil }
        lastIssue = issue
        return issue
    }
}
