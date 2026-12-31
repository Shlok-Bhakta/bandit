// swift-tools-version: 6.0
import PackageDescription

// What the Bandit app shares with its tests:
//   BandLogging     – shared, redaction-disciplined log (copy/paste friendly)
//   BandTransport   – CoreBluetooth helpers
//   DongleProtocol  – sans-IO control protocol of the ESP32 dongle (status, commands, update stream)
// The first two need Apple's frameworks; Linux (CI) builds and tests the protocol alone.
#if os(Linux)
let appleTargets: [Target] = []
#else
let appleTargets: [Target] = [
    .target(name: "BandLogging"),
    .target(name: "BandTransport", dependencies: ["BandLogging"]),
]
#endif

let package = Package(
    name: "NeuralBandKit",
    platforms: [.iOS(.v17), .macOS(.v14)],
    products: (appleTargets.map(\.name) + ["DongleProtocol"]).map { .library(name: $0, targets: [$0]) },
    targets: appleTargets + [
        // The ESP32 dongle's control service (firmware/bandit/CONTROL.md). No band code involved.
        .target(name: "DongleProtocol"),
        .testTarget(name: "DongleProtocolTests", dependencies: ["DongleProtocol"]),
    ]
)
