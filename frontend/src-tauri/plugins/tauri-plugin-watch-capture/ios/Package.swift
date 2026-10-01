// swift-tools-version:5.7
import PackageDescription

let package = Package(
  name: "tauri-plugin-watch-capture",
  platforms: [
    .iOS(.v15)
  ],
  products: [
    .library(
      name: "tauri-plugin-watch-capture",
      type: .static,
      targets: ["tauri-plugin-watch-capture"])
  ],
  dependencies: [
    .package(name: "Tauri", path: "../.tauri/tauri-api")
  ],
  targets: [
    .target(
      name: "tauri-plugin-watch-capture",
      dependencies: [
        .byName(name: "Tauri")
      ],
      path: "Sources")
  ]
)
