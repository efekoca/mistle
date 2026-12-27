import DynamicHEIC
import Foundation

func stderr(_ message: String) {
    FileHandle.standardError.write(Data((message + "\n").utf8))
}

let usage = """
Usage:
  dynamic-heic <manifest.json> <out.heic>
  dynamic-heic export <winter-dir> <out-dir> [--quality <above 0, up to 1>]
"""

let args = Array(CommandLine.arguments.dropFirst())
if args == ["-h"] || args == ["--help"] {
    print(usage)
    exit(0)
}

if args.first == "export" {
    let rest = Array(args.dropFirst())
    var quality = 0.92
    let positional: [String]
    if rest.count == 4, rest[2] == "--quality", let parsed = Double(rest[3]) {
        quality = parsed
        positional = [rest[0], rest[1]]
    } else if rest.count == 2 {
        positional = rest
    } else {
        stderr(usage)
        exit(1)
    }

    let winterURL = URL(fileURLWithPath: positional[0]).standardizedFileURL
    let outputURL = URL(fileURLWithPath: positional[1]).standardizedFileURL
    do {
        let results = try DynamicHEIC.exportWinterDirectory(winterURL, to: outputURL, quality: quality)
        for result in results {
            print("\(result.scene) \(result.width)x\(result.height): \(result.frameURLs.count) frames")
        }
    } catch {
        stderr("Error: \(error.localizedDescription)")
        exit(1)
    }
    exit(0)
}

guard args.count == 2 else { stderr(usage); exit(1) }

let manifestURL = URL(fileURLWithPath: args[0]).standardizedFileURL
let outputURL = URL(fileURLWithPath: args[1]).standardizedFileURL

do {
    try DynamicHEIC.write(manifestAt: manifestURL, to: outputURL)
    if let depth = try? DynamicHEIC.read(outputURL).frames.first?.bitDepth, depth < 10 {
        stderr("Warning: encoded \(depth)-bit HEIC instead of 10-bit.")
    }
} catch {
    stderr("Error: \(error.localizedDescription)")
    exit(1)
}
