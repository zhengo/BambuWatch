import SwiftUI

struct MonitorView: View {
    @ObservedObject var fleet: Fleet
    @Environment(\.dismiss) private var dismiss
    @Environment(\.scenePhase) private var phase
    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(spacing:20) {
                    if let id = fleet.viewing, let m = fleet.machines.first(where:{$0.id == id}) {
                        Picker("设备",selection:Binding(get:{id},set:{ fleet.watch($0) })) {
                            ForEach(fleet.machines) { Text($0.name).tag($0.id) }
                        }.pickerStyle(.menu).frame(maxWidth:.infinity)
                        if phase == .active, let frame = fleet.frame {
                            Image(decorative:frame,scale:1).resizable().scaledToFit()
                                .clipShape(RoundedRectangle(cornerRadius:20)).privacySensitive()
                        } else {
                            ContentUnavailableView(fleet.message,systemImage:"video.slash").frame(minHeight:210)
                        }
                        HStack { Text(m.name).font(.headline); Spacer(); StatusLabel(machine:m) }
                        HStack { Text(m.progress).bold(); Spacer(); Text(m.note) }
                        if fleet.remaining > 0 {
                            Label(String(format:"%02d:%02d 后自动关闭",fleet.remaining/60,fleet.remaining%60),systemImage:"timer").monospacedDigit()
                            MainAction(title:"关闭画面",icon:"xmark"){ finish() }
                        } else {
                            MainAction(title:"重新查看",icon:"video.fill"){ fleet.watch(id) }
                        }
                    }
                }.padding()
            }
            .navigationTitle("实时画面").navigationBarTitleDisplayMode(.inline)
            .toolbar { Button("完成"){ finish() } }
        }.onDisappear { fleet.stopVideo() }
    }
    func finish() { fleet.stopVideo(); dismiss() }
}

// One owner per printer. SwiftUI recycling and rotation never open a socket.
@MainActor final class CameraTile:ObservableObject, Identifiable {
    let id:UUID
    @Published private(set) var frame:CGImage?
    @Published private(set) var failure:String?
    private var stream:Camera?
    private let budget=PreviewBudget()

    init(_ id:UUID) { self.id=id }
    func focus(_ id:UUID?) {
        budget.set(id == nil ? .tile : id == self.id ? .full : .hidden)
    }
    func open(_ printer:Printer,until deadline:ContinuousClock.Instant) {
        guard stream == nil, id == printer.id, deadline > .now else {return}
        failure=nil
        let camera=Camera(printer)
        stream=camera
        let budget=self.budget
        camera.decoder.budget=budget
        camera.decoder.output = { [weak self,weak camera] image in
            guard let camera else {budget.delivered();return}
            camera.lastFrame=camera.age
            DispatchQueue.main.async { [weak camera] in
                defer {budget.delivered()}
                guard let self,let camera,self.stream === camera,deadline > .now else {return}
                self.frame=image
            }
        }
        camera.failed = { [weak self,weak camera] state in
            DispatchQueue.main.async {
                guard let self,let camera,self.stream === camera else {return}
                self.stream=nil
                self.frame=nil
                if let event=DiagnosticEvent.link(state,video:true) {Diagnostics.record(event)}
                switch state {
                case .offline: self.failure="视频中断，请检查局域网实况权限"
                case .malformed: self.failure="视频格式或硬件解码异常"
                default: self.failure=state.hint ?? "连接已关闭"
                }
            }
        }
        camera.open(port:322)
    }
    func close() {
        let old=stream
        stream=nil
        frame=nil
        old?.stop()
    }
}

@MainActor final class VideoWall:ObservableObject {
    private(set) var tiles=[UUID:CameraTile]()
    @Published private(set) var remaining=0
    @Published private(set) var focused:UUID?
    private var deadline:ContinuousClock.Instant?
    private var timer:Task<Void,Never>?
    var running:Bool {deadline != nil}

    func start(_ printers:[Printer]) {
        guard !running,!printers.isEmpty else {return}
        let end=ContinuousClock.now.advanced(by:.seconds(120))
        deadline=end
        remaining=120
        for printer in printers where tiles[printer.id] == nil {
            let tile=CameraTile(printer.id)
            tiles[printer.id]=tile
            tile.open(printer,until:end)
        }
        timer=Task { [weak self] in
            while !Task.isCancelled,self?.deadline == end {
                let delta=ContinuousClock.now.duration(to:end)
                guard delta > .zero else {self?.stop();return}
                let value=Int(delta.components.seconds)+(delta.components.attoseconds>0 ? 1:0)
                if self?.remaining != value {self?.remaining=value}
                do {try await Task.sleep(for:min(.milliseconds(250),delta))} catch {return}
            }
        }
    }
    func focus(_ id:UUID?) {
        guard running else {return}
        focused=id
        for tile in tiles.values {tile.focus(id)}
    }
    func retry(_ printer:Printer) {
        guard let deadline, let tile=tiles[printer.id], tile.failure != nil else {return}
        tile.open(printer,until:deadline)
    }
    func stop() {
        guard running else {return}
        deadline=nil
        timer?.cancel();timer=nil
        for tile in tiles.values {tile.close()}
        tiles.removeAll()
        focused=nil
        remaining=0
    }
}

