import AppKit
import WebKit

private final class BrowserMessageHandler: NSObject, WKScriptMessageHandler {
    weak var browser: BrowserViewController?

    init(_ browser: BrowserViewController) { self.browser = browser }

    func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
        browser?.receive(message)
    }
}

final class BrowserViewController: NSViewController, WKNavigationDelegate, WKUIDelegate, WKDownloadDelegate {
    static let tabStripHeight: CGFloat = 40

    let incognito: Bool
    private let initialURL: URL
    private let resources: BrowserResources
    private let pageData: WKWebsiteDataStore
    private let pageHost = NSView()
    private var toolbar: WKWebView!
    private var tabs: [TabModel] = []
    private var active: TabModel?
    private var closedPrivateTabs: [ClosedTab] = []
    private var ready = false
    private var updateScheduled = false
    private var focusPending = false
    private var changedIcons = Set<String>()
    private var lastTabState: [ChromeTab]?
    private var lastBookmarkRevision: Int?
    private var lastProgress = -1
    private var progressScheduled = false
    private var suggestionWork: DispatchWorkItem?
    private var suggestionRequest = UUID()

    private struct ChromeTab: Equatable {
        let id: String
        let title: String
        let url: String
        let loading: Bool
        let sleeping: Bool
        let keepAwake: Bool

        var value: [String: Any] {
            ["id": id, "title": title, "url": url, "is_loading": loading,
             "sleeping": sleeping, "keepAwake": keepAwake]
        }
    }
    private var bookmarksPinned = false
    private var menuOpen = false
    private var suggestionsOpen = false
    private var downloads = Set<WKDownload>()
    private(set) var dragRegion: ClosedRange<CGFloat>?

    private var bookmarksVisible: Bool {
        bookmarksPinned || (active?.url ?? startURL) == startURL
    }

    init(incognito: Bool, initialURL: URL) {
        self.incognito = incognito
        self.initialURL = initialURL
        resources = BrowserResources(incognito: incognito)
        pageData = incognito ? .nonPersistent() : .default()
        super.init(nibName: nil, bundle: nil)
    }

    required init?(coder: NSCoder) { fatalError("Programmatic window only") }

    override func loadView() {
        view = NSView(frame: NSRect(x: 0, y: 0, width: 1280, height: 860))
        view.wantsLayer = true
        view.layer?.backgroundColor = NSColor.white.cgColor
        pageHost.autoresizingMask = []
        view.addSubview(pageHost)

        let config = WKWebViewConfiguration()
        config.websiteDataStore = .nonPersistent()
        config.setURLSchemeHandler(resources, forURLScheme: "swiftfox-ui")
        config.userContentController.add(BrowserMessageHandler(self), name: "toolbar")

        toolbar = WKWebView(frame: .zero, configuration: config)
        toolbar.setValue(false, forKey: "drawsBackground")
        toolbar.underPageBackgroundColor = .clear
        toolbar.navigationDelegate = self
        toolbar.uiDelegate = self
        view.addSubview(toolbar)
        layoutBrowser()
        toolbar.load(URLRequest(url: BrowserResources.toolbarURL))
        NotificationCenter.default.addObserver(self, selector: #selector(contentBlockerChanged),
                                               name: ContentBlocker.didChange, object: nil)
        openTab(initialURL)
    }

    @objc private func contentBlockerChanged() {
        let blocker = ContentBlocker.shared
        for page in tabs.compactMap(\.webView) {
            let controller = page.configuration.userContentController
            if let rules = blocker.ruleList { controller.remove(rules) }
            if let rules = blocker.activeRuleList { controller.add(rules) }
        }
    }

    func focusInitialAddress() {
        if initialURL == startURL { pushState(focus: true) }
    }

    override func viewDidLayout() {
        super.viewDidLayout()
        layoutBrowser()
    }

    private func layoutBrowser() {
        guard toolbar != nil else { return }
        let bounds = view.bounds
        let height = min(bounds.height, Self.tabStripHeight + (bookmarksVisible ? 70 : 42))
        let onStartPage = (active?.url ?? startURL) == startURL
        let toolbarHeight = menuOpen || suggestionsOpen || onStartPage ? bounds.height : height
        let contentFrame = NSRect(x: 0, y: 0, width: bounds.width, height: bounds.height - height)
        let toolbarFrame = NSRect(x: 0, y: bounds.height - toolbarHeight, width: bounds.width, height: toolbarHeight)
        if pageHost.frame != contentFrame { pageHost.frame = contentFrame }
        if toolbar.frame != toolbarFrame { toolbar.frame = toolbarFrame }
    }

