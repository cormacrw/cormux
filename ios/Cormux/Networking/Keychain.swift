import Foundation
import Security

/// Where the runner's token is kept. A protocol so tests can keep it in memory.
protocol TokenStore: AnyObject {
    func read() -> String?
    func write(_ token: String) throws
    func delete()
}

/// The token in the Keychain, readable once the phone has been unlocked since it started, and
/// never copied to another device or a backup.
final class KeychainTokenStore: TokenStore {
    private let service: String
    private let account = "runner-token"

    init(service: String = Bundle.main.bundleIdentifier ?? "com.cormacrw.cormux.ios") {
        self.service = service
    }

    private var query: [String: Any] {
        [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
        ]
    }

    func read() -> String? {
        var query = query
        query[kSecReturnData as String] = true
        query[kSecMatchLimit as String] = kSecMatchLimitOne
        var item: CFTypeRef?
        guard SecItemCopyMatching(query as CFDictionary, &item) == errSecSuccess,
              let data = item as? Data
        else { return nil }
        return String(data: data, encoding: .utf8)
    }

    func write(_ token: String) throws {
        delete()
        var attributes = query
        attributes[kSecValueData as String] = Data(token.utf8)
        attributes[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
        let status = SecItemAdd(attributes as CFDictionary, nil)
        guard status == errSecSuccess else {
            throw NSError(domain: NSOSStatusErrorDomain, code: Int(status), userInfo: [
                NSLocalizedDescriptionKey: "The pairing token couldn't be saved to the Keychain.",
            ])
        }
    }

    func delete() {
        SecItemDelete(query as CFDictionary)
    }
}

final class MemoryTokenStore: TokenStore {
    private var token: String?
    init(_ token: String? = nil) { self.token = token }
    func read() -> String? { token }
    func write(_ token: String) throws { self.token = token }
    func delete() { token = nil }
}
