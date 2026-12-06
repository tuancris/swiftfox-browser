import WebKit

let startURL = URL(string: "swiftfox://newtab")!
let homeURL = URL(string: "https://www.google.com")!

func isWebURL(_ url: URL) -> Bool {
    guard let scheme = url.scheme?.lowercased(), scheme == "http" || scheme == "https",
          let host = url.host, !host.isEmpty else { return false }
    return url.port.map { (0...65535).contains($0) } ?? true
}

func resolveAddress(_ input: String) -> URL? {
    let query = input.trimmingCharacters(in: .whitespacesAndNewlines)
    if query.isEmpty { return homeURL }

    if let delimiter = query.range(of: "://") {
        let scheme = query[..<delimiter.lowerBound]
        let schemeCharacters = CharacterSet(charactersIn: "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789+-.")
        if !scheme.isEmpty && scheme.unicodeScalars.allSatisfy(schemeCharacters.contains) {
            let authority = query[delimiter.upperBound...]
            guard let first = authority.first, !"/\\?#".contains(first),
                  let url = URL(string: query), isWebURL(url) else { return nil }
            return url
        }
    }

    if !query.contains(where: \.isWhitespace),
       var candidate = URLComponents(string: "https://\(query)"),
       let host = candidate.host?.lowercased(), candidate.user == nil, candidate.password == nil,
       let url = candidate.url, isWebURL(url) {
        let ipv4 = host.split(separator: ".")
        let loopback = ipv4.count == 4 && ipv4.first == "127" && ipv4.allSatisfy { UInt8($0) != nil }
        if host == "localhost" || host == "[::1]" || loopback {
            candidate.scheme = "http"
            return candidate.url
        }
        if host.contains(".") {
            if candidate.path.isEmpty && (candidate.query != nil || candidate.fragment != nil) {
                candidate.path = "/"
            }
            return candidate.url
        }
    }

    let unreserved = CharacterSet(charactersIn: "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-._~")
    guard let escaped = query.addingPercentEncoding(withAllowedCharacters: unreserved) else { return nil }
    return URL(string: "https://www.google.com/search?q=\(escaped)")
}

enum InternalPage: String, CaseIterable {
    case history, bookmarks, downloads, passwords, about

    var url: URL { URL(string: "swiftfox://\(rawValue)")! }

    init?(url: URL?) {
        guard let url else { return nil }
        guard let page = Self.allCases.first(where: { url == $0.url }) else { return nil }
        self = page
    }
}

final class TabModel {
    let id = UUID().uuidString
    var url: URL
    var title = ""
    var favicon = ""
    var iconPage: URL?
    var iconDocument = UUID()
    var stopped = false
    var zoom = 1.0
    var webView: WKWebView?
    var lastActive = ProcessInfo.processInfo.systemUptime
    var savedInteractionState: Data?
    var isSleeping = false
    var checkingSleep = false
    var keepAwake = false
    var hasUserEdits = false
    var openerID: String?
    var skipRestoreHistory = false
    var pendingHistoryTitleURL: URL?
    var observations: [NSKeyValueObservation] = []

    init(url: URL) {
        self.url = url
    }

    var displayTitle: String {
        if url == startURL { return "New Tab" }
        if !title.isEmpty { return title }
        if let page = InternalPage(url: url) { return page.rawValue.capitalized }
        return url.host ?? "New Tab"
    }
}

enum TabSleepTrigger {
    case idle, lowPower, warning, critical, manual

    func idleSeconds(backgroundIndex: Int) -> TimeInterval {
        let base: TimeInterval = switch self {
        case .idle: 180
        case .lowPower: 120
        case .warning: 15
        case .critical, .manual: 0
        }
        // Give the two most recently used background pages the usual grace period.
        return backgroundIndex >= 2 ? min(60, base) : base
    }
}

struct ClosedTab {
    let url: URL
    let title: String
    let zoom: Double
    let index: Int
    let keepAwake: Bool
    let interactionState: Data?

    init(_ tab: TabModel, index: Int) {
        url = tab.url
        title = tab.title
        zoom = tab.zoom
        self.index = index
        keepAwake = tab.keepAwake
        let state = tab.savedInteractionState ?? tab.webView?.interactionState as? Data
        interactionState = state.flatMap { $0.count <= 512 * 1024 ? $0 : nil }
    }

    func restore() -> TabModel {
        let tab = TabModel(url: url)
        tab.title = title
        tab.zoom = zoom
        tab.keepAwake = keepAwake
        tab.savedInteractionState = interactionState
        tab.isSleeping = interactionState != nil
        tab.skipRestoreHistory = true
        return tab
    }
}