    private func makePage(for tab: TabModel, configuration: WKWebViewConfiguration? = nil) -> WKWebView {
        let config: WKWebViewConfiguration
        if let configuration {
            // WebKit provides the configuration for script-created windows so window.opener works.
            config = configuration
        } else {
            config = WKWebViewConfiguration()
            config.websiteDataStore = pageData
            config.setURLSchemeHandler(resources, forURLScheme: "swiftfox")
            let handlers = config.userContentController
            let handler = BrowserMessageHandler(self)
            handlers.add(handler, name: "bookmarks")
            handlers.add(handler, contentWorld: TabActivity.world, name: TabActivity.messageName)
            handlers.addUserScript(TabActivity.userScript)
            if let rules = ContentBlocker.shared.activeRuleList { handlers.add(rules) }
        }

        let page = WKWebView(frame: pageHost.bounds, configuration: config)
        page.autoresizingMask = [.width, .height]
        page.allowsBackForwardNavigationGestures = true
        page.navigationDelegate = self
        page.uiDelegate = self
        page.pageZoom = tab.zoom
        tab.webView = page
        tab.observations = [
            page.observe(\.url, options: [.new]) { [weak self, weak tab] page, _ in
                guard let self, let tab, let url = page.url, self.acceptedPageURL(url), url != tab.url else { return }
                self.setURL(url, on: tab)
            },
            page.observe(\.title, options: [.new]) { [weak self, weak tab] page, _ in
                guard let self, let tab else { return }
                tab.title = page.title ?? ""
                self.pushState()
            },
            page.observe(\.isLoading, options: [.new]) { [weak self, weak tab] page, _ in
                guard let self, let tab else { return }
                if !page.isLoading { tab.stopped = false }
                self.pushState()
            },
            page.observe(\.estimatedProgress, options: [.new]) { [weak self, weak tab] _, _ in
                if let self, let tab, self.active === tab { self.pushProgress() }
            },
            page.observe(\.canGoBack, options: [.new]) { [weak self] _, _ in self?.pushState() },
            page.observe(\.canGoForward, options: [.new]) { [weak self] _, _ in self?.pushState() },
        ]
        return page
    }

    @discardableResult
    func openTab(_ url: URL = startURL, focus: Bool = true) -> TabModel {
        let tab = TabModel(url: url)
        tabs.append(tab)
        select(tab, focus: focus && url == startURL)
        return tab
    }

    private func duplicate(_ tab: TabModel) {
        guard let index = tabs.firstIndex(where: { $0 === tab }) else { return }
        let copy = TabModel(url: tab.url)
        copy.zoom = tab.zoom
        copy.title = tab.title
        copy.favicon = tab.favicon
        tabs.insert(copy, at: index + 1)
        changedIcons.insert(copy.id)
        // A background duplicate can wait to render until it is selected.
        pushState()
    }

    private func select(_ tab: TabModel, focus: Bool = false) {
        guard active !== tab else { return }
        let now = ProcessInfo.processInfo.systemUptime
        active?.lastActive = now
        active?.webView?.removeFromSuperview()
        tab.lastActive = now
        active = tab
        focusPending = false
        dismissOverlay()
        showActiveTab(focus: focus)
    }

    private func showActiveTab(focus: Bool) {
        guard let tab = active else { return }
        layoutBrowser()
        if tab.url == startURL {
            pushState(focus: focus)
            return
        }

        let page: WKWebView
        if let webView = tab.webView {
            page = webView
        } else {
            page = makePage(for: tab)
            if tab.isSleeping {
                tab.isSleeping = false
                tab.skipRestoreHistory = true
                if let state = tab.savedInteractionState { page.interactionState = state }
                tab.savedInteractionState = nil
                // Setting interactionState restores the history; WebKit may begin the load itself.
                if page.url == nil && page.backForwardList.currentItem == nil {
                    page.load(URLRequest(url: tab.url))
                }
            } else {
                page.load(URLRequest(url: tab.url))
            }
        }
        page.frame = pageHost.bounds
        if page.superview == nil { pageHost.addSubview(page) }
        if !focus { view.window?.makeFirstResponder(page) }
        pushState(focus: focus)
    }