private enum MonitorPalette {
    static let ink=Color(red:0.05,green:0.21,blue:0.21)
    static let green=Color(red:0,green:0.40,blue:0.33)
    static let mint=Color(red:0.83,green:0.97,blue:0.92)
    static let ice=Color(red:0.94,green:0.98,blue:0.99)
}

// Maximize the usable 16:9 preview size, allowing scrolling rather than
// shrinking labels or interaction targets if the display fills up.
private struct MonitorLayout {
    let columns:Int
    let width:CGFloat
    init(size:CGSize,count:Int,largeText:Bool) {
        let total=max(1,count)
        let space=max(1,size.width-24)
        let gutter:CGFloat=12
        let minimum:CGFloat=largeText ? 285:158
        let limit=min(total,max(1,Int((space+gutter)/(minimum+gutter))))
        var best:CGFloat=0, choice=limit
        for n in 1...limit {
            let rows=CGFloat((total+n-1)/n)
            let cell=(space+gutter)/CGFloat(n)-gutter
            let fit=(size.height/rows-(largeText ? 86:56))*16/9
            let available=min(cell,fit)
            if available >= minimum && available > best {
                best=available
                choice=n
            }
        }
        columns=choice
        width=best>0 ? min(space,(best+gutter)*CGFloat(choice)-gutter) : space
    }
}

struct AllMonitors:View {
    @ObservedObject var fleet:Fleet
    @ObservedObject var wall:VideoWall
    let order:DeviceOrder
    @Environment(\.dismiss) private var dismiss
    @Environment(\.scenePhase) private var phase
    @State private var controls=true
    @Environment(\.dynamicTypeSize) private var typeSize

    var body:some View {
        ZStack {
            LinearGradient(colors:[MonitorPalette.mint,MonitorPalette.ice,Color.white],
                           startPoint:.topLeading,endPoint:.bottomTrailing).ignoresSafeArea()
            if phase == .active, wall.running {
                grid.opacity(wall.focused == nil ? 1:0)
                    .allowsHitTesting(wall.focused == nil)
                    .accessibilityHidden(wall.focused != nil)
                if let id=wall.focused,let tile=wall.tiles[id],
                   let machine=fleet.machines.first(where:{$0.id==id}) {
                    WallPicture(tile:tile,full:true,action:{controls.toggle()},retry:{fleet.retryTile(id)})
                        .ignoresSafeArea()
                    if controls || tile.failure != nil {
                        VStack {
                            toolbar(machine.name)
                            Spacer()
                        }
                    }
                }
            } else if phase == .active {
                VStack(spacing:20) {
                    BrandIcon(size:72)
                    Label("本次查看已满 2 分钟",systemImage:"timer").font(.headline)
                    MainAction(title:"重新查看全部",icon:"video.fill") {controls=true;fleet.watchAll()}
                    Button("关闭"){close()}.frame(minHeight:44)
                }.padding()
            }
        }
        .preferredColorScheme(.light)
        .foregroundStyle(MonitorPalette.ink)
        .tint(MonitorPalette.green)
        .statusBarHidden(wall.focused != nil)
        .onDisappear {wall.stop()}
    }
    private var grid:some View {
        VStack(spacing:0) {
            toolbar("全部监控")
            GeometryReader { geo in
                let layout=MonitorLayout(size:geo.size,count:fleet.machines.count,
                                         largeText:typeSize.isAccessibilitySize)
                ScrollView {
                    LazyVGrid(columns:Array(repeating:GridItem(.flexible(),spacing:12),
                                            count:layout.columns),spacing:12) {
                        ForEach(order.ordered(fleet.machines)) { machine in
                            if let tile=wall.tiles[machine.id] {
                                VStack(spacing:0) {
                                    WallPicture(tile:tile,full:false,action:{
                                        controls=true
                                        wall.focus(machine.id)
                                    },retry:{fleet.retryTile(machine.id)})
                                    .aspectRatio(16/9,contentMode:.fit)
                                    HStack(spacing:5) {
                                        Text(machine.name).font(.subheadline.bold()).lineLimit(1)
                                            .minimumScaleFactor(0.8)
                                        Spacer(minLength:0)
                                        Circle().fill(machine.tint).frame(width:6,height:6)
                                        Text(machine.status).font(.caption).foregroundStyle(.secondary)
                                            .fixedSize(horizontal:true,vertical:false)
                                    }.padding(.horizontal,10).padding(.vertical,9)
                                }.background(.white)
                                    .clipShape(RoundedRectangle(cornerRadius:18,style:.continuous))
                                    .overlay {RoundedRectangle(cornerRadius:18,style:.continuous)
                                        .strokeBorder(.white,lineWidth:2).allowsHitTesting(false)}
                                    .shadow(color:MonitorPalette.green.opacity(0.09),radius:6,y:3)
                            }
                        }
                    }.frame(width:layout.width).frame(maxWidth:.infinity).padding(.bottom,12)
                }
            }
        }
    }
    private func toolbar(_ title:String)->some View {
        HStack(spacing:10) {
            if wall.focused != nil {
                Button {wall.focus(nil)} label:{
                    Image(systemName:"rectangle.grid.2x2").frame(width:44,height:44)
                }.accessibilityLabel("返回平铺")
            } else {
                BrandIcon(size:30)
            }
            Text(title).font(.headline).lineLimit(1)
            Spacer(minLength:0)
            Label(String(format:"%02d:%02d",wall.remaining/60,wall.remaining%60),systemImage:"timer")
                .font(.subheadline.monospacedDigit()).foregroundStyle(MonitorPalette.green)
                .padding(.horizontal,10).padding(.vertical,6).background(.white.opacity(0.82),in:Capsule())
                .accessibilityHint("到时自动关闭全部画面")
            Button {close()} label:{Image(systemName:"xmark").frame(width:44,height:44)}
                .accessibilityLabel("关闭全部监控")
        }.padding(.leading,16).padding(.trailing,8).padding(.vertical,4)
            .foregroundStyle(MonitorPalette.ink)
            .background(.ultraThinMaterial.opacity(wall.focused == nil ? 0:1))
    }
    private func close() { wall.stop(); dismiss() }
}

