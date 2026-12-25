import IOSurface
import Metal
import SwiftUI

extension WinterScene {
    /// Stable shader codes, independent of gallery order.
    var motionCode: Float {
        switch self {
        case .auroraFjord: 0
        case .alpineVillage: 1
        case .pineValley: 2
        case .lanternBridge: 3
        }
    }

    /// The lights of the scene. By day the Fjord has none and the others keep only their chimneys.
    func lightGeometry(width: CGFloat, time: PreviewTime = .night) -> (vertices: Int, instances: Int)? {
        switch self {
        case .auroraFjord: time == .day ? nil : (130, 6)
        case .lanternBridge where width == 5120: (4, 18)
        default: (4, 16)
        }
    }
}

/// Use the same light pass as the desktop. Only the soft light is scaled up with the artwork.
struct AuroraPreview: View {
    let imageSize: CGSize
    let viewport: CGSize
    let zoom: ArtworkZoom
    let level: MotionLevel
    let scene: WinterScene
    let time: PreviewTime
    let wind: String
    var details = false

    static var available: Bool { AuroraPass.shared != nil }

    static func drift(for wind: String) -> Double {
        switch wind {
        case "Calm": 0
        case "Windy": 2.0 / 3
        case "Blizzard": 1
        default: 1.0 / 3
        }
    }

    var body: some View {
        if let pass = AuroraPass.shared {
            let scale = max(viewport.width / imageSize.width, viewport.height / imageSize.height) * zoom.factor
            LightSurface(pass: pass, size: imageSize, level: level, scene: scene,
                         time: time, drift: Self.drift(for: wind), details: details)
                .id(scene)
                .frame(width: imageSize.width * scale, height: imageSize.height * scale)
                .offset(zoom.offset)
        }
    }
}

/// Mirrors the desktop clock in effects-core. A change in tempo continues the current wave.
struct AuroraClock {
    static let lighthousePeriod: Double = 6
    static let lighthouseReducedLevel: Double = 0.22
    static let lapSeconds: Double = 900
    static let arrivalSeconds: Double = 1.5

    let timestamp: Double
    let seconds: Double
    let amount: Double
    let drift: Double
    let detailMix: Double
    let lap: Double
    let arrival: Double
    private let rate: Double

    static func lighthouseFlash(at seconds: Double, reduceMotion: Bool = false) -> Double {
        if reduceMotion { return lighthouseReducedLevel }
        let wrapped = seconds.truncatingRemainder(dividingBy: lighthousePeriod)
        let phase = (wrapped < 0 ? wrapped + lighthousePeriod : wrapped) / lighthousePeriod
        let c = 0.5 + 0.5 * cos(2 * .pi * phase)
        return c * c * c
    }

    init(at now: Double, level: MotionLevel, drift: Double = 0, details: Bool = false,
         after previous: Self? = nil) {
        let profile: (height: Double, period: Double) = switch level {
        case .gentle: (0, 20)
        case .natural: (1, 14)
        case .vivid: (2, 10)
        }
        timestamp = now
        let target = 20 / profile.period
        if let previous {
            let dt = max(0, now - previous.timestamp)
            let blend = 1 - exp(-dt / 0.2)
            seconds = (previous.seconds + dt * previous.rate).truncatingRemainder(dividingBy: 20)
            amount = previous.amount + blend * (profile.height - previous.amount)
            rate = previous.rate + blend * (target - previous.rate)
            self.drift = previous.drift + (1 - exp(-dt / 0.8)) * (drift - previous.drift)
            let fade = dt / 0.35
            detailMix = details ? min(1, previous.detailMix + fade) : max(0, previous.detailMix - fade)
            let pace = (0.8 + 0.2 * previous.amount) * (1 + 1.8 * previous.drift)
            lap = (previous.lap + dt * pace / Self.lapSeconds).truncatingRemainder(dividingBy: 1)
            arrival = min(1, previous.arrival + dt / Self.arrivalSeconds)
        } else {
            seconds = now.truncatingRemainder(dividingBy: profile.period) * target
            amount = profile.height
            rate = target
            self.drift = drift
            detailMix = details ? 1 : 0
            lap = (now / Self.lapSeconds).truncatingRemainder(dividingBy: 1)
            arrival = 0
        }
    }
}