    func sleepBackgroundTabs(_ trigger: TabSleepTrigger) {
        let now = ProcessInfo.processInfo.systemUptime
        let background = tabs.filter { $0 !== active && $0.webView != nil }
            .sorted { $0.lastActive > $1.lastActive }
        for (index, tab) in background.enumerated() where index >= trigger.warmTabs {
            // Keep a shorter grace period for older tabs once a window has many live pages.
            let idleSeconds = index >= 8 ? min(90, trigger.idleSeconds) : trigger.idleSeconds
            if now - tab.lastActive >= idleSeconds { checkSleep(tab) }
        }
    }

    private func maySleep(_ tab: TabModel, page: WKWebView) -> Bool {
        guard tab !== active, tab.webView === page, !tab.keepAwake,
              page.url != nil, !page.isLoading, !tab.hasUserEdits, downloads.isEmpty,
              page.cameraCaptureState == .none, page.microphoneCaptureState == .none,
              page.fullscreenState == .notInFullscreen else { return false }
        // A popup may still need its opener for sign-in or postMessage after returning to the background.
        return !tabs.contains { $0.openerID == tab.id && $0.webView != nil }
    }

    private func checkSleep(_ tab: TabModel) {
        guard let page = tab.webView, !tab.checkingSleep, maySleep(tab, page: page) else { return }
        tab.checkingSleep = true
        let visit = tab.lastActive
        let document = tab.iconDocument
        page.callAsyncJavaScript("return globalThis.__swiftFoxMaySleep?.() === true;",
                                 arguments: [:], in: nil, in: TabActivity.world) { [weak self, weak tab, weak page] result in
            guard let self, let tab, let page, (try? result.get()) as? Bool == true,
                  tab.lastActive == visit, tab.iconDocument == document, self.maySleep(tab, page: page) else {
                tab?.checkingSleep = false
                return
            }
            page.requestMediaPlaybackState { [weak self, weak tab, weak page] media in
                tab?.checkingSleep = false
                guard let self, let tab, let page, media == .none,
                      tab.lastActive == visit, tab.iconDocument == document,
                      self.maySleep(tab, page: page) else { return }
                self.releasePage(for: tab)
            }
        }
    }

    private func releasePage(for tab: TabModel) {
        guard let page = tab.webView else { return }
        tab.savedInteractionState = page.interactionState as? Data
        tab.isSleeping = true
        tab.iconDocument = UUID()
        tab.observations.removeAll()
        page.navigationDelegate = nil
        page.uiDelegate = nil
        page.removeFromSuperview()
        tab.webView = nil
        pushState()
    }

    private func close(_ tab: TabModel?, remember: Bool = true) {
        guard let tab, let index = tabs.firstIndex(where: { $0 === tab }) else { return }
        let wasActive = active === tab
        if remember && tab.url != startURL {
            let snapshot = ClosedTab(tab, index: index)
            if incognito {
                if closedPrivateTabs.count == 12 { closedPrivateTabs.removeFirst() }
                closedPrivateTabs.append(snapshot)
            } else {
                appDelegate?.rememberClosedTab(snapshot)
            }
        }
        tabs.remove(at: index)
        changedIcons.remove(tab.id)
        tab.observations.removeAll()
        tab.webView?.navigationDelegate = nil
        tab.webView?.uiDelegate = nil
        tab.webView?.stopLoading()
        tab.webView?.removeFromSuperview()
        tab.webView = nil
        if wasActive {
            active = nil
            if tabs.isEmpty {
                view.window?.close()
                return
            }
            let next = tabs[min(index, tabs.count - 1)]
            select(next, focus: next.url == startURL)
        }
        pushState()
    }

    func reopen(_ snapshot: ClosedTab) {
        let tab = snapshot.restore()
        tabs.insert(tab, at: min(snapshot.index, tabs.count))
        select(tab)
    }

    private func cycle(_ step: Int) {
        guard tabs.count > 1, let index = tabs.firstIndex(where: { $0 === active }) else { return }
        let next = tabs[(index + step + tabs.count) % tabs.count]
        select(next, focus: next.url == startURL)
    }

    private func setURL(_ url: URL, on tab: TabModel) {
        if url.host?.lowercased() != tab.url.host?.lowercased() || url.scheme != tab.url.scheme {
            tab.title = ""
            tab.favicon = ""
            tab.iconPage = nil
            changedIcons.insert(tab.id)
        }
        tab.url = url
        if tab === active { layoutBrowser() }
        pushState()
    }

