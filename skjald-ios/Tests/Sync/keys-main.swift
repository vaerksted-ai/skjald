import Foundation

var failures = 0
func check(_ ok: Bool, _ what: String, line: Int = #line) {
    if !ok { failures += 1; print("FAIL (line \(line)): \(what)") }
}

let k1 = [UInt8](repeating: 0x11, count: 32)
let k2 = [UInt8](repeating: 0x22, count: 32)

// Codec round trip
let rec = SyncKeyRecord(id: 0x01020304, bytes: k1, storedAt: 1_700_000_000.25)
let data = SyncKeyCodec.encode(rec)!
check(data.count == SyncKeyCodec.encodedLength && data.count == 45, "45 bytes stored")
check(data[0] == 1, "format version 1")
check(Array(data[1..<5]) == [1, 2, 3, 4], "key id is big endian")
check(SyncKeyCodec.decode(data) == rec, "round trip")
check(SyncKeyCodec.encode(SyncKeyRecord(id: 1, bytes: [1, 2, 3], storedAt: 0)) == nil, "a key is 32 bytes")
check(SyncKeyCodec.decode(Data([1, 2, 3])) == nil, "short data is no key")
var wrongVersion = data; wrongVersion[0] = 9
check(SyncKeyCodec.decode(wrongVersion) == nil, "unknown version is no key")
var nan = rec; nan.storedAt = .nan
check(SyncKeyCodec.decode(SyncKeyCodec.encode(nan)!) == nil, "a non-finite time is no key")

// Item names
check(SyncKeyCodec.itemName(accountId: "acct-1", keyId: 7) == "acct-1#7", "item name")
check(SyncKeyCodec.itemName(accountId: "acct-1", keyId: 7).hasPrefix(SyncKeyCodec.prefix(accountId: "acct-1")), "prefix")

// Current: newest stored, then higher id
let a = SyncKeyRecord(id: 5, bytes: k1, storedAt: 10), b = SyncKeyRecord(id: 3, bytes: k2, storedAt: 20)
check(SyncKeyCodec.current(of: [a, b])?.id == 3, "the most recently stored key is current")
check(SyncKeyCodec.current(of: [b, a])?.id == 3, "order does not matter")
check(SyncKeyCodec.current(of: [SyncKeyRecord(id: 1, bytes: k1, storedAt: 5), SyncKeyRecord(id: 9, bytes: k2, storedAt: 5)])?.id == 9, "a tie goes to the higher id")
check(SyncKeyCodec.current(of: []) == nil, "no keys, no current")

// The vault
let store = InMemorySyncKeychain()
var clock = Date(timeIntervalSince1970: 1_000)
let vault = SyncKeyVault(backend: store, now: { clock })
check(vault.current(accountId: "A") == nil && vault.key(accountId: "A", keyId: 1) == nil, "empty at first")
check(vault.put(accountId: "A", keyId: 1, bytes: k1), "put one")
check(vault.key(accountId: "A", keyId: 1)?.bytes == k1, "get it back")
check(vault.key(accountId: "A", keyId: 2) == nil, "another id is absent")
check(vault.key(accountId: "B", keyId: 1) == nil, "another account is absent")
clock = Date(timeIntervalSince1970: 500)  // the clock went backwards
check(vault.put(accountId: "A", keyId: 2, bytes: k2), "put a second")
check(vault.current(accountId: "A")?.id == 2, "the newest put is current even if the clock stepped back")
check(vault.key(accountId: "A", keyId: 1)?.bytes == k1, "the old key is still readable")
check(vault.put(accountId: "A", keyId: 1, bytes: k1), "putting the same key again is fine")
check(vault.current(accountId: "A")?.id == 2, "and does not make it current")
check(!vault.put(accountId: "A", keyId: 3, bytes: [1, 2]), "bytes that are not a key are refused")
check(vault.all(accountId: "A").count == 2, "two keys")
store.refusesWrites = true
check(!vault.put(accountId: "A", keyId: 4, bytes: k1), "a store that refuses is reported")
store.refusesWrites = false
store.isAvailable = false
check(!vault.isAvailable, "unavailable is reported, not mistaken for no key")
store.isAvailable = true
_ = vault.put(accountId: "B", keyId: 1, bytes: k2)
check(vault.removeAll(accountId: "A"), "remove all of one account")
check(vault.all(accountId: "A").isEmpty && vault.all(accountId: "B").count == 1, "and only that account")
// A damaged item is skipped, not fatal
_ = store.write(account: "B#9", data: Data([0, 0, 0]))
check(vault.all(accountId: "B").count == 1 && vault.key(accountId: "B", keyId: 9) == nil, "a damaged item is ignored")
// An item stored under another id than its name says is not trusted
_ = store.write(account: "B#7", data: SyncKeyCodec.encode(SyncKeyRecord(id: 8, bytes: k1, storedAt: 1))!)
check(vault.key(accountId: "B", keyId: 7) == nil, "an item whose id does not match its name is ignored")

if failures == 0 { print("sync key vault: all checks passed") } else { print("\(failures) failed"); exit(1) }
