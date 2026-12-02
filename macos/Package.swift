// swift-tools-version: 6.0
//
// Kurt for macOS. The engine is Rust, built by `scripts/build-app.sh` into
// `../target/aarch64-apple-darwin/release/libkurt_ffi.a` (or `$KURT_LIB_DIR`)
// before this package is built; `CKurt` exposes its C interface to Swift.

import Foundation
import PackageDescription

let libDir = ProcessInfo.processInfo.environment["KURT_LIB_DIR"]
    ?? Context.packageDirectory + "/../target/aarch64-apple-darwin/release"

let package = Package(
    name: "Kurt",
    platforms: [.macOS(.v14)],
    products: [
        .executable(name: "Kurt", targets: ["Kurt"]),
    ],
    targets: [
        .target(
            name: "CKurt",
            path: "Sources/CKurt",
            linkerSettings: [
                .unsafeFlags(["-L", libDir]),
                .linkedLibrary("kurt_ffi"),
                .linkedLibrary("iconv"),
                .linkedLibrary("resolv"),
                .linkedFramework("Security"),
                .linkedFramework("CoreFoundation"),
                .linkedFramework("SystemConfiguration"),
            ]
        ),
        .target(
            name: "KurtKit",
            dependencies: ["CKurt"],
            path: "Sources/KurtKit"
        ),
        .executableTarget(
            name: "Kurt",
            dependencies: ["KurtKit"],
            path: "Sources/Kurt",
            exclude: ["Resources"]
        ),
        .testTarget(
            name: "KurtKitTests",
            dependencies: ["KurtKit"],
            path: "Tests/KurtKitTests"
        ),
    ],
    swiftLanguageModes: [.v5]
)
