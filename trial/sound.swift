// sound size                         the main screen in points
// sound devices                      every audio device, and what is running
// sound cat <y0> <y1>               the ginger fur between two heights: middle x, middle y, how much
// sound watch <pid> <seconds>        each time the process starts or stops playing
// sound listen <seconds>             holds the default microphone open, like a call
// sound film <seconds> <out.mov>     the screen with the sound of every app
// sound levels <in.mov>              the loudness of a film's sound, ten times a second
import AppKit
import AVFoundation
import CoreAudio
import ImageIO
import ScreenCaptureKit
setvbuf(stdout, nil, _IOLBF, 0)
let system = AudioObjectID(kAudioObjectSystemObject)
func address(_ s: AudioObjectPropertySelector, _ scope: AudioObjectPropertyScope) -> AudioObjectPropertyAddress { .init(mSelector: s, mScope: scope, mElement: kAudioObjectPropertyElementMain) }
func ids(_ o: AudioObjectID, _ s: AudioObjectPropertySelector, _ scope: AudioObjectPropertyScope = kAudioObjectPropertyScopeGlobal) -> [UInt32] {
    var a = address(s, scope), size: UInt32 = 0
    guard AudioObjectGetPropertyDataSize(o, &a, 0, nil, &size) == 0, size >= 4 else { return [] }
    var v = [UInt32](repeating: 0, count: Int(size) / 4)
    return AudioObjectGetPropertyData(o, &a, 0, nil, &size, &v) == 0 ? v : []
}
func name(_ d: AudioObjectID) -> String {
    var a = address(kAudioObjectPropertyName, kAudioObjectPropertyScopeGlobal), size = UInt32(MemoryLayout<CFString?>.size), n: CFString?
    return withUnsafeMutablePointer(to: &n) { AudioObjectGetPropertyData(d, &a, 0, nil, &size, $0) } == 0 ? (n as String? ?? "?") : "?"
}
func devices() {
    let main = ids(system, kAudioHardwarePropertyDefaultOutputDevice).first, mic = ids(system, kAudioHardwarePropertyDefaultInputDevice).first
    for d in ids(system, kAudioHardwarePropertyDevices) {
        print("  device", d, name(d), "in", ids(d, kAudioDevicePropertyStreams, kAudioObjectPropertyScopeInput).count, "out", ids(d, kAudioDevicePropertyStreams, kAudioObjectPropertyScopeOutput).count,
              "running", ids(d, kAudioDevicePropertyDeviceIsRunningSomewhere), d == main ? "default output" : "", d == mic ? "default input" : "")
    }
    for p in ids(system, kAudioHardwarePropertyProcessObjectList) where ids(p, kAudioProcessPropertyIsRunning).first == 1 {
        print("  process", ids(p, kAudioProcessPropertyPID).first ?? 0, "in", ids(p, kAudioProcessPropertyIsRunningInput), "out", ids(p, kAudioProcessPropertyIsRunningOutput))
    }
}
@available(macOS 15, *)
final class Done: NSObject, SCRecordingOutputDelegate, SCStreamDelegate {
    var finished: CheckedContinuation<Void, Never>?
    func recordingOutput(_ o: SCRecordingOutput, didFailWithError e: Error) { print("film failed:", e); finished?.resume(); finished = nil }
    func recordingOutputDidFinishRecording(_ o: SCRecordingOutput) { finished?.resume(); finished = nil }
    func recordingOutputDidStartRecording(_ o: SCRecordingOutput) { print("filming") }
    func stream(_ s: SCStream, didStopWithError e: Error) { print("stream stopped:", e) }
}
let a = CommandLine.arguments
switch a[1] {
case "size": print(Int(NSScreen.screens[0].frame.width), Int(NSScreen.screens[0].frame.height))
case "devices": devices()
case "cat":
    let shot = "/tmp/disp/cat.png", p = Process(); p.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture"); p.arguments = ["-x", "-m", shot]; try p.run(); p.waitUntilExit()
    guard let src = CGImageSourceCreateWithURL(URL(fileURLWithPath: shot) as CFURL, nil), let img = CGImageSourceCreateImageAtIndex(src, 0, nil) else { exit(1) }
    let w = img.width, h = img.height, k = Double(w) / Double(NSScreen.screens[0].frame.width); var px = [UInt8](repeating: 0, count: w * h * 4)
    CGContext(data: &px, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4, space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!.draw(img, in: CGRect(x: 0, y: 0, width: w, height: h))
    var columns = [(n: Int, y: Int)](repeating: (0, 0), count: w)
    for y in max(0, Int(Double(a[2])! * k))..<min(h, Int(Double(a[3])! * k)) { for x in 0..<w { let i = 4 * (y * w + x), r = Double(px[i]), g = Double(px[i + 1]), b = Double(px[i + 2]); if r > 170, r - b > 80, (g - b) / (r - b) > 0.32, (g - b) / (r - b) < 0.62 { columns[x].n += 1; columns[x].y += y } } }
    let wide = Int(70 * k); var best = (n: 0, x: 0); var n = columns[0..<wide].reduce(0) { $0 + $1.n }
    for x in 0..<(w - wide) { if n > best.n { best = (n, x) }; n += columns[x + wide].n - columns[x].n }
    let part = columns[best.x..<(best.x + wide)].enumerated(); guard best.n > Int(60 * k * k) else { print("-"); exit(0) }
    print(Double(part.reduce(0) { $0 + ($1.offset + best.x) * $1.element.n }) / Double(best.n) / k, Double(part.reduce(0) { $0 + $1.element.y }) / Double(best.n) / k, best.n)
case "watch":
    let pid = UInt32(a[2])!, begin = Date(); var last = -1
    while Date().timeIntervalSince(begin) < Double(a[3])! {
        let p = ids(system, kAudioHardwarePropertyProcessObjectList).first { ids($0, kAudioProcessPropertyPID).first == pid }
        let now = p.map { Int(ids($0, kAudioProcessPropertyIsRunningOutput).first ?? 0) } ?? 0
        if now != last { print(String(format: "  sound +%.2f s: %@", Date().timeIntervalSince(begin), now == 1 ? "plays" : "silent")); last = now }
        usleep(8000)
    }
case "listen":
    let engine = AVAudioEngine(), f = engine.inputNode.inputFormat(forBus: 0)
    print("  microphone", f)
    var frames = 0; engine.inputNode.installTap(onBus: 0, bufferSize: 4096, format: nil) { b, _ in frames += Int(b.frameLength) }
    do { try engine.start() } catch { print("  no microphone:", error); exit(1) }
    Thread.sleep(forTimeInterval: Double(a[2])!); engine.stop(); print("  heard", frames, "samples")
case "film":
    guard #available(macOS 15, *) else { exit(1) }
    let content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true), display = content.displays[0]
    let c = SCStreamConfiguration(), scale = Int(NSScreen.screens[0].backingScaleFactor); c.width = display.width * scale; c.height = display.height * scale; c.minimumFrameInterval = CMTime(value: 1, timescale: CMTimeScale(a.count > 4 ? Int32(a[4])! : 60))
    c.capturesAudio = true; c.sampleRate = 48000; c.channelCount = 2; c.showsCursor = true; c.queueDepth = 8
    let done = Done(), stream = SCStream(filter: SCContentFilter(display: display, excludingWindows: []), configuration: c, delegate: done)
    let r = SCRecordingOutputConfiguration(); r.outputURL = URL(fileURLWithPath: a[3]); r.outputFileType = .mov; r.videoCodecType = .h264
    try stream.addRecordingOutput(SCRecordingOutput(configuration: r, delegate: done))
    try await stream.startCapture()
    try await Task.sleep(for: .seconds(Double(a[2])!))
    await withCheckedContinuation { k in done.finished = k; Task { try? await stream.stopCapture() } }
case "levels":
    let asset = AVURLAsset(url: URL(fileURLWithPath: a[2]))
    guard let track = try await asset.loadTracks(withMediaType: .audio).first else { print("  no sound in the film"); exit(1) }
    let reader = try AVAssetReader(asset: asset), out = AVAssetReaderTrackOutput(track: track, outputSettings: [AVFormatIDKey: kAudioFormatLinearPCM, AVLinearPCMBitDepthKey: 32, AVLinearPCMIsFloatKey: true, AVLinearPCMIsNonInterleaved: false, AVSampleRateKey: 48000, AVNumberOfChannelsKey: 2])
    reader.add(out); reader.startReading(); var all: [Float] = []
    while let b = out.copyNextSampleBuffer(), let block = CMSampleBufferGetDataBuffer(b) { var d = Data(count: CMBlockBufferGetDataLength(block)); d.withUnsafeMutableBytes { _ = CMBlockBufferCopyDataBytes(block, atOffset: 0, dataLength: $0.count, destination: $0.baseAddress!) }; d.withUnsafeBytes { all += $0.bindMemory(to: Float.self) } }
    let step = 48000 * 2 / 10, db = stride(from: 0, to: all.count, by: step).map { i in let s = all[i..<min(all.count, i + step)]; return 10 * log10(max(1e-12, s.reduce(0) { $0 + $1 * $1 } / Float(s.count))) }
    var from = -1; for (i, v) in (db + [-120]).enumerated() { if v > -70, from < 0 { from = i } else if v <= -70, from >= 0 { print(String(format: "  heard from %.1f to %.1f s, loudest %.1f dB", Double(from) / 10, Double(i) / 10, db[from..<i].max()!)); from = -1 } }
    if db.allSatisfy({ $0 <= -70 }) { print("  silence throughout") }
default: exit(2)
}