@MainActor
final class AuroraPass {
    static let shared = Bundle.main.url(forResource: "Aurora", withExtension: "metallib")
        .flatMap { AuroraPass(libraryURL: $0) }

    let queue: MTLCommandQueue
    private let air: MTLRenderPipelineState
    private let aurora: MTLRenderPipelineState
    private let cozy: MTLRenderPipelineState
    private let waterDetail: MTLRenderPipelineState
    private let snowDetail: MTLRenderPipelineState

    init?(libraryURL: URL) {
        // As in the agent: the GPU that saves power on a Mac with two.
        let integrated = MTLCopyAllDevices().first { $0.isLowPower && !$0.isRemovable && !$0.isHeadless }
        guard let device = integrated ?? MTLCreateSystemDefaultDevice(), let queue = device.makeCommandQueue(),
            let library = try? device.makeLibrary(URL: libraryURL)
        else { return nil }
        let descriptor = MTLRenderPipelineDescriptor()
        let target = descriptor.colorAttachments[0]!
        target.pixelFormat = .bgra8Unorm
        target.isBlendingEnabled = true
        target.sourceRGBBlendFactor = .one
        target.sourceAlphaBlendFactor = .one
        target.destinationRGBBlendFactor = .oneMinusSourceAlpha
        target.destinationAlphaBlendFactor = .oneMinusSourceAlpha
        func pipeline(_ effect: String) -> MTLRenderPipelineState? {
            guard let vertex = library.makeFunction(name: "\(effect)_vs"),
                let fragment = library.makeFunction(name: "\(effect)_fs") else { return nil }
            descriptor.vertexFunction = vertex
            descriptor.fragmentFunction = fragment
            return try? device.makeRenderPipelineState(descriptor: descriptor)
        }
        guard let air = pipeline("air"), let aurora = pipeline("aurora"), let cozy = pipeline("cozy"),
              let waterDetail = pipeline("water_detail"), let snowDetail = pipeline("snow_detail")
        else { return nil }
        self.air = air
        self.aurora = aurora
        self.cozy = cozy
        self.waterDetail = waterDetail
        self.snowDetail = snowDetail
        self.queue = queue
    }

    func encode(to texture: MTLTexture, size: CGSize, clock: AuroraClock, scene: WinterScene,
                time: PreviewTime) -> MTLCommandBuffer? {
        let pass = MTLRenderPassDescriptor()
        let target = pass.colorAttachments[0]!
        target.texture = texture
        target.loadAction = .clear
        target.clearColor = MTLClearColorMake(0, 0, 0, 0)
        target.storeAction = .store
        guard let commands = queue.makeCommandBuffer(),
            let draw = commands.makeRenderCommandEncoder(descriptor: pass) else { return nil }
        let w = Float(size.width), h = Float(size.height)
        let beacon = Float(AuroraClock.lighthouseFlash(at: clock.timestamp))
        let daylight: Float = time == .day ? 1 : 0
        var params = (
            SIMD4<Float>(0, 0, w, h), SIMD4<Float>(w, h, beacon, 1 - daylight),
            SIMD4<Float>(Float(clock.amount), Float(clock.seconds), scene.motionCode, Float(clock.drift)),
            SIMD4<Float>(daylight, 1 - daylight, Float(clock.lap), Float(clock.arrival))
        )
        draw.setVertexBytes(&params, length: MemoryLayout.size(ofValue: params), index: 7)
        draw.setFragmentBytes(&params, length: MemoryLayout.size(ofValue: params), index: 7)
        draw.setRenderPipelineState(air)
        draw.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4, instanceCount: 126)
        if let geometry = scene.lightGeometry(width: size.width, time: time) {
            draw.setRenderPipelineState(scene == .auroraFjord ? aurora : cozy)
            draw.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: geometry.vertices,
                                instanceCount: geometry.instances)
        }
        if clock.detailMix > 0, time == .night {
            let water = scene == .auroraFjord || scene == .pineValley
            draw.setRenderPipelineState(water ? waterDetail : snowDetail)
            if clock.detailMix < 1 {
                params.1.w = Float(clock.detailMix)
                draw.setVertexBytes(&params, length: MemoryLayout.size(ofValue: params), index: 7)
                draw.setFragmentBytes(&params, length: MemoryLayout.size(ofValue: params), index: 7)
            }
            draw.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4, instanceCount: water ? 16 : 48)
        }
        draw.endEncoding()
        return commands
    }
}

