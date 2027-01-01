import Foundation

/// Where the runner is: plain HTTP at an address on the tailnet.
struct Endpoint: Equatable, Codable {
    var host: String
    var port: Int

    static let defaultPort = 47600

    /// IPv6 literals need brackets in a URL.
    private var urlHost: String { host.contains(":") && !host.hasPrefix("[") ? "[\(host)]" : host }

    func url(_ path: String, scheme: String = "http", query: [URLQueryItem] = []) -> URL? {
        var components = URLComponents()
        components.scheme = scheme
        components.percentEncodedHost = urlHost
        components.port = port
        components.path = path
        if !query.isEmpty { components.queryItems = query }
        return components.url
    }
}

/// What the QR code on the Mac holds: `cormux://pair?host=…&port=…&code=…&name=…`.
struct PairingLink: Equatable {
    var endpoint: Endpoint
    var code: String
    var macName: String?

    init?(url: URL) {
        guard url.scheme?.lowercased() == "cormux",
              // `cormux://pair?…` puts `pair` in the host; `cormux:pair?…` in the path.
              (url.host ?? url.path).trimmingCharacters(in: CharacterSet(charactersIn: "/")) == "pair",
              let items = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems
        else { return nil }
        func item(_ name: String) -> String? {
            items.first { $0.name == name }?.value?.trimmingCharacters(in: .whitespacesAndNewlines)
        }
        guard let host = item("host"), Self.isHost(host),
              let code = item("code"), !code.isEmpty
        else { return nil }
        let port = item("port").flatMap(Int.init) ?? Endpoint.defaultPort
        guard Self.isPort(port) else { return nil }
        endpoint = Endpoint(host: host, port: port)
        self.code = code
        macName = item("name").flatMap { $0.isEmpty ? nil : $0 }
    }

    init?(string: String) {
        guard let url = URL(string: string.trimmingCharacters(in: .whitespacesAndNewlines)) else { return nil }
        self.init(url: url)
    }

    static func isPort(_ port: Int) -> Bool { (1...65535).contains(port) }

    /// A host name or address, and nothing that could turn the URL into another one.
    static func isHost(_ host: String) -> Bool {
        let allowed = CharacterSet.alphanumerics.union(CharacterSet(charactersIn: ".-:[]"))
        return !host.isEmpty && host.count <= 253 && host.unicodeScalars.allSatisfy(allowed.contains)
    }
}
