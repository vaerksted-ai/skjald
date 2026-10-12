import Foundation
import Security

/// The Keychain behind `SyncKeyVault`, and the object the Rust core asks for the key (the FFI's `SyncKeyStore`).
///
/// CHOICE (docs/SYNC_DESIGN.md section 8 asks for it): the account data key is an iCloud Keychain item
/// (`kSecAttrSynchronizable = true`) with `kSecAttrAccessibleAfterFirstUnlock`. So it is NOT this-device-only:
/// a second iPhone or iPad on the same Apple Account finds the key and needs no recovery code; Apple keeps iCloud
/// Keychain end-to-end encrypted, so neither Apple nor Skjald Cloud can read it. A device with no iCloud Keychain, and the
/// day every device is gone, uses the recovery code. `AfterFirstUnlock` (not `WhenUnlocked`) lets the background
/// sync task read the key while the phone is locked. The key is never written to UserDefaults, a file or a log.
///
/// Deleting an item with `kSecAttrSynchronizableAny` also deletes it on the person's other Apple devices. Only
/// `removeKeys` does that, and nothing in the app calls it today (turning sync off keeps the key).
final class SecSyncKeychain: SyncKeychainBackend {
    private let service = "skjald.vaerksted.ai.sync.key"

    /// Items a query may match, synchronized or not.
    private func match(_ account: String? = nil) -> [String: Any] {
        var q: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrSynchronizable as String: kSecAttrSynchronizableAny,
        ]
        if let account { q[kSecAttrAccount as String] = account }
        return q
    }

    /// The OSStatus of the last operation that failed (a number, never a key).
    private(set) var lastFailure: OSStatus?

    var isAvailable: Bool {
        var q = match("probe")
        q[kSecReturnData as String] = true
        q[kSecMatchLimit as String] = kSecMatchLimitOne
        let status = SecItemCopyMatching(q as CFDictionary, nil)
        if status != errSecSuccess && status != errSecItemNotFound { lastFailure = status }
        return status == errSecSuccess || status == errSecItemNotFound
    }

    func write(account: String, data: Data) -> Bool {
        let update = SecItemUpdate(match(account) as CFDictionary, [kSecValueData as String: data] as CFDictionary)
        if update == errSecSuccess { return true }
        guard update == errSecItemNotFound else { lastFailure = update; NSLog("[skjald-sync] keychain update failed: \(update)"); return false }
        var add = match(account)
        add[kSecAttrSynchronizable as String] = true
        add[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlock
        add[kSecValueData as String] = data
        let status = SecItemAdd(add as CFDictionary, nil)
        if status != errSecSuccess { lastFailure = status; NSLog("[skjald-sync] keychain add failed: \(status)") }
        return status == errSecSuccess
    }

    func read(account: String) -> Data? {
        var q = match(account)
        q[kSecReturnData as String] = true
        q[kSecMatchLimit as String] = kSecMatchLimitOne
        var out: AnyObject?
        guard SecItemCopyMatching(q as CFDictionary, &out) == errSecSuccess else { return nil }
        return out as? Data
    }

    func accounts(prefix: String) -> [String] {
        var q = match()
        q[kSecReturnAttributes as String] = true
        q[kSecMatchLimit as String] = kSecMatchLimitAll
        var out: AnyObject?
        guard SecItemCopyMatching(q as CFDictionary, &out) == errSecSuccess, let rows = out as? [[String: Any]] else { return [] }
        return rows.compactMap { $0[kSecAttrAccount as String] as? String }.filter { $0.hasPrefix(prefix) }
    }

    func removeAll(prefix: String) -> Bool {
        for name in accounts(prefix: prefix) {
            let status = SecItemDelete(match(name) as CFDictionary)
            if status != errSecSuccess && status != errSecItemNotFound { lastFailure = status; return false }
        }
        return true
    }

    /// Writes, reads back and removes a throwaway item: does this build get a working Keychain at all?
    func roundTrips() -> Bool {
        let name = "selftest-\(UUID().uuidString)"
        let data = Data([1, 2, 3])
        defer { _ = SecItemDelete(match(name) as CFDictionary) }
        return write(account: name, data: data) && read(account: name) == data
    }
}

/// The Rust core's key store (`sync_set_key_store`). All the logic is `SyncKeyVault`; this maps its types to the FFI's.
final class KeychainSyncKeyStore: SyncKeyStore, @unchecked Sendable {
    private let vault: SyncKeyVault

    init(vault: SyncKeyVault) { self.vault = vault }

    /// The store the app registers. On a device, the Keychain. In a Debug build on the Simulator an unsigned build has
    /// no usable Keychain (no access group), so keys fall back to memory there: they last until the app quits, which
    /// is enough to try the screens and never happens in a build that ships.
    static func makeDefault() -> KeychainSyncKeyStore {
        let keychain = SecSyncKeychain()
        #if DEBUG && targetEnvironment(simulator)
        if !keychain.roundTrips() {
            NSLog("[skjald-sync] no usable Keychain in this Simulator build; sync keys are kept in memory")
            return KeychainSyncKeyStore(vault: SyncKeyVault(backend: InMemorySyncKeychain()))
        }
        #endif
        return KeychainSyncKeyStore(vault: SyncKeyVault(backend: keychain))
    }

    func available() -> Bool { vault.isAvailable }

    func getKey(accountId: String, keyId: UInt32) -> SyncKey? {
        vault.key(accountId: accountId, keyId: keyId).map { SyncKey(id: $0.id, bytes: Data($0.bytes)) }
    }

    func currentKey(accountId: String) -> SyncKey? {
        vault.current(accountId: accountId).map { SyncKey(id: $0.id, bytes: Data($0.bytes)) }
    }

    func putKey(accountId: String, key: SyncKey) -> Bool {
        vault.put(accountId: accountId, keyId: key.id, bytes: [UInt8](key.bytes))
    }

    func removeKeys(accountId: String) -> Bool { vault.removeAll(accountId: accountId) }
}
