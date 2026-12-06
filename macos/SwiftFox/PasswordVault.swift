import CryptoKit
import Foundation
import LocalAuthentication
import Security

/// A saved sign-in. Stored only on this Mac, inside an AES-GCM encrypted file whose
/// key lives in the login Keychain. Nothing is ever sent over the network.
struct SavedPassword: Codable, Equatable {
    var id: String
    var origin: String
    var username: String
    var password: String
    var created: Date
    var lastUsed: Date

    var host: String { URL(string: origin)?.host ?? origin }
}

private struct VaultContents: Codable {
    var version = 1
    var passwords: [SavedPassword] = []
    var neverSave: [String] = []
}

enum PasswordVaultError: Error {
    case keychain(OSStatus)
    case corrupt
}

final class PasswordVault {
    static let shared = PasswordVault()

    private let fileURL: URL
    private var contents = VaultContents()
    private var key: SymmetricKey?
    private var loaded = false
    private(set) var revision = 0

    private static let keychainService = "SwiftFox Password Vault"
    private static let keychainAccount = "vault-key"

    private init() {
        let appSupport = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first!
        let directory = appSupport.appendingPathComponent("SwiftFox", isDirectory: true)
        try? FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        fileURL = directory.appendingPathComponent("passwords.vault")
    }

    /// The origin a credential belongs to. Only secure pages (and localhost for development) qualify.
    static func origin(protocol scheme: String, host: String, port: Int) -> String? {
        let scheme = scheme.lowercased()
        let host = host.lowercased()
        guard !host.isEmpty else { return nil }
        let local = host == "localhost" || host == "127.0.0.1" || host == "[::1]" || host == "::1"
        guard scheme == "https" || (scheme == "http" && local) else { return nil }
        let defaultPort = scheme == "https" ? 443 : 80
        let shownHost = host.contains(":") && !host.hasPrefix("[") ? "[\(host)]" : host
        return port == 0 || port == defaultPort ? "\(scheme)://\(shownHost)" : "\(scheme)://\(shownHost):\(port)"
    }

    // MARK: Queries

    func credentials(for origin: String) -> [SavedPassword] {
        guard ensureLoaded() else { return [] }
        return contents.passwords.filter { $0.origin == origin }.sorted { $0.lastUsed > $1.lastUsed }
    }

    func hasCredentials(for origin: String) -> Bool {
        guard FileManager.default.fileExists(atPath: fileURL.path) else { return false }
        return !credentials(for: origin).isEmpty
    }

    func all() -> [SavedPassword] {
        guard ensureLoaded() else { return [] }
        return contents.passwords.sorted {
            $0.host == $1.host ? $0.username < $1.username : $0.host < $1.host
        }
    }

    func password(id: String) -> SavedPassword? {
        guard ensureLoaded() else { return nil }
        return contents.passwords.first { $0.id == id }
    }

    func isNeverSave(_ origin: String) -> Bool {
        ensureLoaded() && contents.neverSave.contains(origin)
    }

    enum SaveDecision { case none, save, update(SavedPassword) }

    func decision(origin: String, username: String, password: String) -> SaveDecision {
        guard ensureLoaded(), !password.isEmpty, !contents.neverSave.contains(origin) else { return .none }
        if let existing = contents.passwords.first(where: { $0.origin == origin && $0.username == username }) {
            return existing.password == password ? .none : .update(existing)
        }
        return .save
    }

    // MARK: Changes

    func save(origin: String, username: String, password: String) throws {
        guard ensureLoaded() else { throw PasswordVaultError.corrupt }
        let now = Date()
        try change { contents in
            if let index = contents.passwords.firstIndex(where: { $0.origin == origin && $0.username == username }) {
                contents.passwords[index].password = password
                contents.passwords[index].lastUsed = now
            } else {
                contents.passwords.append(SavedPassword(id: UUID().uuidString, origin: origin, username: username,
                                                        password: password, created: now, lastUsed: now))
            }
        }
    }

