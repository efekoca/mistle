import CoreGraphics
import Foundation

enum PostcardAspect: String, CaseIterable, Sendable {
    case landscape = "16:9", portrait = "9:16"

    var title: String { self == .landscape ? tr("16:9") : tr("9:16") }
    var width: Int { self == .landscape ? 2560 : 1440 }
    var height: Int { self == .landscape ? 1440 : 2560 }
}

enum PostcardError: LocalizedError {
    case noScene, artwork(String), drawing, encoding, nameTaken, copying

    var errorDescription: String? {
        switch self {
        case .noScene: tr("Choose a Mistle scene in Wallpaper to make a postcard.")
        case .artwork("scene"): tr("The scene artwork is unavailable. Reinstall Mistle to restore it.")
        case .artwork("tree"): tr("The tree artwork is unavailable. Reinstall Mistle to restore it.")
        case .artwork("character"): tr("The character artwork is unavailable. Reinstall Mistle to restore it.")
        case .artwork("crystal"): tr("The crystal artwork is unavailable. Reinstall Mistle to restore it.")
        case .artwork(let name): tr("The {0} artwork is unavailable. Reinstall Mistle to restore it.", name)
        case .drawing: tr("Couldn’t draw the postcard.")
        case .encoding: tr("Couldn’t finish the clip. Check the available space and try again.")
        case .nameTaken: tr("Another file has taken this name meanwhile. Save the postcard under another name.")
        case .copying: tr("Couldn’t copy the picture.")
        }
    }
}

// Only values that can appear in a postcard cross into the renderer.
struct Postcard: Equatable, Sendable {
    let scene: WinterScene?
    let time: PreviewTime
    let tree: TreeDesign?
    let gifts: TreeGifts?
    let treeSize: Int
    let balls: [Double]
    let style: SnowmanStyle
    let density: String
    let wind: String
    let mode: FlakeMode
    let size: FlakeSize

    init(_ state: AgentState, time: PreviewTime) {
        scene = state.selectedScene
        self.time = time
        tree = state.tree?.enabled == true ? state.tree : nil
        gifts = tree?.plain == false ? state.treeGifts : nil
        treeSize = min(150, max(60, state.treeSize ?? 100))
        let stack = state.snowman ?? []
        balls = (2...3).contains(stack.count) && stack.allSatisfy { $0.isFinite && $0 > 0 } ? stack : []
        style = state.snowmanStyle ?? .plain
        density = state.density
        wind = state.wind
        mode = state.flakeMode ?? .natural
        size = state.flakeSize ?? .small
    }

    static func light(at date: Date, calendar: Calendar = .current) -> PreviewTime {
        let minutes = calendar.component(.hour, from: date) * 60 + calendar.component(.minute, from: date)
        // Dawn and dusk in the wallpaper manifest.
        return (390..<1050).contains(minutes) ? .day : .night
    }

    #if compiler(>=6.2)
    @concurrent
    #endif
    func load(wallpaperBundleURL: URL = Bundle.main.bundleURL) async throws -> PostcardScene {
        guard let scene else { throw PostcardError.noScene }
        guard let image = await WallpaperArtwork.load(scene, time: time, bundleURL: wallpaperBundleURL)
        else { throw PostcardError.artwork("scene") }
        return try PostcardScene(self, background: image)
    }
}

struct PostcardScene: Sendable {
    let card: Postcard
    let background: CGImage
    let snow: PostcardSnow
    let outfit: CGImage?
    private let tree: [(CGImage, CGRect)]

    init(_ card: Postcard, background: CGImage) throws {
        self.card = card
        self.background = background
        snow = try PostcardSnow(card)
        if !card.balls.isEmpty && card.style != .plain {
            guard let atlas = HomeArtwork.atlas("Snowman.png", width: 960, height: 576)
            else { throw PostcardError.artwork("character") }
            outfit = atlas
        } else {
            outfit = nil
        }
        var layers: [(CGImage, CGRect)] = []
        if let design = card.tree {
            try TreeArtwork.draw(design, gifts: card.gifts) { image, x, y in
                guard let image else { throw PostcardError.artwork("tree") }
                let rect = CGRect(x: x, y: y, width: CGFloat(image.width) / 3, height: CGFloat(image.height) / 3)
                layers.append((image, rect))
            }
        }
        tree = layers
    }

