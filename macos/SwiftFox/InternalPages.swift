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
    private let downloads: DownloadManager

    init(incognito: Bool, downloads: DownloadManager) {
        self.incognito = incognito
        self.downloads = downloads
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
        case .passwords:
            replacements = ["title": "Passwords", "ph": "Search passwords",
                            "empty": incognito ? "Passwords are not saved in Incognito windows." : "No saved passwords yet. SwiftFox offers to save one after you sign in to a site.",
                            "rows": incognito ? "" : passwordRows(), "footer": Self.passwordControls]
        case .downloads:
            replacements = ["title": "Downloads", "ph": "Search downloads", "empty": "No downloads yet.",
                            "rows": "", "footer": Self.downloadControls(downloads.rows())]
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

    func passwordRows() -> String {
        let rows = PasswordVault.shared.all().map { item in
            let id = escape(item.id)
            let user = item.username.isEmpty ? "<i>(no username)</i>" : escape(item.username)
            let query = escape("\(item.host) \(item.username)".lowercased())
            return """
                <div class="row" data-q="\(query)"><div class="site"><b>\(escape(item.host))</b><div class="u">\(user)</div></div>\
                <code class="pw">••••••••</code>\
                <button type="button" class="remove" data-act="reveal" data-id="\(id)">Show</button>\
                <button type="button" class="remove" data-act="copy" data-id="\(id)">Copy</button>\
                <button type="button" class="remove" data-act="delete" data-id="\(id)">Delete</button></div>
                """
        }.joined()
        let blocked = PasswordVault.shared.blockedOrigins()
        guard !blocked.isEmpty else { return rows }
        return rows + "<h2>Never save</h2>" + blocked.map { origin in
            let site = escape(origin)
            return """
                <div class="row" data-q="\(site)"><div class="site">\(site)</div>
                <button type="button" class="remove" data-act="unblock" data-id="\(site)">Remove</button></div>
                """
        }.joined()
    }

    private static let passwordControls = """
        <p class="note">Passwords are encrypted with a key kept in your macOS Keychain and never leave this Mac.
        Showing or copying one asks for Touch ID or your Mac password.</p>
        <style>.site{flex:1;min-width:0}.pw{align-self:center;font:13px ui-monospace,monospace;color:#3c4043;min-width:120px}
        .row .remove{margin-left:0}.note{color:#5f6368;font-size:12px;line-height:1.5;margin-top:24px}</style>
        <script>
          const list = document.getElementById('list');
          list.addEventListener('click', (event) => {
            const button = event.target.closest('button[data-act]');
            if (!button || !event.isTrusted) return;
            window.webkit.messageHandlers.library.postMessage({action: button.dataset.act, id: button.dataset.id});
          });
          window.passwordCopied = (id) => {
            const button = list.querySelector('button[data-act="copy"][data-id="' + CSS.escape(id) + '"]');
            if (!button) return;
            button.textContent = 'Copied'; setTimeout(() => { button.textContent = 'Copy'; }, 1500);
          };
          window.updatePasswords = (rows) => { list.innerHTML = rows; apply(); };
        </script>
        """

    private static func downloadControls(_ rows: [[String: Any]]) -> String {
        """
        <div class="dl-actions"><button type="button" class="remove" data-act="folder">Open Downloads folder</button>
        <button type="button" class="remove" data-act="clear">Clear list</button></div>
        <style>.dl-actions{display:flex;gap:8px;margin-top:20px}.dl-actions .remove{margin-left:0}
        .row .name{flex:1;min-width:0}.bar{height:4px;background:#e8eaed;border-radius:2px;margin-top:6px;overflow:hidden}
        .bar i{display:block;height:100%;background:#1a73e8}.row .remove{margin-left:0}.st{color:#5f6368;font-size:12px;margin-top:2px}
        .st.err{color:#d93025}</style>
        <script>
          const list = document.getElementById('list');
          const esc = (s) => String(s).replace(/[&<>"']/g, (c) => ({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
          const size = (n) => n < 0 ? '' : n < 1024 ? n + ' B' : n < 1048576 ? (n / 1024).toFixed(0) + ' KB' :
            n < 1073741824 ? (n / 1048576).toFixed(1) + ' MB' : (n / 1073741824).toFixed(2) + ' GB';
          window.updateDownloads = (items) => {
            list.innerHTML = items.map((d) => {
              let status = '', buttons = '';
              if (d.state === 'running') {
                status = d.percent + '% · ' + size(d.received) + (d.expected > 0 ? ' of ' + size(d.expected) : '');
                buttons = '<button type="button" class="remove" data-act="cancel" data-id="' + esc(d.id) + '">Cancel</button>';
              } else if (d.state === 'finished') {
                status = d.exists ? size(d.expected > 0 ? d.expected : d.received) : 'Deleted';
                if (d.exists) buttons = '<button type="button" class="remove" data-act="open" data-id="' + esc(d.id) + '">Open</button>' +
                  '<button type="button" class="remove" data-act="reveal" data-id="' + esc(d.id) + '">Show in Finder</button>';
              } else {
                status = d.state === 'cancelled' ? 'Cancelled' : 'Failed' + (d.error ? ': ' + d.error : '');
              }
              const bar = d.state === 'running' ? '<div class="bar"><i style="width:' + d.percent + '%"></i></div>' : '';
              return '<div class="row" data-q="' + esc((d.name + ' ' + d.source).toLowerCase()) + '"><div class="name"><b>' +
                esc(d.name) + '</b><div class="u">' + esc(d.source) + '</div>' + bar + '<div class="st' +
                (d.state === 'failed' ? ' err' : '') + '">' + esc(status) + '</div></div>' + buttons + '</div>';
            }).join('');
            apply();
          };
          document.addEventListener('click', (event) => {
            const button = event.target.closest('button[data-act]');
            if (!button || !event.isTrusted) return;
            window.webkit.messageHandlers.library.postMessage({action: button.dataset.act, id: button.dataset.id || ''});
          });
          const initial = \(javascriptJSON(rows).replacingOccurrences(of: "<", with: "\\u003c"));
          document.addEventListener('DOMContentLoaded', () => window.updateDownloads(initial));
        </script>
        """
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
