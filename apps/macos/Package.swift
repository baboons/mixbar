// swift-tools-version:6.0
// The Mixbar menu bar app. Build it with `make app` (scripts/build-app.sh), which first builds
// the Rust engine (`libmixbar_ffi.a`) and then wraps the executable in Mixbar.app.
import Foundation
import PackageDescription

let packageDir = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
let rustLibDir = ProcessInfo.processInfo.environment["MIXBAR_RUST_LIB_DIR"]
    ?? packageDir.appendingPathComponent("../../target/release").standardized.path

let package = Package(
    name: "Mixbar",
    platforms: [.macOS("14.2")],
    targets: [
        .systemLibrary(name: "CMixbar", path: "Sources/CMixbar"),
        .executableTarget(
            name: "Mixbar",
            dependencies: ["CMixbar"],
            path: "Sources/Mixbar",
            linkerSettings: [
                .unsafeFlags(["-L", rustLibDir]),
                .linkedFramework("CoreAudio"),
                .linkedFramework("AudioToolbox"),
                .linkedFramework("CoreFoundation"),
                .linkedFramework("ServiceManagement"),
                .linkedLibrary("objc"),
                .linkedLibrary("iconv"),
            ]
        ),
    ]
)
