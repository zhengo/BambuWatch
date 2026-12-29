import AppKit
import SwiftUI
import UserNotifications

@main
@MainActor
final class BambuWatch: NSObject, NSApplicationDelegate, NSPopoverDelegate, UNUserNotificationCenterDelegate {
    private let monitor = Monitor()
    private let popover = NSPopover()
    private var item: NSStatusItem!
    private let checking = CommandLine.arguments.contains("--check-menu")

    static func main() {
        let app = NSApplication.shared
        let delegate = BambuWatch()
        app.setActivationPolicy(.accessory)
        app.delegate = delegate
        withExtendedLifetime(delegate) { app.run() }
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        item = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
        guard let button = item.button else { exit(2) }
        button.target = self
        button.action = #selector(toggle)
        button.imagePosition = .imageLeading
        popover.behavior = .transient
        popover.animates = !checking
        popover.delegate = self
        monitor.didChange = { [weak self] in self?.updateIcon() }
        updateIcon()
        if checking {
            DispatchQueue.main.async { self.verifyEntry() }
        } else {
            UNUserNotificationCenter.current().delegate = self
            monitor.start()
        }
    }

    private func updateIcon() {
        let problems = monitor.rows.filter { $0.problem != nil }.count
        let live = monitor.rows.filter(\.live).count
        let total = monitor.rows.count
        let symbol = problems > 0 || monitor.storageError != nil ? "exclamationmark.triangle.fill" : "printer.fill"
        item.button?.image = NSImage(systemSymbolName: symbol, accessibilityDescription: "竹哨")
        item.button?.title = total == 0 ? " 竹哨" : (problems > 0 ? " \(problems)" : " \(live)/\(total)")
        item.button?.toolTip = "竹哨 · \(live)/\(total) 在线 · \(problems) 台需处理"
    }

    @objc private func toggle() {
        if popover.isShown { popover.performClose(nil); return }
        guard let button = item.button else { return }
        if !checking { monitor.refreshPermission() }
        let panel = Panel(monitor: monitor, close: { [weak self] in self?.popover.performClose(nil) },
                          checkOnly: checking)
        let controller = NSHostingController(rootView: panel)
        controller.sizingOptions = [.preferredContentSize]
        popover.contentViewController = controller
        NSApp.activate(ignoringOtherApps: true)
        popover.show(relativeTo: button.bounds, of: button, preferredEdge: .minY)
    }

    func popoverDidClose(_ notification: Notification) {
        popover.contentViewController = nil
    }

    // Launch the packaged executable via Launch Services and click its real status item.
    // This path never enters Monitor.start, the Keychain, notification permission or LAN.
    private func verifyEntry() {
        guard Bundle.main.bundleIdentifier == "org.bambuwatch.mac",
              Identity.anchors.count == 5, let button = item.button else { exit(3) }
        button.performClick(nil)
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.55) {
            guard self.popover.isShown, let view = self.popover.contentViewController?.view,
                  view.window?.isVisible == true, view.bounds.width > 300, view.bounds.height > 200 else { exit(4) }
            button.performClick(nil)
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.25) {
                guard !self.popover.isShown, self.popover.contentViewController == nil else { exit(5) }
                print("BAMBUWATCH_MENU_OK")
                fflush(stdout)
                NSApp.terminate(nil)
            }
        }
    }

    nonisolated func userNotificationCenter(_ center: UNUserNotificationCenter,
        willPresent notification: UNNotification,
        withCompletionHandler completionHandler: @escaping (UNNotificationPresentationOptions) -> Void) {
        completionHandler([.banner, .sound])
    }

    func applicationWillTerminate(_ notification: Notification) {
        monitor.stop()
        if let item { NSStatusBar.system.removeStatusItem(item) }
    }
}
