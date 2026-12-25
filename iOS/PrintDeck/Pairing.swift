import SwiftUI
import UIKit
import VisionKit
import AVFoundation

// One sheet owns both the scanner and the result. Stale delegate callbacks
// cannot dismiss a later scan or overwrite a result.
enum ScanRoute {
    case form, preparing(offlineOnly:Bool), camera(UUID, offlineOnly:Bool = false), live, password(String), addresses, failure(String)

    mutating func receive(_ text:String?, id:UUID, active:Bool,
                          connect:(String)->Void, fill:([Printer])->Void) {
        guard case .camera(let current,let offlineOnly) = self, current == id else {return}
        guard active else {self = .failure("扫码已中断，请重新扫描");return}
        guard let text, text.utf8.count <= 4096, text.utf8.count > 4 else {
            self = .failure("未能读取配对码，请检查相机权限或重新生成二维码");return
        }
        if offlineOnly && !text.hasPrefix("PD2:") {
            self = .failure("此入口仅接收 PD2。请使用 Windows 配对助手生成离线加密码。")
            return
        }
        if text.hasPrefix("PD3:") {
            self = .live
            connect(text)
        } else if text.hasPrefix("PD2:") {
            self = .password(text)
        } else if let items = try? Importer.parse(text) {
            self = .addresses
            fill(items)
        } else {
            self = .failure("无法识别配对码，请扫描竹哨电脑端生成的二维码")
        }
    }

    mutating func interrupt(background:Bool) {
        if background { self = .form }
        else if case .camera = self { self = .failure("扫码中断，请重新扫描") }
    }
}

struct Pairing: View {
    enum Entry { case standard, manual, scan }
    let entry: Entry
    @ObservedObject var fleet: Fleet
    let existing: Printer?
    @Environment(\.dismiss) private var dismiss
    @Environment(\.scenePhase) private var phase
    @State private var drafts: [Printer]
    @State private var error: String?
    @State private var route: ScanRoute
    @State private var deleting = false
    @State private var paste = ""
    @State private var expanded = false
    @State private var password = ""
    @State private var transfer: Transfer?
    @State private var busy = false
    @State private var session = UUID()
    @StateObject private var live = PD3Client()
    @State private var began: ContinuousClock.Instant?
    init(fleet: Fleet, existing: Printer?, entry: Entry = .standard) {
        self.entry = entry
        _route = State(initialValue: entry == .scan ? .preparing(offlineOnly:false) : .form)
        self.fleet = fleet; self.existing = existing
        var item = existing ?? Printer()
        item.code = ""
        _drafts = State(initialValue:[item])
    }
    var body: some View {
        NavigationStack {
            if case .preparing(let offlineOnly) = route {
                ProgressView("正在准备相机…")
                    .navigationTitle("扫码导入")
                    .navigationBarTitleDisplayMode(.inline)
                    .toolbar { ToolbarItem(placement:.cancellationAction) {
                        Button("取消扫码", action: cancelScan)
                    } }
                    .task(id: phase) { await prepareCamera(offlineOnly: offlineOnly) }
            } else if case .camera(let id,let offlineOnly) = route {
                Scanner(prompt: offlineOnly ? "将离线加密码放入框内" : "将电脑的导入二维码放入框内") { text in
                    route.receive(text,id:id,active:phase == .active,connect:{ qr in
                        live.start(qr,fleet:fleet)
                    },fill:{ drafts = $0 })
                    switch route {
                    case .password: began = .now; Diagnostics.record(.pd2)
                    case .addresses: Diagnostics.record(.pd1)
                    case .failure: Diagnostics.record(text == nil ? .camera : .badQR)
                    default: break
                    }
                }
                .id(id)
                .navigationTitle(offlineOnly ? "扫描离线加密码 · PD2" : "扫描配对二维码")
                .navigationBarTitleDisplayMode(.inline)
                .toolbar { ToolbarItem(placement:.cancellationAction) {
                    Button("取消扫码", action: cancelScan)
                } }
            } else {
                results
            }
        }
        .opacity(phase == .active ? 1 : 0)
        .onDisappear { clear() }
        .onChange(of:phase) { _,state in
            guard state != .active else {return}
            if case .camera = route {Diagnostics.record(.interrupted)}
            route.interrupt(background:state == .background)
            if live.busy { live.stop("配对已暂停。如果刚允许本地网络访问，请在电脑生成新码并重新扫描。",event:.interrupted) }
            if state == .background { clear() }
        }
        .task {
            while !Task.isCancelled {
                do { try await Task.sleep(for:.seconds(1)) } catch { return }
                if let began, Channel.seconds(began) >= 300 || (transfer.map{ $0.issued < Transfer.current()-300 } ?? false) {
                    Diagnostics.record(.expired); clear(); route = .failure("配对已过期，请重新扫码")
                }
            }
        }
    }

