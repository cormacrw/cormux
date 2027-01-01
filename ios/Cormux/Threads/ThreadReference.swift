import Foundation

/// Something a thread's agent attached to its work with `attach_entity`, as the Mac's
/// References card shows it.
struct ThreadReference: Equatable, Identifiable {
    /// What it is, judged from its URL, for its icon.
    enum Kind: Equatable {
        case pullRequest, issue, ticket, doc, link
    }

    var name: String
    var url: URL
    var kind: Kind
    /// Where it lives, under its name: `acme/app`, `linear.app`.
    var source: String

    var id: URL { url }

    /// Nil when the agent attached something that isn't a URL the phone can open.
    init?(name: String, url string: String) {
        guard let url = URL(string: string), url.scheme != nil else { return nil }
        self.name = name
        self.url = url
        (kind, source) = Self.look(url)
    }

    /// The rows a thread shows, skipping ones it can't open and `shown`, a link already on screen.
    static func list(_ rows: [EntityRow], without shown: URL?) -> [ThreadReference] {
        func key(_ url: URL) -> String {
            var text = url.absoluteString.lowercased()
            while text.hasSuffix("/") { text.removeLast() }
            return text
        }
        let skip = shown.map(key)
        return rows.compactMap { ThreadReference(name: $0.name, url: $0.url) }.filter { key($0.url) != skip }
    }

    private static let ticketHosts = [
        "linear.app", "app.clickup.com", "atlassian.net", "trello.com", "app.asana.com", "app.shortcut.com",
    ]
    private static let docHosts = [
        "docs.google.com", "notion.so", "www.notion.so", "notion.site", "confluence", "figma.com", "www.figma.com",
    ]

    private static func matches(_ host: String, _ patterns: [String]) -> Bool {
        patterns.contains { pattern in
            host == pattern || host.hasSuffix(".\(pattern)")
                // Self-hosted Confluence and Jira keep the product in the host.
                || (!pattern.contains(".") && host.contains(pattern))
        }
    }

    /// `entityLook` in `src/lib/thread/entities.ts`.
    static func look(_ url: URL) -> (Kind, String) {
        guard let host = url.host?.lowercased(), !host.isEmpty else { return (.link, url.absoluteString) }
        let path = url.path.split(separator: "/").map(String.init)
        if host == "github.com" || host.hasSuffix(".github.com") {
            let repo = path.prefix(2).joined(separator: "/")
            let section = path.count > 2 ? path[2] : nil
            if section == "pull" || section == "pulls" { return (.pullRequest, repo) }
            if section == "issues" { return (.issue, repo) }
            return (.link, repo.isEmpty ? host : repo)
        }
        if host == "gitlab.com" && path.contains("merge_requests") { return (.pullRequest, host) }
        if matches(host, ticketHosts) || host.contains("jira") { return (.ticket, host) }
        if matches(host, docHosts) { return (.doc, host) }
        return (.link, host.hasPrefix("www.") ? String(host.dropFirst(4)) : host)
    }
}
