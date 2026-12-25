import SwiftUI

struct MachineCard: View {
    let machine: Machine
    let watch: () -> Void
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        VStack(spacing: 10) {
            NavigationLink(value: machine.id) {
                HStack(spacing: 16) {
                    if !typeSize.isAccessibilitySize {
                        Image(machine.illustration)
                            .resizable().scaledToFit().frame(width: 82)
                            .opacity((machine.link == .live) ? 1 : 0.62)
                            .accessibilityHidden(true)
                    }
                    VStack(alignment: .leading, spacing: 10) {
                        let layout = typeSize.isAccessibilitySize
                            ? AnyLayout(VStackLayout(alignment: .leading, spacing: 6))
                            : AnyLayout(HStackLayout(spacing: 6))
                        layout {
                            Text(machine.name).font(.headline)
                            if !typeSize.isAccessibilitySize { Spacer(minLength: 0) }
                            StatusLabel(machine: machine)
                        }
                        layout {
                            Text(machine.progress)
                                .font(.system(.title, design: .rounded, weight: .bold))
                                .monospacedDigit()
                                .foregroundStyle((machine.link == .live) ? Color.primary : Color.secondary)
                            if !typeSize.isAccessibilitySize { Spacer(minLength: 0) }
                            Text(machine.note)
                                .font(.subheadline).foregroundStyle(.secondary)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                        ProgressView(value: Double(machine.data.percent ?? 0), total: 100)
                            .tint(machine.tint).accessibilityHidden(true)
                    }
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityHint("查看层数、喷嘴和热床温度")
            .accessibilityIdentifier("machine-\(machine.id)")
            Divider()
            ViewThatFits(in: .horizontal) {
                HStack {
                    lastUpdate.fixedSize()
                    Spacer(minLength: 4)
                    actions.fixedSize()
                }
                VStack(alignment: .leading) {
                    lastUpdate
                    actions
                }
            }
        }
        .padding(.horizontal, 17).padding(.top, 17).padding(.bottom, 7)
        .background(Color(uiColor: .secondarySystemGroupedBackground),
                    in: RoundedRectangle(cornerRadius: 26, style: .continuous))
    }

    private var lastUpdate: some View {
        Label(machine.updated, systemImage: "clock")
            .monospacedDigit().font(.caption).foregroundStyle(.secondary)
            .accessibilityLabel("上次更新 \(machine.updated)")
    }

    private var actions: some View {
        HStack(spacing: 14) {
            NavigationLink(value: machine.id) {
                Text("详情").frame(minWidth: 44, minHeight: 44)
            }
            .foregroundStyle(.secondary)
            .accessibilityLabel("\(machine.name)详情")
            Button(action: watch) {
                Label("查看画面",
                      systemImage: "video.fill")
                    .padding(.horizontal, 12).padding(.vertical, 8)
                    .background(Color.accentColor.opacity(0.1), in: Capsule())
                    .frame(minHeight: 44)
            }
            .foregroundStyle((machine.link == .live) ? Color(uiColor: .label) : Color.secondary)

            .accessibilityIdentifier("watch-\(machine.id)")
        }
        .font(.subheadline.weight(.medium))
    }
}

struct ProgressDial: View {
    let machine: Machine
    var body: some View {
        ZStack {
            Circle().stroke(machine.tint.opacity(0.14), lineWidth: 13)
            Circle().trim(from: 0, to: CGFloat(machine.data.percent ?? 0) / 100)
                .stroke(machine.tint.gradient, style: StrokeStyle(lineWidth: 13, lineCap: .round))
                .rotationEffect(.degrees(-90))
            Image(machine.illustration)
                .resizable().scaledToFit().padding(25)
                .opacity((machine.link == .live) ? 1 : 0.65)
        }
        .aspectRatio(1, contentMode: .fit)
        .frame(width: 145, height: 145)
        .padding(7)
        .accessibilityHidden(true)
    }
}

struct MachineDetail: View {
    let machine: Machine
    let watch: () -> Void
    @Environment(\.dynamicTypeSize) private var typeSize
    private let fields = ["左喷嘴", "右喷嘴", "热床", "腔体"]
    private let symbols = ["thermometer.medium", "thermometer.medium", "square.stack.3d.up.fill", "cube.fill"]

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 18) {
                HStack {
                    Label("局域网只读",systemImage:"lock.shield").font(.footnote)
                    Spacer()
                    StatusLabel(machine: machine)
                }
                if let warning = machine.warning {
                    Label(warning, systemImage: "exclamationmark.triangle.fill")
                        .font(.subheadline)
                        .padding(16)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(machine.tint.opacity(0.12), in: RoundedRectangle(cornerRadius: 18))
                }
                VStack(spacing: 16) {
                    ViewThatFits(in: .horizontal) {
                        HStack(spacing: 20) {
                            ProgressDial(machine: machine)
                            readings.fixedSize()
                        }
                        VStack(spacing: 18) {
                            ProgressDial(machine: machine)
                            readings
                        }
                    }
                    Divider()
                    HStack {
                        Text(machine.model)
                        Spacer()
                        Text("上次更新 \(machine.updated)")
                    }
                    .font(.footnote).foregroundStyle(.secondary)
                }
                .padding(18)
                .background(Color(uiColor: .secondarySystemGroupedBackground),
                            in: RoundedRectangle(cornerRadius: 26))
                Text((machine.link == .live) ? "温度" : "上次温度")
                    .font(.title2.bold()).padding(.leading, 4)
                LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 12),
                                        count: typeSize.isAccessibilitySize ? 1 : 2), spacing: 12) {
                    ForEach(fields.indices, id: \.self) { i in
                        VStack(alignment: .leading, spacing: 9) {
                            Label(fields[i], systemImage: symbols[i])
                                .foregroundStyle(.secondary).font(.subheadline)
                            Text(machine.data.temps[[1,0,2,3][i]].map { "\($0) °C" } ?? "—")
                                .font(.system(.title2, design: .rounded, weight: .semibold))
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(16)
                        .background(Color(uiColor: .secondarySystemGroupedBackground),
                                    in: RoundedRectangle(cornerRadius: 20))
                        .accessibilityElement(children: .combine)
                    }
                }
                if let value = machine.data.temps[4], machine.data.temps[0] == nil && machine.data.temps[1] == nil {
                    Text("喷嘴（未区分左右）  \(value) °C")
                }
                if !machine.data.notices.isEmpty {
                    Text(machine.link == .live ? "保养与信息" : "上次保养与信息").font(.headline)
                    ForEach(machine.data.notices,id: \.self) { notice in
                        Label(notice,systemImage:"info.circle").font(.subheadline).foregroundStyle(.secondary)
                    }
                }
                MainAction(title: "查看画面",
                           icon: "video.fill", action: watch)

            }
            .padding(16)
            .frame(maxWidth: 620)
            .frame(maxWidth: .infinity)
        }
        .background(Color(uiColor: .systemGroupedBackground))
        .navigationTitle(machine.name)
        .navigationBarTitleDisplayMode(.inline)
    }

    private var readings: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text((machine.link == .live) ? "打印进度" : "上次进度")
                .font(.subheadline).foregroundStyle(.secondary)
            Text(machine.progress)
                .font(.system(.largeTitle, design: .rounded, weight: .bold))
            Text("层数  \(machine.data.layer.map(String.init) ?? "—") / \(machine.data.total.map(String.init) ?? "—")").font(.subheadline)
            Text((machine.link == .live) ? machine.note : "剩余时间未知")
                .font(.footnote).foregroundStyle(.secondary)
        }
    }
}