    func markUsed(id: String) {
        guard ensureLoaded(), let index = contents.passwords.firstIndex(where: { $0.id == id }) else { return }
        try? change { $0.passwords[index].lastUsed = Date() }
    }

    func remove(id: String) throws {
        guard ensureLoaded() else { throw PasswordVaultError.corrupt }
        try change { $0.passwords.removeAll { $0.id == id } }
    }

    func neverSave(_ origin: String) throws {
        guard ensureLoaded() else { throw PasswordVaultError.corrupt }
        if !contents.neverSave.contains(origin) {
            try change { $0.neverSave.append(origin) }
        }
    }

    private func change(_ update: (inout VaultContents) -> Void) throws {
        var next = contents
        update(&next)
        try persist(next)
        contents = next
    }

    func blockedOrigins() -> [String] {
        ensureLoaded() ? contents.neverSave.sorted() : []
    }

    func unblock(_ origin: String) throws {
        guard ensureLoaded() else { throw PasswordVaultError.corrupt }
        try change { $0.neverSave.removeAll { $0 == origin } }
    }

    // MARK: User verification

    /// Asks for Touch ID or the Mac login password before revealing a password.
    func authenticate(reason: String, completion: @escaping (Bool) -> Void) {
        let context = LAContext()
        var error: NSError?
        guard context.canEvaluatePolicy(.deviceOwnerAuthentication, error: &error) else {
            completion(false)
            return
        }
        context.evaluatePolicy(.deviceOwnerAuthentication, localizedReason: reason) { success, _ in
            DispatchQueue.main.async { completion(success) }
        }
    }

    // MARK: Storage

    @discardableResult
    private func ensureLoaded() -> Bool {
        if loaded { return true }
        guard FileManager.default.fileExists(atPath: fileURL.path) else {
            loaded = true
            return true
        }
        do {
            let sealed = try AES.GCM.SealedBox(combined: Data(contentsOf: fileURL))
            let data = try AES.GCM.open(sealed, using: try vaultKey(create: false))
            contents = try JSONDecoder().decode(VaultContents.self, from: data)
            loaded = true
        } catch {
            NSLog("SwiftFox password vault could not be opened: %@", String(describing: error))
        }
        return loaded
    }

    private func persist(_ contents: VaultContents) throws {
        let data = try JSONEncoder().encode(contents)
        let sealed = try AES.GCM.seal(data, using: try vaultKey(create: true))
        guard let combined = sealed.combined else { throw PasswordVaultError.corrupt }
        try combined.write(to: fileURL, options: .atomic)
        try? FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: fileURL.path)
        revision &+= 1
    }

    private func vaultKey(create: Bool) throws -> SymmetricKey {
        if let key { return key }
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: Self.keychainService,
            kSecAttrAccount as String: Self.keychainAccount,
            kSecReturnData as String: true,
            kSecMatchLimit as String: kSecMatchLimitOne,
        ]
        var item: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &item)
        if status == errSecSuccess, let data = item as? Data, data.count == 32 {
            let key = SymmetricKey(data: data)
            self.key = key
            return key
        }
        guard status == errSecItemNotFound, create else { throw PasswordVaultError.keychain(status) }

        let key = SymmetricKey(size: .bits256)
        let data = key.withUnsafeBytes { Data($0) }
        let add: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: Self.keychainService,
            kSecAttrAccount as String: Self.keychainAccount,
            kSecAttrLabel as String: "SwiftFox Password Vault",
            kSecAttrAccessible as String: kSecAttrAccessibleWhenUnlockedThisDeviceOnly,
            kSecValueData as String: data,
        ]
        let added = SecItemAdd(add as CFDictionary, nil)
        guard added == errSecSuccess else { throw PasswordVaultError.keychain(added) }
        self.key = key
        return key
    }
}