private struct WallPicture:View {
    @ObservedObject var tile:CameraTile
    let full:Bool
    let action:()->Void
    let retry:()->Void
    var body:some View {
        LinearGradient(colors:[MonitorPalette.ice,MonitorPalette.mint],
                       startPoint:.topLeading,endPoint:.bottomTrailing)
            .overlay {
                Button(action:action) {
                    ZStack {
                        Color.clear
                        if let frame=tile.frame {
                            Image(decorative:frame,scale:1).resizable().scaledToFit().privacySensitive()
                        }
                    }.contentShape(Rectangle())
                }.buttonStyle(.plain)
                    .accessibilityLabel(full ? "显示或隐藏控制栏":"全屏查看")
            }
            .overlay {
                if tile.frame == nil {
                    GeometryReader { area in
                        let compact=area.size.height<155
                        let mark:CGFloat=full ? 70 : compact ? 32:46
                        let layout=compact ? AnyLayout(HStackLayout(spacing:8)) :
                                             AnyLayout(VStackLayout(spacing:8))
                        layout {
                            BrandIcon(size:mark)
                                .shadow(color:MonitorPalette.green.opacity(0.14),radius:5,y:3)
                                .allowsHitTesting(false)
                            VStack(spacing:0) {
                                if let failure=tile.failure {
                                    Text(failure).font(full ? .body:.caption)
                                        .multilineTextAlignment(.center)
                                        .lineLimit(full ? nil:3).minimumScaleFactor(0.8)
                                        .allowsHitTesting(false)
                                    Button(action:retry) {
                                        Label("重试",systemImage:"arrow.clockwise")
                                            .font(.subheadline.bold()).padding(.horizontal,10)
                                            .padding(.vertical,5).background(.white,in:Capsule())
                                            .frame(minWidth:72,minHeight:44)
                                    }.buttonStyle(.plain).foregroundStyle(MonitorPalette.green)
                                } else {
                                    HStack(spacing:6) {
                                        ProgressView().controlSize(.small)
                                        Text("连接中…").font(.subheadline.weight(.medium))
                                    }.allowsHitTesting(false)
                                }
                            }
                        }.padding(.horizontal,compact ? 6:16)
                            .frame(width:area.size.width,height:area.size.height)
                            .dynamicTypeSize(...DynamicTypeSize.xLarge)
                    }
                }
            }
            .overlay(alignment:.topTrailing) {
                if !full && tile.frame != nil {
                    Image(systemName:"arrow.up.left.and.arrow.down.right")
                        .font(.caption.bold()).foregroundStyle(.white)
                        .padding(7).background(.black.opacity(0.45),in:Circle())
                        .padding(7).allowsHitTesting(false).accessibilityHidden(true)
                }
            }
    }
}