    private var results:some View {
            Form {
                if case .failure(let reason) = route {
                    Section("扫码未完成") {
                        Text(reason)
                        Button("重新扫描",systemImage:"qrcode.viewfinder"){scan()}
                        offlineOption
                        Button("返回手动添加"){clear()}
                    }
                } else if case .live = route {
                    Section("从电脑导入 · PD3") {
                        Text(live.stage).font(.headline)
                        if live.busy {ProgressView()}
                        Text(live.message.isEmpty ? "正在处理扫码结果…" : live.message)
                        if live.busy && !live.display.isEmpty {Text("请核对手机标识，在电脑上点「允许」。无需输入口令。").font(.footnote)}
                        if !live.display.isEmpty {
                            LabeledContent("本次手机标识",value:live.display).font(.headline).monospaced()
                        }
                        if live.busy {
                            Label("剩余 \(live.left) 秒",systemImage:"timer").monospacedDigit()
                            Button("停止导入",role:.destructive){live.stop("已取消")}
                        } else {
                            Button("返回看板"){dismiss()}
                            Button("重新扫描或导入下一批"){scan()}
                            if live.stage != "导入完成" { offlineOption }
                            Button("返回手动添加"){clear()}
                        }
                    }
                } else if let transfer {
                    Section("核对设备") {
                        ForEach(transfer.devices) { p in
                            let old = fleet.matchedName(p.serial)
                            VStack(alignment:.leading,spacing:6) {
                                Text(old ?? p.name).font(.headline)
                                Text(p.address).monospacedDigit()
                                Text("序列号尾号 "+String(p.serial.suffix(4))).font(.footnote)
                                Text(old == nil ? "新增" : "将更新地址和访问码，保留原名称")
                                    .font(.subheadline).foregroundStyle(old == nil ? Color.teal : Color.orange)
                            }
                        }
                    }
                    Section {
                        Button("确认导入并连接") { commit(transfer) }.disabled(phase != .active)
                        Button("导入并扫描下一批") { commit(transfer,more:true) }.disabled(phase != .active)
                        Button("取消导入",role:.cancel){ clear() }
                    } footer: { Text("只更新上方列出的设备。确认后才保存到本机钥匙串。") }
                } else if case .password = route {
                    Section {
                        SecureField("12 位临时口令",text:$password)
                            .keyboardType(.asciiCapable).textInputAutocapitalization(.characters)
                        if busy { ProgressView("正在本机解密…") }
                        Button("解密并核对设备"){ decrypt() }.disabled(busy || password.isEmpty)
                        Button("重新扫描"){scan()}.disabled(busy)
                        Button("取消导入",role:.cancel){ clear() }
                    } header: { Text("离线加密导入 · PD2") }
                    footer: { Text("填写电脑上显示的临时口令，5 分钟内有效。无需逐台输入打印机访问码。") }
                } else {
                    if case .addresses = route {
                        Section("已读取旧版 PD1 地址") {
                            Text("请为下方设备填写 8 位访问码。")
                            Button("重新扫描"){scan()}
                        }
                    } else if existing == nil && entry == .standard { quick }
                    manual
                    if entry != .standard, case .form = route {
                        Section { legacyImport }
                    }
                }
                Section {
                    NavigationLink("隐私政策") {PrivacyPolicyView()}
                    Label("只读连接 · 拓竹专用证书校验",systemImage:"lock.shield")
                    Text("核验拓竹 CA、有效期和完整序列号。支持 H2D Pro 的 3650 天专用设备证书。")
                        .font(.footnote).foregroundStyle(.secondary)
                }
            }
            .autocorrectionDisabled().textInputAutocapitalization(.never)
            .privacySensitive()
            .navigationTitle(formTitle)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement:.cancellationAction){ Button(!live.busy && !live.message.isEmpty ? "完成" : "取消"){ clear(); dismiss() } } }
            .alert("无法完成",isPresented:Binding(get:{error != nil},set:{if !$0 {error = nil}})) {
                Button("好"){error = nil}
            } message: { Text(error ?? "") }
    }
    private var formTitle: String {
        if existing != nil { return "编辑打印机" }
        if case .form = route, transfer == nil {
            return entry == .standard ? "添加打印机" : "手动添加"
        }
        return "扫码导入"
    }
    @ViewBuilder private var offlineOption:some View {
        Button("改扫离线加密码",systemImage:"lock.rectangle"){scan(offlineOnly:true)}
        Text("在 Windows 配对助手中生成 PD2 离线加密码，扫码后输入电脑显示的 12 位临时口令。导入时无需连接电脑。查看状态和视频仍需公司 Wi-Fi 能直达打印机。")
            .font(.footnote).foregroundStyle(.secondary)
    }
    var quick: some View {
        Section {
            Button("扫描配对二维码",systemImage:"qrcode.viewfinder") { scan() }
            Button("扫描离线加密码（PD2）",systemImage:"lock.rectangle"){scan(offlineOnly:true)}
            legacyImport
        } footer: {
            Text("请连接受信任的公司 Wi-Fi，扫描电脑上的正式二维码。核对手机标识后，在电脑点一次「允许」即可导入。同序列号保留本机记录。旧版加密码仍需临时口令。")
        }
    }
    private var legacyImport: some View {
        DisclosureGroup("旧版配对文本",isExpanded:$expanded) {
            SecureField("PD1 或 PD2",text:$paste)
            Button("读取设备信息"){ load(paste) }
        }
    }
    @ViewBuilder var manual: some View {
        ForEach($drafts) { $p in
            Section {
                TextField("设备名称",text:$p.name)
                TextField("私有 IPv4 地址",text:$p.address).keyboardType(.numbersAndPunctuation)
                TextField("打印机序列号 SN",text:$p.serial).textInputAutocapitalization(.characters).keyboardType(.asciiCapable)
                SecureField(existing == nil ? "8 位访问码" : "留空沿用已存访问码",text:$p.code).keyboardType(.asciiCapable)
            } header: { Text(p.model ?? "H2D Pro") }
        }
        Section {
            Button(existing == nil ? "确认添加并连接" : "保存并重新连接") { save() }.disabled(phase != .active)
        } footer: {
            Text("访问码仅保存在本机钥匙串。编辑同一台设备时可留空。请允许本地网络访问。")
        }
        if existing != nil {
            Button("移除这台打印机",role:.destructive){ deleting = true }
                .confirmationDialog("同时删除本机配对信息？",isPresented:$deleting) {
                    Button("移除",role:.destructive){ save(remove:true) }
                }
        }
    }
    func clear() {
        live.stop("")
        route = .form; password = ""; paste = ""; transfer = nil; began = nil
        session = UUID(); busy = false; drafts = [Printer()]
    }
    private func cancelScan() {
        Diagnostics.record(.cancel)
        clear()
        if entry == .scan { dismiss() }
    }
    func scan(offlineOnly:Bool = false) {
        clear()
        route = .preparing(offlineOnly:offlineOnly)
    }
    @MainActor private func prepareCamera(offlineOnly:Bool) async {
        // Permission prompts can briefly deactivate the scene. Only the current
        // preparation task may open a scanner when the scene becomes active.
        guard phase == .active, !Task.isCancelled else { return }
        let request = session
        let supported = DataScannerViewController.isSupported
        var authorized = AVCaptureDevice.authorizationStatus(for:.video) == .authorized
        if supported && AVCaptureDevice.authorizationStatus(for:.video) == .notDetermined {
            authorized = await AVCaptureDevice.requestAccess(for:.video)
        }
        guard !Task.isCancelled, request == session, phase == .active,
              case .preparing = route else { return }
        guard supported, authorized, DataScannerViewController.isAvailable else {
            Diagnostics.record(.camera)
            route = .failure("相机不可用，请检查相机权限或手动填写")
            return
        }
        Diagnostics.record(.scan)
        route = .camera(UUID(),offlineOnly:offlineOnly)
    }
    func load(_ text: String) {
        paste = ""; expanded = false
        if text.hasPrefix("PD3:") {
            error = "正式配对码只能使用相机扫描"
            return
        }
        if text.hasPrefix("PD2:"), text.utf8.count <= 4096 {
            clear(); Diagnostics.record(.pd2); began = .now; route = .password(text); return
        }
        do {
            let items = try Importer.parse(text)
            drafts = items
        } catch { self.error = error.localizedDescription }
    }
    func decrypt() {
        guard case .password(let input) = route else {return}
        let token = session, secret = password
        password = ""; busy = true
        Task {
            let result = await Task.detached(priority:.userInitiated) {
                Result { try Transfer.decrypt(input,password:secret) }
            }.value
            guard session == token else { return }
            busy = false
            switch result {
            case .success(let value):
                Diagnostics.record(.decrypt)
                transfer = value; route = .form
            case .failure(let problem):
                Diagnostics.record(.decryptFail)
                if problem.localizedDescription.contains("过期") { clear() }
                error = problem.localizedDescription
            }
        }
    }
    func commit(_ value:Transfer,more:Bool = false) {
        Diagnostics.record(.save)
        do { try fleet.importConfirmed(value); Diagnostics.record(.offlineDone); clear(); if more { scan() } else { dismiss() } }
        catch { if (try? value.verify()) == nil { Diagnostics.record(.expired); clear() } else { Diagnostics.record(.saveFail) }; self.error = error.localizedDescription }
    }
    func save(remove: Bool = false) {
        do {
            try fleet.save(remove ? [] : drafts,deleting:remove ? existing?.id : nil)
            clear(); dismiss()
        } catch { self.error = error.localizedDescription }
    }
}

