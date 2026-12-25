import Foundation
import VideoToolbox
import CoreImage

struct RTP {
    private var sequence: UInt16?
    private var timestamp: [UInt8] = []
    private var fragment = Data()
    private var size = 0
    private var unit = [Data]()
    private var synced = false
    private var parameters = [UInt8:Data]()
    private mutating func clear() {
        fragment = Data(); size = 0; unit.removeAll()
    }
    mutating func packet(_ b: [UInt8]) throws -> [Data]? {
        guard b.count >= 12, b[0]>>6 == 2 else { throw LinkState.malformed }
        func short(_ i: Int) -> Int { Int(b[i])*256+Int(b[i+1]) }
        let seq = UInt16(short(2)), stamp = Array(b[4..<8])
        if let previous = sequence, previous &+ 1 != seq || timestamp != stamp && size > 0 {
            clear(); synced = false
        }
        sequence = seq; timestamp = stamp
        var i = 12+Int(b[0]&15)*4
        if b[0]&16 != 0 {
            guard i+4 <= b.count else { throw LinkState.malformed }
            i += 4+4*short(i+2)
        }
        let end = b.count - (b[0]&32 == 0 ? 0 : Int(b.last!))
        guard i < end else { throw LinkState.malformed }
        size += end-i
        guard size <= 4194304, unit.count < 2048 else { throw LinkState.malformed }
        let kind = b[i]&31
        if kind != 28 && !fragment.isEmpty { clear(); synced = false; return nil }
        switch kind {
        case 1...23: unit.append(Data(b[i..<end]))
        case 24:
            i += 1
            while i < end {
                guard i+2 <= end else { throw LinkState.malformed }
                let n = short(i); i += 2
                guard n > 0, i+n <= end, unit.count < 2048 else { throw LinkState.malformed }
                unit.append(Data(b[i..<i+n])); i += n
            }
        case 28 where i+2 < end:
            if b[i+1]&128 != 0 {
                guard fragment.isEmpty else { throw LinkState.malformed }
                fragment = Data([(b[i]&224)|(b[i+1]&31)])
            }
            guard !fragment.isEmpty else { clear(); synced = false; return nil }
            fragment.append(contentsOf:b[(i+2)..<end])
            if b[i+1]&64 != 0 { unit.append(fragment); fragment = Data() }
        default: throw LinkState.malformed
        }
        guard b[1]&128 != 0 else { return nil }
        defer { clear() }
        guard fragment.isEmpty else { synced = false; return nil }
        for nal in unit where [7,8].contains(nal[0]&31) { parameters[nal[0]&31] = nal }
        if unit.contains(where:{$0[0]&31 == 5}) {
            synced = true
            return [parameters[7],parameters[8]].compactMap{$0}+unit
        }
        return synced ? unit : nil
    }
}

// Each tile has at most one frame waiting for the main actor. Decode the
// entire H.264 reference chain, but bound conversion and display work.
final class PreviewBudget {
    enum Mode { case tile, full, hidden }
    private let lock=NSLock()
    private var mode=Mode.tile
    private var last:ContinuousClock.Instant?
    private var pending=false

    func set(_ mode:Mode) {
        lock.withLock { self.mode=mode; last=nil }
    }
    func acquire() -> Int? {
        lock.withLock {
            guard !pending else {return nil}
            let interval:Duration = mode == .full ? .milliseconds(33) :
                mode == .tile ? .milliseconds(160) : .seconds(1)
            if let last, last.duration(to:.now)<interval {return nil}
            pending=true
            last = .now
            switch mode {
            case .full: return 4096
            case .tile: return 720
            case .hidden: return 320
            }
        }
    }
    func delivered() {lock.withLock {pending=false}}
}

