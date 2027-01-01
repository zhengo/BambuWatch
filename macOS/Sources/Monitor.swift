import AppKit
import Combine
import UserNotifications

@MainActor
final class Monitor: ObservableObject {
    @Published private(set) var rows = [MonitorRow]()
    @Published private(set) var storageError: String?
    @Published private(set) var notificationState: UNAuthorizationStatus = .notDetermined
    @Published private(set) var notificationError = false
    var didChange: (() -> Void)?
    private var devices = [Printer]()
    private var channels = [UUID: Reports]()
    private var retries = [UUID: Task<Void, Never>]()
    private var delays = [UUID: Int]()
    private var active = false
    private var path: LocalPath?

    func start() {
        guard path == nil else { return }
        do {
            devices = try Vault.read()
            storageError = nil
        } catch {
            storageError = "钥匙串暂不可用。请解锁后重试，原有设备不会被覆盖。"
            didChange?()
            return
        }
        rows = devices.map { MonitorRow(id: $0.id, name: $0.name) }
        active = true
        refreshPermission()
        let observer = LocalPath()
        path = observer
        observer.start { [weak self] in
            Task { @MainActor in self?.networkChanged() }
        }
        didChange?()
    }

    func stop() {
        active = false
        path?.stop()
        path = nil
        for device in devices { disconnect(device.id) }
        devices.removeAll()
        rows.removeAll()
    }

    func editor(_ id: UUID?) -> Printer {
        guard var existing = devices.first(where: { $0.id == id }) else {
            return Printer(name: "\(devices.count + 1) 号机")
        }
        existing.code = ""
        return existing
    }

    func save(_ draft: Printer) throws {
        let previous = devices.first { $0.id == draft.id }
        let item = try draft.resolvingCode(from: previous).validated(in: devices)
        var updated = devices
        if let index = updated.firstIndex(where: { $0.id == item.id }) {
            updated[index] = item
        } else { updated.append(item) }
        try commit(updated)
        disconnect(item.id)
        let row = MonitorRow(id: item.id, name: item.name)
        if let index = rows.firstIndex(where: { $0.id == item.id }) {
            rows[index] = row
        } else { rows.append(row) }
        reconnect(item.id)
    }

    private func commit(_ next: [Printer]) throws {
        guard active, try Vault.read() == devices else {
            throw Problem("钥匙串记录已变化，请退出后重新打开竹哨。")
        }
        try Vault.write(next)
        devices = next
    }

    func remove(_ id: UUID) throws {
        try commit(devices.filter { $0.id != id })
        disconnect(id)
        rows.removeAll { $0.id == id }
        didChange?()
    }

    private func networkChanged() {
        guard active else { return }
        for row in rows where [.wifi, .connecting, .offline].contains(row.link) {
            reconnect(row.id)
        }
    }

    private func disconnect(_ id: UUID) {
        retries.removeValue(forKey: id)?.cancel()
        channels.removeValue(forKey: id)?.stop()
        delays[id] = nil
    }

    func reconnect(_ id: UUID) {
        disconnect(id)
        connect(id)
    }

    private func connect(_ id: UUID) {
        guard active, channels[id] == nil, let printer = devices.first(where: { $0.id == id }),
              let index = rows.firstIndex(where: { $0.id == id }) else { return }
        let stream = Reports(printer)
        channels[id] = stream
        _ = rows[index].update(.connecting, nil)
        didChange?()
        stream.notify = { [weak self, weak stream] state, data in
            Task { @MainActor in
                guard let self, let stream, self.channels[id] === stream else { return }
                if state == .live { self.delays[id] = nil }
                self.receive(id, state, data)
            }
        }
        stream.failed = { [weak self, weak stream] state in
            Task { @MainActor in
                guard let self, let stream, self.channels[id] === stream else { return }
                self.channels[id] = nil
                self.receive(id, state, nil)
                guard ![.trust, .auth, .denied].contains(state) else { return }
                let seconds = min(60, 2 * (self.delays[id] ?? 1))
                self.delays[id] = seconds
                self.retries[id] = Task { @MainActor [weak self] in
                    do { try await Task.sleep(for: .seconds(seconds)) } catch { return }
                    guard !Task.isCancelled else { return }
                    self?.retries[id] = nil
                    self?.connect(id)
                }
            }
        }
        stream.open(port: 8883)
    }

    private func receive(_ id: UUID, _ state: LinkState, _ reading: Reading?) {
        guard let i = rows.firstIndex(where: { $0.id == id }) else { return }
        if let issue = rows[i].update(state, reading) {
            // Do not place user-defined names, files or network identifiers on the lock screen.
            let summary = issue.split(separator: "\n").prefix(2).joined(separator: " · ")
            notify("竹哨 · 列表第 \(i + 1) 台", summary)
        }
        didChange?()
    }

    func refreshPermission() {
        UNUserNotificationCenter.current().getNotificationSettings { [weak self] settings in
            Task { @MainActor in self?.notificationState = settings.authorizationStatus }
        }
    }

    func enableNotifications() {
        if notificationState == .denied {
            if let url = URL(string: "x-apple.systempreferences:com.apple.Notifications-Settings.extension") {
                NSWorkspace.shared.open(url)
            }
            return
        }
        UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound]) { [weak self] _, error in
            Task { @MainActor in
                self?.notificationError = error != nil
                self?.refreshPermission()
            }
        }
    }

    private func notify(_ title: String, _ text: String) {
        guard notificationState == .authorized || notificationState == .provisional else { return }
        let content = UNMutableNotificationContent()
        content.title = title
        content.body = text
        content.sound = .default
        let request = UNNotificationRequest(identifier: UUID().uuidString, content: content, trigger: nil)
        UNUserNotificationCenter.current().add(request) { [weak self] error in
            Task { @MainActor in self?.notificationError = error != nil }
        }
    }
}
