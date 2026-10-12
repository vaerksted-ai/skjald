import Foundation

// Where the account data key lives, as pure logic over a small storage protocol (T-28, docs/SYNC_DESIGN.md section 8).
// Foundation only, so scripts/test-sync-keys.sh checks it on the Mac. The Keychain itself is `SyncKeychain.swift`.
//
// What is stored is the 32-byte key and the number records carry (its id). Nothing here logs, prints or formats a
// key: a key must never reach a log line, a crash report or UserDefaults.

/// One key as the store keeps it. `storedAt` makes "the key most recently stored" (the FFI's `current_key`) an answer
/// that does not depend on the order a Keychain happens to list items in.
struct SyncKeyRecord: Equatable {
    var id: UInt32
    var bytes: [UInt8]
    var storedAt: TimeInterval

    static let byteCount = 32
}

/// The storage the vault needs. The Keychain implements it; tests and the Simulator fallback use memory.
protocol SyncKeychainBackend: AnyObject {
    /// False while the store cannot be read (the phone is locked before its first unlock, no access).
    var isAvailable: Bool { get }
    /// Adds or replaces the item. False if the store refused.
    func write(account: String, data: Data) -> Bool
    func read(account: String) -> Data?
    /// The item names that start with `prefix`.
    func accounts(prefix: String) -> [String]
    /// Removes every item whose name starts with `prefix`. False if the store refused.
    func removeAll(prefix: String) -> Bool
}

enum SyncKeyCodec {
    private static let version: UInt8 = 1
    /// version (1) + key id (4) + storedAt (8) + key (32).
    static let encodedLength = 1 + 4 + 8 + SyncKeyRecord.byteCount

    /// The item name for one key of one account: "<account>#<keyId>".
    static func itemName(accountId: String, keyId: UInt32) -> String { "\(accountId)#\(keyId)" }
    static func prefix(accountId: String) -> String { "\(accountId)#" }

    static func encode(_ key: SyncKeyRecord) -> Data? {
        guard key.bytes.count == SyncKeyRecord.byteCount else { return nil }
        var out = Data([version])
        withUnsafeBytes(of: key.id.bigEndian) { out.append(contentsOf: $0) }
        withUnsafeBytes(of: key.storedAt.bitPattern.bigEndian) { out.append(contentsOf: $0) }
        out.append(contentsOf: key.bytes)
        return out
    }

    static func decode(_ data: Data) -> SyncKeyRecord? {
        let b = [UInt8](data)
        guard b.count == encodedLength, b[0] == version else { return nil }
        let id = b[1..<5].reduce(UInt32(0)) { ($0 << 8) | UInt32($1) }
        let bits = b[5..<13].reduce(UInt64(0)) { ($0 << 8) | UInt64($1) }
        let storedAt = TimeInterval(bitPattern: bits)
        guard storedAt.isFinite else { return nil }
        return SyncKeyRecord(id: id, bytes: Array(b[13...]), storedAt: storedAt)
    }

    /// The key most recently stored; on a tie the higher id.
    static func current(of keys: [SyncKeyRecord]) -> SyncKeyRecord? {
        keys.max { a, b in a.storedAt != b.storedAt ? a.storedAt < b.storedAt : a.id < b.id }
    }
}

/// The key store the sync engine asks (through the FFI trait). Several keys per account, one current.
final class SyncKeyVault {
    private let backend: SyncKeychainBackend
    private let now: () -> Date

    init(backend: SyncKeychainBackend, now: @escaping () -> Date = Date.init) {
        self.backend = backend
        self.now = now
    }

    var isAvailable: Bool { backend.isAvailable }

    func key(accountId: String, keyId: UInt32) -> SyncKeyRecord? {
        guard let data = backend.read(account: SyncKeyCodec.itemName(accountId: accountId, keyId: keyId)),
              let record = SyncKeyCodec.decode(data), record.id == keyId else { return nil }
        return record
    }

    func all(accountId: String) -> [SyncKeyRecord] {
        backend.accounts(prefix: SyncKeyCodec.prefix(accountId: accountId)).compactMap { name in
            backend.read(account: name).flatMap(SyncKeyCodec.decode)
        }
    }

    func current(accountId: String) -> SyncKeyRecord? { SyncKeyCodec.current(of: all(accountId: accountId)) }

    /// Stores a key (32 bytes). Storing the key that is already there changes nothing. False if the bytes are not a
    /// key or the store refused.
    @discardableResult
    func put(accountId: String, keyId: UInt32, bytes: [UInt8]) -> Bool {
        guard bytes.count == SyncKeyRecord.byteCount else { return false }
        if let existing = key(accountId: accountId, keyId: keyId), existing.bytes == bytes { return true }
        // Strictly after every key already stored, so the newest put is the current one even if the clock stepped back.
        let latest = all(accountId: accountId).map(\.storedAt).max() ?? 0
        let stamp = max(now().timeIntervalSince1970, latest + 0.001)
        guard let data = SyncKeyCodec.encode(SyncKeyRecord(id: keyId, bytes: bytes, storedAt: stamp)) else { return false }
        return backend.write(account: SyncKeyCodec.itemName(accountId: accountId, keyId: keyId), data: data)
    }

    @discardableResult
    func removeAll(accountId: String) -> Bool { backend.removeAll(prefix: SyncKeyCodec.prefix(accountId: accountId)) }
}

/// Keys in memory: the debug fallback where the Simulator has no usable Keychain, and the tests. Lost at relaunch.
final class InMemorySyncKeychain: SyncKeychainBackend {
    private var items: [String: Data] = [:]
    private let lock = NSLock()
    var isAvailable: Bool = true
    var refusesWrites = false

    func write(account: String, data: Data) -> Bool {
        lock.lock(); defer { lock.unlock() }
        if refusesWrites { return false }
        items[account] = data
        return true
    }

    func read(account: String) -> Data? { lock.lock(); defer { lock.unlock() }; return items[account] }

    func accounts(prefix: String) -> [String] {
        lock.lock(); defer { lock.unlock() }
        return items.keys.filter { $0.hasPrefix(prefix) }.sorted()
    }

    func removeAll(prefix: String) -> Bool {
        lock.lock(); defer { lock.unlock() }
        for k in items.keys where k.hasPrefix(prefix) { items[k] = nil }
        return true
    }
}