    private func dismissOverlay() {
        cancelSuggestions()
        menuOpen = false
        suggestionsOpen = false
        toolbar.evaluateJavaScript("window.__sf?.dismiss()")
        layoutBrowser()
    }

    private func navigate(_ text: String) {
        let input = text.trimmingCharacters(in: .whitespacesAndNewlines)
        if input.isEmpty { return }
        if URL(string: input) == startURL { openTab(); return }
        if input == "about:swiftfox" { show(.about); return }
        if let page = InternalPage(url: URL(string: input)) { show(page); return }

        dismissOverlay()
        guard let url = resolveAddress(input) else {
            view.window?.makeFirstResponder(toolbar)
            toolbar.evaluateJavaScript("window.__sf?.invalidAddress(\(javascriptJSON(text)))")
            return
        }
        guard let tab = active else { openTab(url, focus: false); return }
        tab.skipRestoreHistory = false
        tab.stopped = false
        setURL(url, on: tab)
        if let page = tab.webView {
            page.load(URLRequest(url: url))
            view.window?.makeFirstResponder(page)
        } else {
            showActiveTab(focus: false)
        }
    }

    private func show(_ page: InternalPage) {
        if active?.url == page.url, let webView = active?.webView {
            if page == .bookmarks { refreshBookmarks() }
            else { webView.reload() }
            view.window?.makeFirstResponder(webView)
        } else {
            openTab(page.url, focus: false)
        }
    }

    func refreshBookmarks() {
        let script = "window.updateBookmarkRows?.(\(javascriptJSON(resources.bookmarkRows())))"
        for tab in tabs where tab.url == InternalPage.bookmarks.url {
            guard let page = tab.webView, page.url == InternalPage.bookmarks.url else { continue }
            page.evaluateJavaScript(script)
        }
        pushState()
    }

    private func cancelSuggestions() {
        suggestionWork?.cancel()
        suggestionWork = nil
        suggestionRequest = UUID()
    }

    private func showSuggestions(_ input: String) {
        cancelSuggestions()
        let query = input.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard !incognito, !query.isEmpty, !menuOpen else {
            toolbar.evaluateJavaScript("window.__sf?.setSuggestions([], \(javascriptJSON(input)))")
            return
        }

        let request = suggestionRequest
        suggestionWork = AddressSuggestions.shared.search(query) { [weak self] matches in
            guard let self, self.suggestionRequest == request else { return }
            self.suggestionWork = nil
            self.toolbar.evaluateJavaScript(
                "window.__sf?.setSuggestions(\(javascriptJSON(matches.map(\.toolbarValue))), \(javascriptJSON(input)))"
            )
        }
    }

    private func progressPercent() -> Int {
        guard let tab = active, let page = tab.webView, page.isLoading, !tab.stopped else { return 0 }
        return max(8, Int(page.estimatedProgress * 100))
    }

