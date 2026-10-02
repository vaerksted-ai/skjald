#!/bin/bash
# Runs the pure parts of the Skjald Cloud account layer (CloudAccountLogic.swift: nonce and its
# SHA-256, push token hex, provisioning-profile capabilities, job status reading) on the Mac.
#   frontend/scripts/test-cloud-account-logic.sh
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
SRC="$HERE/../src-tauri/plugins/tauri-plugin-recording-session/ios/Sources/CloudAccountLogic.swift"
W="$(mktemp -d)"; trap 'rm -rf "$W"' EXIT
cat > "$W/main.swift" <<'SW'
import Foundation
func check(_ c: Bool, _ m: String) { if !c { print("FAIL", m); exit(1) } }
check(SkjaldCloudLogic.sha256Hex("abc") == "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad", "sha256")
let n1 = try SkjaldCloudLogic.randomNonce(), n2 = try SkjaldCloudLogic.randomNonce()
check(n1.count == 32 && n1 != n2, "nonce")
check(SkjaldCloudLogic.hex(Data([0x00, 0xAB, 0xff])) == "00abff", "hex")
let prov = Data("junk\u{1}<?xml version=\"1.0\"?><plist version=\"1.0\"><dict><key>Entitlements</key><dict><key>aps-environment</key><string>development</string></dict></dict></plist>tail".utf8)
let c = SkjaldCloudLogic.capabilities(provision: prov, isSimulator: false)
check(c == .init(hasProvision: true, appleSignIn: false, apsEnvironment: "development"), "provision \(c)")
check(SkjaldCloudLogic.capabilities(provision: nil, isSimulator: false) == .init(hasProvision: false, appleSignIn: true, apsEnvironment: "production"), "appstore")
check(SkjaldCloudLogic.capabilities(provision: nil, isSimulator: true).apsEnvironment == nil, "simulator")
check(SkjaldCloudLogic.jobState(httpStatus: 200, body: Data(#"{"status":"done"}"#.utf8)) == .done, "done")
check(SkjaldCloudLogic.jobState(httpStatus: 200, body: Data(#"{"status":"writing"}"#.utf8)) == .pending, "pending")
check(SkjaldCloudLogic.jobState(httpStatus: 200, body: Data(#"{"status":"failed"}"#.utf8)) == .gone, "failed")
check(SkjaldCloudLogic.jobState(httpStatus: 200, body: Data("<html>".utf8)) == .retryLater, "html")
check(SkjaldCloudLogic.jobState(httpStatus: 401, body: nil) == .unauthorized, "401")
check(SkjaldCloudLogic.jobState(httpStatus: 404, body: nil) == .gone, "404")
check(SkjaldCloudLogic.jobState(httpStatus: 503, body: nil) == .retryLater, "503")
check(SkjaldCloudLogic.idsToPoll(pending: ["a", "b", "a", "c"], notified: ["b"]) == ["a", "c"], "ids")
print("cloud account logic: all ok")
SW
swiftc -o "$W/t" "$SRC" "$W/main.swift"
"$W/t"
