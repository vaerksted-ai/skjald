import Foundation

/// Rules for a long on-device meeting on a phone that can run out of memory or get hot. Pure: the callers read the numbers
/// (`os_proc_available_memory()`, `ProcessInfo`) and these decide. Tested by scripts/test-runtime-safeguards.sh.
enum RuntimeSafeguards {
    // MARK: Memory

    /// Room the write-up model's context and the app's own work need on top of the weights (est., not measured on a phone).
    static let headroomMB = 300
    /// The KV cache costs about this per context token for the 1B to 4B models in use (est.).
    static let kvBytesPerToken = 150_000

    /// How much the model will want: its file (llama.cpp maps it), the context and a margin.
    static func writeUpNeedMB(modelBytes: Int64, contextTokens: Int) -> Int {
        let weights = Int(modelBytes / 1_048_576)
        let kv = contextTokens * kvBytesPerToken / 1_048_576
        return weights + kv + headroomMB
    }

    enum MemoryVerdict: Equatable {
        case enough
        /// The text carries the words `FailureText` already maps to "the phone ran out of memory".
        case notEnough(message: String)
    }

    /// `availableMB` is `os_proc_available_memory()` in MB, nil when the system will not say (then nothing is refused: a
    /// guess would block a write-up that would have worked).
    static func writeUpMemory(availableMB: Int?, needMB: Int) -> MemoryVerdict {
        guard let availableMB else { return .enough }
        if availableMB >= needMB { return .enough }
        return .notEnough(message: "Not enough memory to load the language model (\(availableMB) MB free, about \(needMB) MB needed). Close other apps and try again.")
    }

    /// What a memory warning frees. During a take only the speech model can go (it loads again on the next speech); the
    /// take, its audio and the transcript so far are not touched.
    static func shouldReleaseSpeechModelOnWarning(writingUp: Bool) -> Bool {
        // A write-up has already freed it, and the generator needs what is left.
        !writingUp
    }

    // MARK: Heat and Low Power Mode

    /// llama.cpp threads: the usual half of the cores plus two, and half of that when hot or in Low Power Mode.
    static func llamaThreads(cores: Int, load: DeviceLoad) -> Int {
        let usual = max(1, cores / 2 + 2)
        return load.reduced ? max(1, usual / 2) : usual
    }

    /// Whether a write-up should wait. Only while critically hot: serious heat and Low Power Mode run it with fewer threads,
    /// because a person who just stopped a meeting wants the outcome.
    static func deferWriteUp(_ load: DeviceLoad) -> Bool { load.thermal >= 3 }

    static let deferredMessage = "The phone is too hot to write this up right now. Let it cool down, then use \u{201C}Write it up again\u{201D}."
}

#if canImport(UIKit)
import UIKit
import os

/// Reads the two system values.
enum DeviceLoadReader {
    static var current: DeviceLoad {
        let info = ProcessInfo.processInfo
        let thermal: Int
        switch info.thermalState {
        case .nominal: thermal = 0
        case .fair: thermal = 1
        case .serious: thermal = 2
        case .critical: thermal = 3
        @unknown default: thermal = 1
        }
        return DeviceLoad(thermal: thermal, lowPower: info.isLowPowerModeEnabled)
    }

    /// The free memory iOS will still give this app, in MB; nil on the Simulator or when it says 0.
    static func availableMemoryMB() -> Int? {
        #if targetEnvironment(simulator)
        return nil
        #else
        let bytes = os_proc_available_memory()
        return bytes > 0 ? bytes / 1_048_576 : nil
        #endif
    }
}
#endif
