import DynamicHEIC
import Foundation

func stderr(_ message: String) {
    FileHandle.standardError.write(Data((message + "\n").utf8))
}

let usage = "Usage: dynamic-heic <manifest.json> <out.heic>"
let args = Array(CommandLine.arguments.dropFirst())
if args == ["-h"] || args == ["--help"] { print(usage); exit(0) }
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
