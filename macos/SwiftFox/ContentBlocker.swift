import WebKit

/// Blocks common ad and tracker requests with WebKit's native content rule lists.
/// Rules are compiled once and cached by WebKit, so this costs nothing per page load
/// and keeps ad scripts, iframes and their memory out of the page process.
@MainActor
final class ContentBlocker {
    static let shared = ContentBlocker()
    static let didChange = Notification.Name("SwiftFoxContentBlockerDidChange")
    private static let identifier = "swiftfox-blocklist-1"
    private static let enabledKey = "BlockAdsAndTrackers"

    private(set) var ruleList: WKContentRuleList?

    var isEnabled: Bool {
        get { UserDefaults.standard.object(forKey: Self.enabledKey) as? Bool ?? true }
        set {
            UserDefaults.standard.set(newValue, forKey: Self.enabledKey)
            NotificationCenter.default.post(name: Self.didChange, object: nil)
        }
    }

    /// The rule list to install on new pages, if blocking is on and the rules are ready.
    var activeRuleList: WKContentRuleList? { isEnabled ? ruleList : nil }

    func load() {
        guard let store = WKContentRuleListStore.default() else { return }
        store.lookUpContentRuleList(forIdentifier: Self.identifier) { [weak self] list, _ in
            if let list {
                self?.finish(list)
                return
            }
            store.compileContentRuleList(forIdentifier: Self.identifier,
                                         encodedContentRuleList: Self.rules) { list, error in
                if let error { NSLog("SwiftFox: content rules failed to compile: \(error)") }
                if let list { self?.finish(list) }
            }
        }
    }

    private func finish(_ list: WKContentRuleList) {
        ruleList = list
        NotificationCenter.default.post(name: Self.didChange, object: nil)
    }

    /// Third-party ad networks and trackers. Kept short and conservative so sign-in,
    /// payments and video players keep working.
    private static let blockedDomains = [
        "doubleclick.net", "googlesyndication.com", "googleadservices.com", "googletagservices.com",
        "google-analytics.com", "googletagmanager.com", "adservice.google.com",
        "amazon-adsystem.com", "adnxs.com", "adsrvr.org", "criteo.com", "criteo.net",
        "taboola.com", "outbrain.com", "pubmatic.com", "rubiconproject.com", "openx.net",
        "casalemedia.com", "smartadserver.com", "teads.tv", "mgid.com", "moatads.com",
        "scorecardresearch.com", "quantserve.com", "hotjar.com", "chartbeat.com",
        "adform.net", "bidswitch.net", "3lift.com", "sharethrough.com", "media.net",
        "yieldmo.com", "zemanta.com", "advertising.com", "serving-sys.com", "adsafeprotected.com",
    ]

    private static var rules: String {
        var rules: [[String: Any]] = []
        for domain in blockedDomains {
            let escaped = domain.replacingOccurrences(of: ".", with: "\\.")
            rules.append([
                "trigger": ["url-filter": "^https?://([^/]+\\.)?\(escaped)[:/]", "load-type": ["third-party"]],
                "action": ["type": "block"],
            ])
        }
        // YouTube's first-party ad and ad-measurement endpoints.
        for path in ["pagead/", "api/stats/ads", "ptracking", "pcs/activeview", "get_midroll_info"] {
            rules.append([
                "trigger": ["url-filter": "^https?://([^/]+\\.)?youtube\\.com/\(path)"],
                "action": ["type": "block"],
            ])
        }
        let data = (try? JSONSerialization.data(withJSONObject: rules)) ?? Data("[]".utf8)
        return String(decoding: data, as: UTF8.self)
    }
}
