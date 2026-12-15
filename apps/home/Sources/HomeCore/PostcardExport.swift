import AVFoundation
import ImageIO
import UniformTypeIdentifiers

struct PostcardExport: Sendable {
    let scene: PostcardScene
    let aspect: PostcardAspect

    #if compiler(>=6.2)
    @concurrent
    #endif
    func picture(to url: URL? = nil) async throws -> Data {
        let frame = try PostcardRenderer(scene, aspect: aspect).frame()
        let data = NSMutableData()
        guard let output = CGImageDestinationCreateWithData(data, UTType.png.identifier as CFString, 1, nil)
        else { throw PostcardError.drawing }
        CGImageDestinationAddImage(output, frame, nil)
        guard CGImageDestinationFinalize(output) else { throw PostcardError.drawing }
        try Task.checkCancellation()
        if let url { try (data as Data).write(to: url, options: .atomic) }
        return data as Data
    }

    #if compiler(>=6.2)
    @concurrent
    #endif
    func clip(to url: URL, progress: @Sendable (Double) async -> Void = { _ in }) async throws {
        try Task.checkCancellation()
        let renderer = try PostcardRenderer(scene, aspect: aspect)
        // A cancelled or failed encode must also leave a previously saved file intact.
        let files = FileManager.default
        let folder = try files.url(for: .itemReplacementDirectory, in: .userDomainMask, appropriateFor: url, create: true)
        defer { try? files.removeItem(at: folder) }
        let movie = folder.appendingPathComponent("Postcard.mov")
        let writer = try AVAssetWriter(outputURL: movie, fileType: .mov)
        let input = AVAssetWriterInput(mediaType: .video, outputSettings: [
            AVVideoCodecKey: AVVideoCodecType.h264,
            AVVideoWidthKey: renderer.width, AVVideoHeightKey: renderer.height,
            AVVideoCompressionPropertiesKey: [AVVideoAverageBitRateKey: 24_000_000],
            AVVideoColorPropertiesKey: [
                AVVideoColorPrimariesKey: AVVideoColorPrimaries_P3_D65,
                AVVideoTransferFunctionKey: AVVideoTransferFunction_ITU_R_709_2,
                AVVideoYCbCrMatrixKey: AVVideoYCbCrMatrix_ITU_R_709_2,
            ],
        ])
        let adaptor = AVAssetWriterInputPixelBufferAdaptor(assetWriterInput: input, sourcePixelBufferAttributes: [
            kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32BGRA,
            kCVPixelBufferWidthKey as String: renderer.width,
            kCVPixelBufferHeightKey as String: renderer.height,
        ])
        guard writer.canAdd(input) else { throw PostcardError.encoding }
        writer.add(input)
        guard writer.startWriting() else { throw writer.error ?? PostcardError.encoding }
        defer { if writer.status == .writing { writer.cancelWriting() } }
        writer.startSession(atSourceTime: .zero)
        let fps = 30
        let frames = fps * PostcardRenderer.duration
        for frame in 0..<frames {
            try Task.checkCancellation()
            while !input.isReadyForMoreMediaData {
                guard writer.status == .writing else { throw writer.error ?? PostcardError.encoding }
                try await Task.sleep(for: .milliseconds(4))
            }
            let time = CMTime(value: Int64(frame), timescale: Int32(fps))
            try autoreleasepool {
                let buffer = try renderer.pixelBuffer(from: adaptor.pixelBufferPool, at: time.seconds)
                guard adaptor.append(buffer, withPresentationTime: time) else { throw writer.error ?? PostcardError.encoding }
            }
            if frame.isMultiple(of: 3) { await progress(Double(frame) / Double(frames)) }
        }
        input.markAsFinished()
        writer.endSession(atSourceTime: CMTime(value: Int64(PostcardRenderer.duration), timescale: 1))
        await writer.finishWriting()
        guard writer.status == .completed else { throw writer.error ?? PostcardError.encoding }
        try Task.checkCancellation()
        if files.fileExists(atPath: url.path) {
            _ = try files.replaceItemAt(url, withItemAt: movie)
        } else {
            try files.moveItem(at: movie, to: url)
        }
        await progress(1)
    }
}

private extension PostcardRenderer {
    func pixelBuffer(from pool: CVPixelBufferPool?, at seconds: TimeInterval) throws -> CVPixelBuffer {
        var buffer: CVPixelBuffer?
        guard let pool, CVPixelBufferPoolCreatePixelBuffer(nil, pool, &buffer) == kCVReturnSuccess,
              let buffer, CVPixelBufferLockBaseAddress(buffer, []) == kCVReturnSuccess
        else { throw PostcardError.encoding }
        defer { CVPixelBufferUnlockBaseAddress(buffer, []) }
        guard let data = CVPixelBufferGetBaseAddress(buffer) else { throw PostcardError.encoding }
        CVBufferSetAttachment(buffer, kCVImageBufferCGColorSpaceKey, Self.space, .shouldPropagate)
        try draw(into: data, stride: CVPixelBufferGetBytesPerRow(buffer), at: seconds)
        return buffer
    }
}
