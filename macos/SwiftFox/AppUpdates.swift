import AppKit

/// Checks GitHub Releases for a newer SwiftFox build.
/// One HTTPS request at launch (at most once a day) and on demand; nothing runs in the background.
@MainActor
final class AppUpdates {
    static let repository = "tuancris/swiftfox-browser"
    private static let releasesPage = URL(string: "https://github.com/\(repository)/releases/latest")!
    private static let latestAPI = URL(string: "https://api.github.com/repos/\(repository)/releases/latest")!
    private static let lastCheckKey = "LastUpdateCheck"

    private var currentVersion: String {
        Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "0"
    }

    func start() {
        let defaults = UserDefaults.standard
        let last = defaults.object(forKey: Self.lastCheckKey) as? Date ?? .distantPast
        guard Date().timeIntervalSince(last) > 24 * 60 * 60 else { return }
        defaults.set(Date(), forKey: Self.lastCheckKey)
        Task { await check(userInitiated: false) }
    }

    func stop() {}

    func checkNow() {
        Task { await check(userInitiated: true) }
    }

    private func check(userInitiated: Bool) async {
        var request = URLRequest(url: Self.latestAPI, timeoutInterval: 15)
        request.setValue("application/vnd.github+json", forHTTPHeaderField: "Accept")
        guard let (data, response) = try? await URLSession.shared.data(for: request),
              (response as? HTTPURLResponse)?.statusCode == 200,
              let json = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let tag = json["tag_name"] as? String else {
            if userInitiated { showStatus("Could not check for updates", "Check your internet connection and try again.") }
            return
        }
        let latest = tag.hasPrefix("v") ? String(tag.dropFirst()) : tag
        guard Self.isNewer(latest, than: currentVersion) else {
            if userInitiated { showStatus("SwiftFox is up to date", "You have the latest version (\(currentVersion)).") }
            return
        }
        let alert = NSAlert()
        alert.messageText = "SwiftFox \(latest) is available"
        alert.informativeText = "You have version \(currentVersion). Download the new version from GitHub?"
        alert.addButton(withTitle: "Download")
        alert.addButton(withTitle: "Later")
        if alert.runModal() == .alertFirstButtonReturn {
            let page = (json["html_url"] as? String).flatMap(URL.init(string:)) ?? Self.releasesPage
            NSWorkspace.shared.open(page)
        }
    }

    static func isNewer(_ candidate: String, than current: String) -> Bool {
        let parse = { (text: String) in text.split(separator: ".").map { Int($0.prefix { $0.isNumber }) ?? 0 } }
        let a = parse(candidate), b = parse(current)
        for index in 0..<max(a.count, b.count) {
            let x = index < a.count ? a[index] : 0, y = index < b.count ? b[index] : 0
            if x != y { return x > y }
        }
        return false
    }

    private func showStatus(_ title: String, _ detail: String) {
        let alert = NSAlert()
        alert.messageText = title
        alert.informativeText = detail
        if let window = NSApp.keyWindow { alert.beginSheetModal(for: window) } else { alert.runModal() }
    }
}