struct Scanner: UIViewControllerRepresentable {
    let prompt: String
    let finish: @MainActor (String?) -> Void

    func makeUIViewController(context: Context) -> CameraController {
        CameraController(prompt: prompt, finish: finish)
    }
    func updateUIViewController(_ controller: CameraController, context: Context) {}
    static func dismantleUIViewController(_ controller: CameraController, coordinator: ()) {
        controller.stop()
    }

    final class CameraController: UIViewController, DataScannerViewControllerDelegate {
        private let scanner = DataScannerViewController(
            recognizedDataTypes: [.barcode(symbologies: [.qr])],
            recognizesMultipleItems: false, isGuidanceEnabled: false, isHighlightingEnabled: false)
        private let mask = CAShapeLayer()
        private let outline = CAShapeLayer()
        private let corners = CAShapeLayer()
        private let hint = UILabel()
        private var aperture: UIBezierPath?
        private var finish: (@MainActor (String?) -> Void)?
        private var visible = false

        init(prompt: String, finish: @escaping @MainActor (String?) -> Void) {
            self.finish = finish
            super.init(nibName: nil, bundle: nil)
            hint.text = prompt
        }
        @available(*, unavailable)
        required init?(coder: NSCoder) { fatalError() }

        override func viewDidLoad() {
            super.viewDidLoad()
            view.backgroundColor = .black
            addChild(scanner)
            view.addSubview(scanner.view)
            scanner.didMove(toParent: self)
            scanner.delegate = self

            mask.fillRule = .evenOdd
            mask.fillColor = UIColor.black.withAlphaComponent(0.58).cgColor
            outline.fillColor = nil
            outline.strokeColor = UIColor.white.withAlphaComponent(0.68).cgColor
            outline.lineWidth = 1.5
            corners.fillColor = nil
            corners.strokeColor = UIColor(red: 0.36, green: 1, blue: 0.81, alpha: 1).cgColor
            corners.lineWidth = 4
            corners.lineCap = .round
            for layer in [mask, outline, corners] { view.layer.addSublayer(layer) }
            hint.textAlignment = .center
            hint.textColor = .white
            hint.font = .preferredFont(forTextStyle: .subheadline)
            hint.adjustsFontForContentSizeCategory = true
            hint.adjustsFontSizeToFitWidth = true
            hint.minimumScaleFactor = 0.5
            hint.isUserInteractionEnabled = false
            view.addSubview(hint)
        }