final class AVC {
    var sps = Data(), pps = Data()
    private var session: VTDecompressionSession?
    private var format: CMVideoFormatDescription?
    var budget:PreviewBudget?
    private static let context = CIContext(options:[.cacheIntermediates:false])
    var output: ((CGImage)->Void)?
    func close() {
        if let session { VTDecompressionSessionInvalidate(session) }
        session = nil; format = nil
    }
    deinit { close() }
    private func configure() throws {
        let result = sps.withUnsafeBytes { a in
            pps.withUnsafeBytes { b in
                let pointers = [a.bindMemory(to:UInt8.self).baseAddress!,b.bindMemory(to:UInt8.self).baseAddress!]
                return CMVideoFormatDescriptionCreateFromH264ParameterSets(allocator:nil,parameterSetCount:2,
                    parameterSetPointers:pointers,parameterSetSizes:[a.count,b.count],nalUnitHeaderLength:4,
                    formatDescriptionOut:&format)
            }
        }
        guard result == noErr, let format else { throw LinkState.malformed }
        let dims = CMVideoFormatDescriptionGetDimensions(format)
        guard dims.width > 0, dims.height > 0, dims.width <= 4096, dims.height <= 4096 else { throw LinkState.malformed }
        #if targetEnvironment(simulator)
        let spec: CFDictionary? = nil
        #else
        let spec: CFDictionary? = [kVTVideoDecoderSpecification_RequireHardwareAcceleratedVideoDecoder:true] as CFDictionary
        #endif
        guard VTDecompressionSessionCreate(allocator:nil,formatDescription:format,
              decoderSpecification:spec,imageBufferAttributes:nil,outputCallback:nil,
              decompressionSessionOut:&session) == noErr else { throw LinkState.malformed }
    }
    func decode(_ nals: [Data]) throws {
        var bytes = Data(), picture = false, key = false
        for nal in nals where !nal.isEmpty {
            switch nal[nal.startIndex]&31 {
            case 7: if sps != nal { close(); sps = nal }
            case 8: if pps != nal { close(); pps = nal }
            default:
                let type = nal[nal.startIndex]&31
                picture = picture || type == 1 || type == 5
                key = key || type == 5
                var length = UInt32(nal.count).bigEndian
                withUnsafeBytes(of:&length) { bytes.append(contentsOf:$0) }
                bytes.append(nal)
            }
        }
        guard picture, !sps.isEmpty, !pps.isEmpty else { return }
        if session == nil {
            guard key else { return }
            try configure()
        }
        guard let session, let format else { return }
        var block: CMBlockBuffer?, sample: CMSampleBuffer?
        guard CMBlockBufferCreateWithMemoryBlock(allocator:nil,memoryBlock:nil,blockLength:bytes.count,
            blockAllocator:kCFAllocatorDefault,customBlockSource:nil,offsetToData:0,dataLength:bytes.count,
            flags:0,blockBufferOut:&block) == 0, let block,
            bytes.withUnsafeBytes({ CMBlockBufferReplaceDataBytes(with:$0.baseAddress!,blockBuffer:block,
                offsetIntoDestination:0,dataLength:$0.count) }) == 0,
            CMSampleBufferCreateReady(allocator:nil,dataBuffer:block,formatDescription:format,sampleCount:1,
                sampleTimingEntryCount:0,sampleTimingArray:nil,sampleSizeEntryCount:1,sampleSizeArray:[bytes.count],
                sampleBufferOut:&sample) == 0, let sample else { throw LinkState.malformed }
        let result = VTDecompressionSessionDecodeFrame(session,sampleBuffer:sample,flags:[],infoFlagsOut:nil) {
            [weak self] status,_,buffer,_,_ in
            guard status == noErr, let self, let buffer else { return }
            var image = CIImage(cvPixelBuffer:buffer)
            let budget=self.budget
            if let budget {
                guard let limit=budget.acquire() else {return}
                let ratio=CGFloat(limit)/max(image.extent.width,image.extent.height)
                if ratio < 1 {image=image.transformed(by:CGAffineTransform(scaleX:ratio,y:ratio))}
            }
            guard let output=self.output, let frame=Self.context.createCGImage(image,from:image.extent.integral)
            else {budget?.delivered();return}
            output(frame)
        }
        if result != noErr { close() }
    }
}
