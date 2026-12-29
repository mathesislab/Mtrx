// swift-tools-version:5.9
// Mtrx's Rust library and its Swift bindings, both built by
// scripts/build-ios-ffi.sh: mtrxFFI.xcframework and Sources/MtrxFFI/mtrx.swift.
import PackageDescription

let package = Package(
    name: "MtrxFFI",
    platforms: [.iOS(.v16)],
    products: [
        // Dynamic: the app and its notification extension share one copy.
        .library(name: "MtrxFFI", type: .dynamic, targets: ["MtrxFFI"]),
    ],
    targets: [
        // The static library, its C header and module map (module mtrxFFI).
        .binaryTarget(name: "mtrxFFI", path: "mtrxFFI.xcframework"),
        // The generated Swift API.
        .target(
            name: "MtrxFFI",
            dependencies: ["mtrxFFI"],
            path: "Sources/MtrxFFI",
            linkerSettings: [
                // TLS certificate checks (rustls-platform-verifier).
                .linkedFramework("Security"),
                // Proxy settings (reqwest).
                .linkedFramework("SystemConfiguration"),
                .linkedFramework("CoreFoundation"),
                // Export the Swift API only: the linker drops what it does not
                // use of the Rust library. Xcode passes this on to the app, which
                // so has no debug dylib (ENABLE_DEBUG_DYLIB): its main function
                // would be hidden in there, and the app could not start.
                .unsafeFlags(["-Xlinker", "-exported_symbol", "-Xlinker", "_$s*", "-Xlinker", "-dead_strip"]),
            ]
        ),
    ]
)