        override func viewDidLayoutSubviews() {
            super.viewDidLayoutSubviews()
            scanner.view.frame = view.bounds
            let safe = view.safeAreaLayoutGuide.layoutFrame
            let labelHeight = min(38, ceil(hint.font.lineHeight) + 4)
            let gap: CGFloat = safe.height < 340 ? 6 : 16
            let availableHeight = safe.height - 2 * (labelHeight + gap + 4)
            let side = floor(min(280, safe.width * 0.64, availableHeight * 0.84))
            guard side > 0 else { aperture = nil; return }
            // Leave room for the user's grip below the code and for navigation above it.
            let top = max(safe.minY + 20, safe.minY + safe.height * 0.38 - side / 2)
            let rect = CGRect(x: safe.midX - side / 2, y: top, width: side, height: side)
            let radius = min(24, side * 0.085)
            let hole = UIBezierPath(roundedRect: rect, cornerRadius: radius)
            let shade = UIBezierPath(rect: view.bounds)
            shade.append(hole)
            let marks = UIBezierPath()
            let length = side * 0.17
            for i in 0..<4 {
                let arm = UIBezierPath()
                arm.move(to: CGPoint(x: 0, y: length))
                arm.addLine(to: CGPoint(x: 0, y: radius))
                arm.addArc(withCenter: CGPoint(x: radius, y: radius), radius: radius,
                           startAngle: .pi, endAngle: 1.5 * .pi, clockwise: true)
                arm.addLine(to: CGPoint(x: length, y: 0))
                arm.apply(CGAffineTransform(translationX: rect.midX, y: rect.midY)
                    .rotated(by: CGFloat(i) * .pi / 2).translatedBy(x: -side / 2, y: -side / 2))
                marks.append(arm)
            }
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            for layer in [mask, outline, corners] { layer.frame = view.bounds }
            mask.path = shade.cgPath
            outline.path = hole.cgPath
            corners.path = marks.cgPath
            CATransaction.commit()
            hint.frame = CGRect(x: safe.minX + 12, y: rect.maxY + gap,
                                width: max(0, safe.width - 24), height: labelHeight)
            aperture = hole
            let roi = scanner.view.convert(rect, from: view)
            if scanner.regionOfInterest != roi { scanner.regionOfInterest = roi }
            startIfReady()
        }

