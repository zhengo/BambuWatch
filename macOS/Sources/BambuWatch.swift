import AppKit
import SwiftUI
import UserNotifications

@main
@MainActor
final class BambuWatch: NSObject, NSApplicationDelegate, NSPopoverDelegate, UNUserNotificationCenterDelegate {
    private let monitor = Monitor()
    private let popover = NSPopover()
    private var item: NSStatusItem!
    private var toggles = 0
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
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.65) { self.verifyEntry() }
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
        if checking { toggles += 1 }
        if popover.isShown { popover.performClose(nil); return }
        guard let button = item.button else { return }
        if !checking { monitor.refreshPermission() }
        let panel = Panel(monitor: monitor, close: { [weak self] in self?.popover.performClose(nil) },
                          checkOnly: checking)
        let controller = NSHostingController(rootView: panel)
        controller.sizingOptions = [.preferredContentSize]
        popover.contentViewController = controller
        let size = controller.view.fittingSize
        popover.contentSize = NSSize(width: 366, height: max(320, ceil(size.height)))
        popover.show(relativeTo: button.bounds, of: button, preferredEdge: .minY)
        popover.contentViewController?.view.window?.makeKey()
    }

    func popoverDidClose(_ notification: Notification) {
        popover.contentViewController = nil
    }

    // Launch the packaged executable via Launch Services and click its real status item.
    // This path never enters Monitor.start, the Keychain, notification permission or LAN.
    private func verifyEntry() {
        guard Bundle.main.bundleIdentifier == "org.bambuwatch.mac",
              Identity.anchors.count == 5, let button = item.button else { exit(3) }
        print("STATUS window=\(button.window != nil) width=\(Int(button.bounds.width))")
        fflush(stdout)
        button.performClick(nil)
        inspectMenu(open: true, attempts: 15)
    }

    private func inspectMenu(open: Bool, attempts: Int) {
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.2) {
            let view = self.popover.contentViewController?.view
            let size = view?.bounds.size ?? .zero
            let visible = view?.window?.isVisible == true
            let shown = self.popover.isShown
            let ready = open
                ? self.toggles == 1 && shown && visible && size.width > 300 && size.height > 200
                : self.toggles == 2 && !shown && view == nil
            if !ready && attempts > 0 {
                self.inspectMenu(open: open, attempts: attempts - 1)
                return
            }
            print("MENU clicks=\(self.toggles) shown=\(shown) visible=\(visible) size=\(Int(size.width))x\(Int(size.height))")
            fflush(stdout)
            guard ready else { exit(open ? 4 : 5) }
            if open {
                self.item.button?.performClick(nil)
                self.inspectMenu(open: false, attempts: 15)
            } else {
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
