import WebKit

func javascriptJSON(_ value: Any) -> String {
    guard let data = try? JSONSerialization.data(withJSONObject: value, options: [.fragmentsAllowed]),
          let json = String(data: data, encoding: .utf8) else { return "null" }
    return json
}

final class BrowserResources: NSObject, WKURLSchemeHandler {
    static let toolbarURL = URL(string: "swiftfox-ui://local/")!
    private static let toolbar = resource("chrome")
    private static let toolbarIconURL = URL(string: "swiftfox-ui://local/app-icon.png")!
    private static let toolbarIcon = Bundle.main.url(forResource: "app-icon", withExtension: "png")
        .flatMap { try? Data(contentsOf: $0) }
    private static let library = resource("library")
    private let incognito: Bool

    init(incognito: Bool) {
        self.incognito = incognito
    }

    private static func resource(_ name: String) -> String {
        guard let url = Bundle.main.url(forResource: name, withExtension: "html"),
              let html = try? String(contentsOf: url, encoding: .utf8) else {
            preconditionFailure("Missing bundled SwiftFox resource: \(name).html")
        }
        return html
    }

    func webView(_ webView: WKWebView, start task: WKURLSchemeTask) {
        guard let url = task.request.url else { task.didFailWithError(URLError(.badURL)); return }
        if url == Self.toolbarIconURL, let icon = Self.toolbarIcon {
            task.didReceive(URLResponse(url: url, mimeType: "image/png", expectedContentLength: icon.count, textEncodingName: nil))
            task.didReceive(icon)
            task.didFinish()
            return
        }

        let html: String
        if url == Self.toolbarURL {
            html = Self.toolbar
        } else if let page = InternalPage(url: url) {
            html = document(page)
        } else {
            task.didFailWithError(URLError(.resourceUnavailable))
            return
        }
        let data = Data(html.utf8)
        task.didReceive(URLResponse(url: url, mimeType: "text/html", expectedContentLength: data.count, textEncodingName: "UTF-8"))
        task.didReceive(data)
        task.didFinish()
    }

    func webView(_ webView: WKWebView, stop task: WKURLSchemeTask) {}

    private func escape(_ text: String) -> String {
        text.replacingOccurrences(of: "&", with: "&amp;")
            .replacingOccurrences(of: "<", with: "&lt;")
            .replacingOccurrences(of: ">", with: "&gt;")
            .replacingOccurrences(of: "\"", with: "&quot;")
            .replacingOccurrences(of: "'", with: "&#39;")
    }

    private func row(title: String, url: String, prefix: String = "", suffix: String = "") -> String {
        let label = escape(title)
        let link = escape(url)
        let query = escape("\(title) \(url)".lowercased())
        return """
            <div class="row" data-q="\(query)">\(prefix)<div><a href="\(link)">\(label)</a><div class="u">\(link)</div></div>\(suffix)</div>
            """
    }

    func bookmarkRows() -> String {
        BookmarkManager.shared.getAll().compactMap { item in
            guard let url = URL(string: item.urlString), isWebURL(url) else { return nil }
            return row(title: item.title, url: item.urlString, suffix: """
                <button type="button" class="remove" data-url="\(escape(item.urlString))" aria-label="Delete \(escape(item.title))">Delete</button>
                """)
        }.joined()
    }

    private func historyRows() -> String {
        if incognito { return "" }
        let date = DateFormatter()
        date.locale = Locale(identifier: "en_US_POSIX")
        date.dateFormat = "EEEE, dd MMM yyyy"
        let time = DateFormatter()
        time.dateFormat = "HH:mm"
        var previousDay = ""
        var rows = ""
        for item in HistoryManager.shared.getAll().prefix(400) {
            guard let url = URL(string: item.urlString), isWebURL(url) else { continue }
            let day = date.string(from: item.timestamp)
            if previousDay != day {
                rows += "<h2>\(escape(day))</h2>"
                previousDay = day
            }
            rows += row(title: item.title, url: item.urlString, prefix: "<span class='when'>\(time.string(from: item.timestamp))</span>")
        }
        return rows
    }

    private func document(_ page: InternalPage) -> String {
        let replacements: [String: String]
        switch page {
        case .about:
            return """
                <!DOCTYPE html><html><head><meta charset="utf-8"><title>About SwiftFox</title>
                <style>body{font-family:system-ui,sans-serif;margin:48px;color:#202124}
                h1{font-size:28px}p{color:#5f6368;max-width:560px;line-height:1.5}</style></head><body>
                <h1>SwiftFox</h1><p>Lightweight macOS browser. Swift shell + WebKit. History suggestions stay on this Mac.</p>
                </body></html>
                """
        case .history:
            replacements = ["title": "History", "ph": "Search history", "empty": "No history yet.", "rows": historyRows(), "footer": ""]
        case .bookmarks:
            replacements = ["title": "Bookmarks", "ph": "Search bookmarks", "empty": "No bookmarks found.", "rows": bookmarkRows(), "footer": Self.bookmarkControls]
        }
        // Substitute against the original template so saved URLs and titles never become template tokens.
        let tokens = try! NSRegularExpression(pattern: "\\{(title|ph|rows|empty|footer)\\}")
        let html = Self.library as NSString
        let result = NSMutableString(string: Self.library)
        for match in tokens.matches(in: Self.library, range: NSRange(location: 0, length: html.length)).reversed() {
            let key = html.substring(with: match.range(at: 1))
            result.replaceCharacters(in: match.range, with: replacements[key] ?? "")
        }
        return result as String
    }

    private static let bookmarkControls = """
        <p id="bookmark-error" role="alert" hidden>Unable to delete this bookmark.</p>
        <script>
          const list = document.getElementById('list');
          list.addEventListener('click', (event) => {
            const button = event.target.closest('button[data-url]');
            if (!button || !event.isTrusted) return;
            window.webkit.messageHandlers.bookmarks.postMessage(button.dataset.url);
          });
          window.updateBookmarkRows = (rows) => {
            const position = [...list.querySelectorAll('button')].indexOf(document.activeElement);
            list.innerHTML = rows;
            document.getElementById('bookmark-error').hidden = true;
            apply();
            if (position >= 0) {
              const visible = [...list.querySelectorAll('button')].filter(button => button.offsetParent);
              (visible[Math.min(position, visible.length - 1)] || document.getElementById('q')).focus();
            }
          };
        </script>
        """
}