    private func pushProgress() {
        guard ready, !progressScheduled, !updateScheduled else { return }
        progressScheduled = true
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            self.progressScheduled = false
            guard self.ready, !self.updateScheduled else { return }
            let progress = self.progressPercent()
            guard progress != self.lastProgress else { return }
            self.lastProgress = progress
            self.toolbar.evaluateJavaScript("window.__sf?.setProgress(\(progress))")
        }
    }

    func pushState(focus: Bool = false) {
        focusPending = focusPending || focus
        guard ready, !updateScheduled else { return }
        updateScheduled = true
        DispatchQueue.main.async { [weak self] in self?.flushState() }
    }

    private func flushState() {
        updateScheduled = false
        guard ready, let tab = active else { return }
        let page = tab.webView
        let url = tab.url.absoluteString
        let bookmarks = BookmarkManager.shared
        let tabState = tabs.map {
            ChromeTab(id: $0.id, title: $0.displayTitle, url: $0.url.absoluteString,
                      loading: $0.webView?.isLoading == true && !$0.stopped, sleeping: $0.isSleeping,
                      keepAwake: $0.keepAwake)
        }
        lastProgress = progressPercent()
        var state: [String: Any] = [
            "activeId": tab.id,
            "url": url,
            "title": tab.displayTitle,
            "loading": page?.isLoading == true && !tab.stopped,
            "progress": lastProgress,
            "canBack": page?.canGoBack ?? false,
            "canForward": page?.canGoForward ?? false,
            "bookmarked": bookmarks.isBookmarked(urlString: url),
            "bookmarksVisible": bookmarksVisible,
            "bookmarksPinned": bookmarksPinned,
            "zoom": tab.zoom,
            "focusOmnibox": focusPending,
            "incognito": incognito,
        ]
        if tabState != lastTabState {
            lastTabState = tabState
            state["tabs"] = tabState.map(\.value)
        }
        if !changedIcons.isEmpty {
            state["icons"] = Dictionary(uniqueKeysWithValues: tabs.filter { changedIcons.contains($0.id) }
                .map { ($0.id, $0.favicon) })
            changedIcons.removeAll()
        }
        if lastBookmarkRevision != bookmarks.revision {
            lastBookmarkRevision = bookmarks.revision
            state["bookmarks"] = bookmarks.getAll().compactMap { item -> [String: String]? in
                guard let url = URL(string: item.urlString), isWebURL(url) else { return nil }
                return ["title": item.title, "url": item.urlString]
            }
        }
        let shouldFocus = focusPending
        focusPending = false
        if shouldFocus { view.window?.makeFirstResponder(toolbar) }
        toolbar.evaluateJavaScript("window.__sf?.update(\(javascriptJSON(state)))")
    }

    fileprivate func receive(_ message: WKScriptMessage) {
        guard let sender = message.webView else { return }
        if message.name == TabActivity.messageName,
           let tab = tabs.first(where: { $0.webView === sender }), message.body as? String == "edited" {
            tab.hasUserEdits = true
            return
        }
        guard message.frameInfo.isMainFrame else { return }
        if sender === toolbar, message.name == "toolbar",
           message.frameInfo.request.url == BrowserResources.toolbarURL,
           let data = message.body as? [String: Any], let command = data["cmd"] as? String {
            handle(command, data: data)
        } else if message.name == "bookmarks", active?.webView === sender,
                  sender.url == InternalPage.bookmarks.url,
                  message.frameInfo.request.url == InternalPage.bookmarks.url,
                  message.frameInfo.securityOrigin.protocol == "swiftfox",
                  message.frameInfo.securityOrigin.host == "bookmarks",
                  let url = message.body as? String {
            do {
                try BookmarkManager.shared.remove(urlString: url)
                appDelegate?.bookmarksChanged()
            } catch {
                sender.evaluateJavaScript("document.getElementById('bookmark-error').hidden = false")
            }
        }
    }

    private var appDelegate: AppDelegate? { NSApp.delegate as? AppDelegate }

    func handle(_ command: String, data: [String: Any] = [:]) {
        let page = active?.webView
        let id = data["id"] as? String
        let tab = id == nil ? active : tabs.first { $0.id == id }
        switch command {
        case "ready":
            lastTabState = nil
            lastBookmarkRevision = nil
            ready = true
            changedIcons.formUnion(tabs.map(\.id))
            pushState()
        case "new_tab": openTab()
        case "close_tab": close(tab)
        case "reopen_tab":
            if let snapshot = incognito ? closedPrivateTabs.popLast() : appDelegate?.takeClosedTab() {
                reopen(snapshot)
            }
        case "duplicate_tab": if let tab { duplicate(tab) }
        case "select_tab": if let tab { select(tab, focus: tab.url == startURL) }
        case "sleep_tab": if let tab { checkSleep(tab) }
        case "keep_tab_awake":
            if let tab {
                tab.keepAwake.toggle()
                if tab.keepAwake && tab.isSleeping { select(tab) }
                else { pushState() }
            }
        case "cycle_tab": cycle((data["delta"] as? Double ?? 1) < 0 ? -1 : 1)
        case "focus_address":
            guard ready else { pushState(focus: true); return }
            view.window?.makeFirstResponder(toolbar)
            toolbar.evaluateJavaScript("window.__sf?.focusOmnibox(true)")
        case "navigate": if let url = data["url"] as? String { navigate(url) }
        case "home": navigate(homeURL.absoluteString)
        case "back": page?.goBack()
        case "forward": page?.goForward()
        case "reload":
            if let page, let active {
                if page.isLoading && !active.stopped {
                    active.stopped = true
                    page.stopLoading()
                    pushState()
                } else {
                    active.stopped = false
                    if page.url == active.url { page.reload() }
                    else { page.load(URLRequest(url: active.url)) }
                }
            }
        case "toggle_bookmark":
            if let active, isWebURL(active.url) {
                do {
                    try BookmarkManager.shared.toggle(title: active.displayTitle, urlString: active.url.absoluteString)
                    appDelegate?.bookmarksChanged()
                } catch { showError("Could not save this bookmark.") }
            }
        case "chrome_overlay":
            menuOpen = data["open"] as? Bool == true
            if menuOpen {
                cancelSuggestions()
                suggestionsOpen = false
            }
            layoutBrowser()
        case "suggestions_overlay":
            suggestionsOpen = !menuOpen && data["open"] as? Bool == true
            layoutBrowser()
        case "suggest": if let q = data["q"] as? String { showSuggestions(q) }
        case "zoom":
            if let active {
                let delta = data["delta"] as? Double ?? 0
                active.zoom = data["reset"] as? Bool == true ? 1 : min(3, max(0.5, active.zoom + delta))
                page?.pageZoom = active.zoom
                pushState()
            }
        case "drag_region":
            if let left = data["left"] as? Double, let right = data["right"] as? Double, left <= right {
                dragRegion = CGFloat(left)...CGFloat(right)
            } else { dragRegion = nil }
        case "window_min": view.window?.miniaturize(nil)
        case "window_max": view.window?.performZoom(nil)
        case "clear_history_prompt":
            guard !incognito else { return }
            let alert = NSAlert()
            alert.messageText = "Clear SwiftFox browsing history?"
            alert.addButton(withTitle: "Clear History")
            alert.addButton(withTitle: "Cancel")
            if let window = view.window {
                alert.beginSheetModal(for: window) { [weak self] result in
                    if result == .alertFirstButtonReturn { self?.handleMenu("clear_history") }
                }
            }
        case "menu": if let action = data["action"] as? String { handleMenu(action) }
        default: break
        }
    }

    private func handleMenu(_ action: String) {
        switch action {
        case "new_tab": openTab()
        case "new_window": appDelegate?.openWindow(incognito: incognito)
        case "incognito": appDelegate?.openWindow(incognito: true)
        case "history": show(.history)
        case "bookmarks": show(.bookmarks)
        case "about": show(.about)
        case "toggle_bookmarks":
            bookmarksPinned.toggle()
            layoutBrowser()
            pushState()
        case "clear_history":
            guard !incognito else { return }
            do {
                try HistoryManager.shared.clearAll()
                appDelegate?.historyCleared()
            } catch { showError("Could not clear SwiftFox history.") }
        case "print":
            if let page = active?.webView, let window = view.window {
                let operation = page.printOperation(with: NSPrintInfo.shared)
                operation.runModal(for: window, delegate: nil, didRun: nil, contextInfo: nil)
            }
        case "exit": NSApp.terminate(nil)
        default: break
        }
    }

    func historyCleared() {
        cancelSuggestions()
        toolbar.evaluateJavaScript("window.__sf?.setSuggestions([], '')")
        for tab in tabs where tab.url == InternalPage.history.url { tab.webView?.reload() }
    }

    func windowResized() {
        layoutBrowser()
        pushState()
    }

    private func acceptedPageURL(_ url: URL) -> Bool {
        isWebURL(url) || InternalPage(url: url) != nil || url.absoluteString == "about:blank"
    }

    func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction,
                 decisionHandler: @escaping (WKNavigationActionPolicy) -> Void) {
        guard let url = action.request.url else { decisionHandler(.cancel); return }
        if webView === toolbar {
            decisionHandler(url == BrowserResources.toolbarURL && action.targetFrame?.isMainFrame == true ? .allow : .cancel)
            return
        }
        if InternalPage(url: url) != nil {
            let tab = tabs.first { $0.webView === webView }
            let allowed = action.targetFrame?.isMainFrame == true &&
                (action.navigationType == .backForward || (tab?.url == url && action.navigationType != .linkActivated))
            decisionHandler(allowed ? .allow : .cancel)
        } else if action.targetFrame?.isMainFrame != false && !acceptedPageURL(url)
                    && !(url.scheme == "blob" && action.shouldPerformDownload) {
            if action.navigationType == .linkActivated && ["mailto", "tel"].contains(url.scheme ?? "") {
                NSWorkspace.shared.open(url)
            }
            decisionHandler(.cancel)
        } else {
            decisionHandler(action.shouldPerformDownload ? .download : .allow)
        }
    }

    func webView(_ webView: WKWebView, decidePolicyFor response: WKNavigationResponse,
                 decisionHandler: @escaping (WKNavigationResponsePolicy) -> Void) {
        let disposition = (response.response as? HTTPURLResponse)?
            .value(forHTTPHeaderField: "Content-Disposition")?
            .split(separator: ";", maxSplits: 1).first?
            .trimmingCharacters(in: .whitespacesAndNewlines)
        let attachment = disposition?.caseInsensitiveCompare("attachment") == .orderedSame
        decisionHandler(attachment || !response.canShowMIMEType ? .download : .allow)
    }

    func webView(_ webView: WKWebView, didStartProvisionalNavigation navigation: WKNavigation!) {
        guard let tab = tabs.first(where: { $0.webView === webView }) else { return }
        tab.stopped = false
        tab.iconDocument = UUID()
        pushState()
    }

    func webView(_ webView: WKWebView, didCommit navigation: WKNavigation!) {
        tabs.first(where: { $0.webView === webView })?.hasUserEdits = false
    }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        guard let tab = tabs.first(where: { $0.webView === webView }), let url = webView.url else { return }
        setURL(url, on: tab)
        tab.title = webView.title ?? ""
        if isWebURL(url) {
            if !incognito && !tab.skipRestoreHistory {
                HistoryManager.shared.add(title: tab.displayTitle, urlString: url.absoluteString)
            }
            if tab.iconPage != url {
                tab.iconPage = url
                loadFavicon(for: tab, webView: webView)
            }
        }
        tab.skipRestoreHistory = false
        if tab.openerID != nil {
            webView.evaluateJavaScript("window.opener === null") { [weak tab] result, _ in
                if result as? Bool == true { tab?.openerID = nil }
            }
        }
        pushState()
    }

    func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) {
        navigationFailed(webView, error: error)
    }

    func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) {
        navigationFailed(webView, error: error)
    }

    private func navigationFailed(_ page: WKWebView, error: Error) {
        guard let tab = tabs.first(where: { $0.webView === page }) else { return }
        pushState()
        let error = error as NSError
        guard !((error.domain == NSURLErrorDomain && error.code == NSURLErrorCancelled)
            || (error.domain == "WebKitErrorDomain" && error.code == 102)) else { return }
        if let previousURL = page.backForwardList.currentItem?.url, acceptedPageURL(previousURL) {
            setURL(previousURL, on: tab)
            tab.title = page.title ?? ""
        }
        if tab === active { showError("Could not load the page.", detail: error.localizedDescription) }
    }

    func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
        if webView === toolbar {
            ready = false
            toolbar.load(URLRequest(url: BrowserResources.toolbarURL))
        } else if let tab = tabs.first(where: { $0.webView === webView }) {
            if tab === active { webView.reload() }
            else { releasePage(for: tab) }
        }
    }

    private func loadFavicon(for tab: TabModel, webView: WKWebView) {
        let document = tab.iconDocument
        let script = """
            const candidates = [...document.querySelectorAll('link[rel~="icon"]')].reverse().map(link => link.href);
            candidates.push(new URL('/favicon.ico', location.href).href);
            for (const candidate of candidates.slice(0, 4)) {
              const url = new URL(candidate, location.href);
              if (url.origin !== location.origin && url.protocol !== 'data:') continue;
              try {
                const image = new Image();
                image.src = url.href;
                const decoded = await Promise.race([
                  image.decode().then(() => true), new Promise(resolve => setTimeout(() => resolve(false), 1500))
                ]);
                if (!decoded) continue;
                const canvas = document.createElement('canvas');
                canvas.width = canvas.height = 32;
                canvas.getContext('2d').drawImage(image, 0, 0, 32, 32);
                return canvas.toDataURL('image/png');
              } catch (_) {}
            }
            return '';
            """
        webView.callAsyncJavaScript(script, arguments: [:], in: nil, in: .world(name: "SwiftFox Favicon")) { [weak self, weak tab] result in
            guard let self, let tab, tab.iconDocument == document, self.tabs.contains(where: { $0 === tab }) else { return }
            let value = (try? result.get()) as? String ?? ""
            if value != tab.favicon {
                tab.favicon = value
                self.changedIcons.insert(tab.id)
                self.pushState()
            }
        }
    }

    func webView(_ webView: WKWebView, createWebViewWith configuration: WKWebViewConfiguration,
                 for action: WKNavigationAction, windowFeatures: WKWindowFeatures) -> WKWebView? {
        guard webView !== toolbar, action.targetFrame == nil, let url = action.request.url,
              isWebURL(url) || url.absoluteString == "about:blank" else { return nil }
        let tab = TabModel(url: url)
        tab.openerID = tabs.first(where: { $0.webView === webView })?.id
        tabs.append(tab)
        let page = makePage(for: tab, configuration: configuration)
        select(tab)
        return page
    }

    func webViewDidClose(_ webView: WKWebView) {
        close(tabs.first { $0.webView === webView }, remember: false)
    }

    private func showError(_ message: String, detail: String = "") {
        guard let window = view.window, window.attachedSheet == nil else { return }
        let alert = NSAlert()
        alert.messageText = message
        alert.informativeText = detail
        alert.beginSheetModal(for: window)
    }

    func webView(_ webView: WKWebView, runJavaScriptAlertPanelWithMessage message: String,
                 initiatedByFrame frame: WKFrameInfo, completionHandler: @escaping () -> Void) {
        guard let window = view.window, webView === toolbar || webView === active?.webView,
              window.attachedSheet == nil else { completionHandler(); return }
        let alert = NSAlert()
        alert.messageText = webView === toolbar ? "SwiftFox" : (frame.request.url?.host ?? "Web page")
        alert.informativeText = message
        alert.beginSheetModal(for: window) { _ in completionHandler() }
    }

    func webView(_ webView: WKWebView, runJavaScriptConfirmPanelWithMessage message: String,
                 initiatedByFrame frame: WKFrameInfo, completionHandler: @escaping (Bool) -> Void) {
        guard let window = view.window, webView === toolbar || webView === active?.webView,
              window.attachedSheet == nil else { completionHandler(false); return }
        let alert = NSAlert()
        alert.messageText = webView === toolbar ? "SwiftFox" : (frame.request.url?.host ?? "Web page")
        alert.informativeText = message
        alert.addButton(withTitle: "OK")
        alert.addButton(withTitle: "Cancel")
        alert.beginSheetModal(for: window) { completionHandler($0 == .alertFirstButtonReturn) }
    }

    func webView(_ webView: WKWebView, runJavaScriptTextInputPanelWithPrompt prompt: String,
                 defaultText: String?, initiatedByFrame frame: WKFrameInfo,
                 completionHandler: @escaping (String?) -> Void) {
        guard let window = view.window, webView === active?.webView,
              window.attachedSheet == nil else { completionHandler(nil); return }
        let alert = NSAlert()
        alert.messageText = frame.request.url?.host ?? "Web page"
        alert.informativeText = prompt
        let input = NSTextField(frame: NSRect(x: 0, y: 0, width: 270, height: 24))
        input.stringValue = defaultText ?? ""
        alert.accessoryView = input
        alert.addButton(withTitle: "OK")
        alert.addButton(withTitle: "Cancel")
        alert.window.initialFirstResponder = input
        alert.beginSheetModal(for: window) { completionHandler($0 == .alertFirstButtonReturn ? input.stringValue : nil) }
    }

    func webView(_ webView: WKWebView, navigationAction: WKNavigationAction, didBecome download: WKDownload) {
        track(download)
    }

    func webView(_ webView: WKWebView, navigationResponse: WKNavigationResponse, didBecome download: WKDownload) {
        track(download)
    }

    private func track(_ download: WKDownload) {
        downloads.insert(download)
        download.delegate = self
    }

    func download(_ download: WKDownload, decideDestinationUsing response: URLResponse, suggestedFilename: String,
                  completionHandler: @escaping (URL?) -> Void) {
        let panel = NSSavePanel()
        panel.nameFieldStringValue = suggestedFilename
        panel.directoryURL = FileManager.default.urls(for: .downloadsDirectory, in: .userDomainMask).first
        let complete: (NSApplication.ModalResponse) -> Void = { [weak self] result in
            let destination = result == .OK ? panel.url : nil
            if destination == nil { self?.downloads.remove(download) }
            completionHandler(destination)
        }
        if let window = view.window, window.attachedSheet == nil { panel.beginSheetModal(for: window, completionHandler: complete) }
        else { panel.begin(completionHandler: complete) }
    }

    func downloadDidFinish(_ download: WKDownload) { downloads.remove(download) }

    func download(_ download: WKDownload, didFailWithError error: Error, resumeData: Data?) {
        downloads.remove(download)
        showError("Download failed.", detail: error.localizedDescription)
    }
}
