import Darwin
import Foundation

/// How much memory iOS counts against this app (its footprint: what decides when it is killed), for the messages that
/// have to say that the phone ran out. Nothing is recorded or sent.
enum ProcessMemory {
    /// The footprint in megabytes, or nil when the system will not say.
    static func footprintMB() -> Int? {
        var info = task_vm_info_data_t()
        var count = mach_msg_type_number_t(MemoryLayout<task_vm_info_data_t>.size / MemoryLayout<integer_t>.size)
        let status = withUnsafeMutablePointer(to: &info) { pointer in
            pointer.withMemoryRebound(to: integer_t.self, capacity: Int(count)) {
                task_info(mach_task_self_, task_flavor_t(TASK_VM_INFO), $0, &count)
            }
        }
        guard status == KERN_SUCCESS else { return nil }
        return Int(info.phys_footprint / 1_048_576)
    }
}
