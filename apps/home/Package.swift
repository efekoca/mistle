// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "Home",
    platforms: [.macOS(.v14)],
    targets: [
        .target(name: "HomeCore"),
        .executableTarget(name: "Home", dependencies: ["HomeCore"]),
        .testTarget(name: "HomeCoreTests", dependencies: ["HomeCore"]),
    ]
)
