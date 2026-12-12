// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "dynamic-heic",
    platforms: [.macOS(.v14)],
    products: [
        .library(name: "DynamicHEIC", targets: ["DynamicHEIC"]),
        .executable(name: "dynamic-heic", targets: ["dynamic-heic"]),
    ],
    targets: [
        .target(name: "DynamicHEIC"),
        .executableTarget(name: "dynamic-heic", dependencies: ["DynamicHEIC"]),
        .testTarget(name: "DynamicHEICTests", dependencies: ["DynamicHEIC"]),
    ]
)