        override func viewDidAppear(_ animated: Bool) {
            super.viewDidAppear(animated)
            visible = true
            startIfReady()
        }
        private func startIfReady() {
            guard visible, aperture != nil, finish != nil, !scanner.isScanning else { return }
            do { try scanner.startScanning() } catch { complete(nil) }
        }
        func stop() {
            visible = false
            finish = nil
            scanner.delegate = nil
            scanner.stopScanning()
        }
        private func complete(_ text: String?) {
            guard let callback = finish else { return }
            stop()
            DispatchQueue.main.async { callback(text) }
        }
        private func inspect(_ items: [RecognizedItem]) {
            guard visible, let aperture else { return }
            for case .barcode(let code) in items {
                let b = code.bounds
                // VisionKit's ROI is rectangular. Exclude its rounded-off corners too.
                guard [b.topLeft, b.topRight, b.bottomLeft, b.bottomRight].allSatisfy({
                    aperture.contains(view.convert($0, from: scanner.view))
                }), let text = code.payloadStringValue else { continue }
                complete(text)
                return
            }
        }
        func dataScanner(_ scanner: DataScannerViewController, didAdd items: [RecognizedItem],
                         allItems: [RecognizedItem]) { inspect(items) }
        func dataScanner(_ scanner: DataScannerViewController, didUpdate items: [RecognizedItem],
                         allItems: [RecognizedItem]) { inspect(items) }
        func dataScanner(_ scanner: DataScannerViewController,
                         becameUnavailableWithError error: DataScannerViewController.ScanningUnavailable) {
            complete(nil)
        }
    }
}