    func drawForeground(in context: CGContext, aspect: PostcardAspect) throws {
        context.interpolationQuality = .high
        context.drawGround(night: card.time == .night)
        if !tree.isEmpty {
            var scale = 1.4 * sqrt(CGFloat(card.treeSize) / 100)
            var center: CGFloat = 640
            if !card.balls.isEmpty {
                // Include overhanging boxes between the portrait crop and the snowman.
                let bounds = tree.reduce(CGRect.null) { $0.union($1.1) }
                let right: CGFloat = 677
                let left: CGFloat = aspect == .portrait ? 448 : 0
                scale = min(scale, (right - left) / bounds.width)
                center = min(right - (bounds.maxX - 65) * scale,
                             max(565, left + (65 - bounds.minX) * scale))
            }
            context.shadow(x: center, y: 657, radius: 67 * scale)
            context.saveGState()
            context.translateBy(x: center - 65 * scale, y: 657 - 200 * scale)
            context.scaleBy(x: scale, y: scale)
            for (image, rect) in tree { context.paint(image, in: rect) }
            context.restoreGState()
        }
        if !card.balls.isEmpty {
            try drawStack(in: context, x: card.tree == nil ? 640 : 744, ground: 672)
        }
    }
}

struct PostcardRenderer: Sendable {
    static let duration = 6
    static let space = CGColorSpace(name: CGColorSpace.displayP3)!
    let width: Int
    let height: Int
    private let backdrop: CGImage
    private let foreground: CGImage
    private let snow: PostcardSnow

    init(_ scene: PostcardScene, aspect: PostcardAspect, preview: Bool = false) throws {
        width = preview ? (aspect == .landscape ? 800 : 288) : aspect.width
        height = preview ? (aspect == .landscape ? 450 : 512) : aspect.height
        snow = scene.snow
        let context = try Self.bitmap(width: width, height: height)
        Self.frameScene(in: context)
        let stage = CGRect(x: 0, y: 0, width: 1280, height: 720)
        context.interpolationQuality = .high
        context.paint(scene.background, in: stage)
        guard let image = context.makeImage() else { throw PostcardError.drawing }
        backdrop = image
        context.clear(stage)
        try scene.drawForeground(in: context, aspect: aspect)
        guard let objects = context.makeImage() else { throw PostcardError.drawing }
        foreground = objects
    }

    private static func bitmap(width: Int, height: Int, data: UnsafeMutableRawPointer? = nil,
                               stride: Int = 0) throws -> CGContext {
        let layout = CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue
        guard let context = CGContext(data: data, width: width, height: height, bitsPerComponent: 8,
                                      bytesPerRow: stride, space: space, bitmapInfo: layout)
        else { throw PostcardError.drawing }
        return context
    }

    // A single 1280 × 720 stage. Portrait keeps its full height and clips both sides equally.
    private static func frameScene(in context: CGContext) {
        let scale = CGFloat(context.height) / 720
        context.translateBy(x: CGFloat(context.width) / 2, y: CGFloat(context.height))
        context.scaleBy(x: scale, y: -scale)
        context.translateBy(x: -640, y: 0)
    }

    func frame(at seconds: TimeInterval = 0) throws -> CGImage {
        let context = try Self.bitmap(width: width, height: height)
        draw(in: context, at: seconds)
        guard let image = context.makeImage() else { throw PostcardError.drawing }
        return image
    }

    func draw(into data: UnsafeMutableRawPointer, stride: Int, at seconds: TimeInterval) throws {
        let context = try Self.bitmap(width: width, height: height, data: data, stride: stride)
        draw(in: context, at: seconds)
    }

    private func draw(in context: CGContext, at seconds: TimeInterval) {
        let cycle = seconds / Double(Self.duration)
        let phase = cycle - floor(cycle)
        let bounds = CGRect(x: 0, y: 0, width: width, height: height)
        context.draw(backdrop, in: bounds)
        context.saveGState()
        Self.frameScene(in: context)
        snow.draw(in: context, phase: phase, inFront: false)
        context.restoreGState()
        context.draw(foreground, in: bounds)
        Self.frameScene(in: context)
        snow.draw(in: context, phase: phase, inFront: true)
    }
}
