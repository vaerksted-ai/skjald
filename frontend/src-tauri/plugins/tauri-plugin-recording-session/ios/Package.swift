// swift-tools-version:5.7
import PackageDescription

let package = Package(
  name: "tauri-plugin-recording-session",
  platforms: [
    .iOS(.v15)
  ],
  products: [
    .library(
      name: "tauri-plugin-recording-session",
      type: .static,
      targets: ["tauri-plugin-recording-session"])
  ],
  dependencies: [
    .package(name: "Tauri", path: "../.tauri/tauri-api")
  ],
  targets: [
    .target(
      name: "tauri-plugin-recording-session",
      dependencies: [
        .byName(name: "Tauri")
      ],
      path: "Sources")
  ]
)