private struct LightSurface: NSViewRepresentable {
    let pass: AuroraPass
    let size: CGSize
    let level: MotionLevel
    let scene: WinterScene
    let time: PreviewTime
    let drift: Double
    let details: Bool

    func makeNSView(context: Context) -> AuroraLightView {
        AuroraLightView(pass: pass, size: size, level: level, scene: scene, time: time, drift: drift)
    }
    func updateNSView(_ view: AuroraLightView, context: Context) {
        view.level = level
        view.drift = drift
        view.details = details
    }
    static func dismantleNSView(_ view: AuroraLightView, coordinator: ()) { view.stop() }
}

struct AuroraFrame {
    let surface: IOSurface
    let texture: MTLTexture

    init?(device: MTLDevice, size: CGSize) {
        let w = 1152, h = Int((CGFloat(w) * size.height / size.width).rounded())
        let desc = MTLTextureDescriptor.texture2DDescriptor(
            pixelFormat: .bgra8Unorm, width: w, height: h, mipmapped: false)
        desc.usage = .renderTarget
        guard let tag = CGColorSpace(name: CGColorSpace.displayP3)?.copyPropertyList(),
            let surface = IOSurface(properties: [
                .width: w, .height: h, .bytesPerElement: 4, .pixelFormat: kCVPixelFormatType_32BGRA,
            ]),
            let texture = device.makeTexture(descriptor: desc, iosurface: surface, plane: 0)
        else { return nil }
        IOSurfaceSetValue(surface, kIOSurfaceColorSpace, tag)
        self.surface = surface
        self.texture = texture
    }
}

private final class AuroraLightView: NSView {
    var level: MotionLevel
    var drift: Double
    var details = false
    private let scene: WinterScene
    private let time: PreviewTime
    private var clock: AuroraClock?
    private let pass: AuroraPass
    private let size: CGSize
    private let frames: [AuroraFrame]
    private var link: CADisplayLink?
    private var front: Int?
    private var drawing = false

    init(pass: AuroraPass, size: CGSize, level: MotionLevel, scene: WinterScene, time: PreviewTime, drift: Double) {
        self.pass = pass
        self.size = size
        self.level = level
        self.scene = scene
        self.time = time
        self.drift = drift
        frames = (0..<3).compactMap { _ in AuroraFrame(device: pass.queue.device, size: size) }
        super.init(frame: .zero)
        layer = CALayer()
        wantsLayer = true
    }

    required init?(coder: NSCoder) { nil }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        stop()
        guard window != nil, frames.count >= 2 else { return }
        let link = displayLink(target: self, selector: #selector(tick))
        link.preferredFrameRateRange = CAFrameRateRange(minimum: 10, maximum: 15, preferred: 15)
        link.add(to: .main, forMode: .common)
        self.link = link
    }

    func stop() {
        link?.invalidate()
        link = nil
    }

    @objc private func tick(_ sender: CADisplayLink) {
        guard !drawing, window?.occlusionState.contains(.visible) == true, !isHiddenOrHasHiddenAncestor,
            let i = frames.indices.first(where: { $0 != front && !frames[$0].surface.isInUse })
        else { return }
        let next = AuroraClock(at: sender.timestamp, level: level, drift: drift, details: details, after: clock)
        guard let commands = pass.encode(to: frames[i].texture, size: size, clock: next, scene: scene, time: time)
        else { return }
        clock = next
        drawing = true
        commands.addCompletedHandler { [weak self] result in
            let ok = result.status == .completed
            DispatchQueue.main.async {
                guard let self else { return }
                self.drawing = false
                guard ok, self.link != nil else { return }
                CATransaction.begin()
                CATransaction.setDisableActions(true)
                self.layer?.contents = self.frames[i].surface
                CATransaction.commit()
                self.front = i
            }
        }
        commands.commit()
    }
}
