import AppKit

final class AppDelegate: NSObject, NSApplicationDelegate, NSWindowDelegate {
    @MainActor private lazy var updates = AppUpdates()
    private var windows: [NSWindow] = []
    private var closedTabs: [ClosedTab] = []
    private var idleTimer: Timer?
    private var memoryPressure: DispatchSourceMemoryPressure?
    private var pressureSleepTrigger: TabSleepTrigger?
    private var eventMonitor: Any?
    private var activeBrowser: BrowserViewController? {
        NSApp.keyWindow?.contentViewController as? BrowserViewController
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        ContentBlocker.shared.load()
        setupMenu()
        eventMonitor = NSEvent.addLocalMonitorForEvents(matching: [.keyDown, .leftMouseDown]) { [weak self] event in
            self?.handleEvent(event) == true ? nil : event
        }
        let memoryPressure = DispatchSource.makeMemoryPressureSource(eventMask: [.normal, .warning, .critical], queue: .main)
        memoryPressure.setEventHandler { [weak self] in
            guard let self, let pressure = self.memoryPressure?.data else { return }
            if pressure.contains(.critical) { self.pressureSleepTrigger = .critical }
            else if pressure.contains(.warning) { self.pressureSleepTrigger = .warning }
            else { self.pressureSleepTrigger = nil }
            if let trigger = self.pressureSleepTrigger { self.sleepTabs(trigger) }
        }
        self.memoryPressure = memoryPressure
        memoryPressure.activate()
        if CommandLine.arguments.contains("--incognito") {
            openWindow(incognito: true)
        } else {
            let session = SessionStore.load()
            if session.isEmpty { openWindow() }
            for saved in session { openWindow(restoring: saved) }
        }
        updates.start()
    }

    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows: Bool) -> Bool {
        if !hasVisibleWindows && windows.isEmpty { openWindow() }
        return true
    }

    func application(_ application: NSApplication, open urls: [URL]) {
        for url in urls where isWebURL(url) {
            // Incoming system links always go to a regular browsing window.
            let browser = windows.reversed().compactMap { $0.contentViewController as? BrowserViewController }
                .first { !$0.incognito }
            if let browser {
                browser.view.window?.makeKeyAndOrderFront(nil)
                browser.openTab(url, focus: false)
            } else {
                openWindow(initialURL: url)
            }
        }
    }

    func applicationWillTerminate(_ notification: Notification) {
        // Quitting with only incognito windows (or none) keeps the session saved when the
        // last regular window closed.
        if browsers.contains(where: { !$0.incognito }) { saveSession() }
        idleTimer?.invalidate()
        memoryPressure?.cancel()
        HistoryManager.flushIfOpened()
        if let eventMonitor { NSEvent.removeMonitor(eventMonitor) }
    }

    private var browsers: [BrowserViewController] {
        windows.compactMap { $0.contentViewController as? BrowserViewController }
    }

    func saveSession() {
        SessionStore.save(browsers.compactMap { $0.sessionSnapshot() })
    }

    @discardableResult
    func openWindow(incognito: Bool = false, initialURL: URL = startURL,
                    restoring: SessionWindow? = nil) -> BrowserViewController {
        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 1280, height: 860),
            styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
            backing: .buffered, defer: false
        )
        window.isReleasedWhenClosed = false
        window.title = incognito ? "SwiftFox (Incognito)" : "SwiftFox"
        window.titleVisibility = .hidden
        window.titlebarAppearsTransparent = true
        window.titlebarSeparatorStyle = .none
        window.isMovableByWindowBackground = false
        window.collectionBehavior.insert(.fullScreenPrimary)
        window.contentMinSize = NSSize(width: 640, height: 480)
        window.delegate = self
        let browser = BrowserViewController(incognito: incognito, initialURL: initialURL, restoring: restoring)
        window.contentViewController = browser

        let screen = NSApp.keyWindow?.screen ?? NSScreen.main
        if let visible = screen?.visibleFrame {
            let width = min(1280, visible.width)
            let height = min(860, visible.height)
            let offset = CGFloat(windows.count % 5) * 18
            window.setFrame(NSRect(x: visible.midX - width / 2 + offset, y: visible.midY - height / 2 - offset,
                                   width: width, height: height).intersection(visible), display: false)
        } else {
            window.center()
        }
        windows.append(window)
        if idleTimer == nil {
            let timer = Timer(timeInterval: 30, repeats: true) { [weak self] _ in
                guard let self else { return }
                let lowPower = ProcessInfo.processInfo.isLowPowerModeEnabled
                self.sleepTabs(self.pressureSleepTrigger ?? (lowPower ? .lowPower : .idle))
                // Keeps the restore file fresh in case the app is force-quit or the Mac restarts.
                if self.browsers.contains(where: { !$0.incognito }) { self.saveSession() }
            }
            timer.tolerance = 5
            RunLoop.main.add(timer, forMode: .common)
            idleTimer = timer
        }
        window.makeKeyAndOrderFront(nil)
        alignWindowControls(window)
        browser.focusInitialAddress()
        return browser
    }

    func windowWillClose(_ notification: Notification) {
        if let window = notification.object as? NSWindow {
            if let browser = window.contentViewController as? BrowserViewController, !browser.incognito {
                let others = browsers.filter { $0 !== browser && !$0.incognito }
                if others.isEmpty {
                    // Closing the last regular window: keep it so the next launch brings it back.
                    SessionStore.save(browser.sessionSnapshot().map { [$0] } ?? [])
                } else {
                    SessionStore.save(others.compactMap { $0.sessionSnapshot() })
                }
            }
            windows.removeAll { $0 === window }
            if windows.isEmpty {
                idleTimer?.invalidate()
                idleTimer = nil
            }
        }
    }

    func windowDidResize(_ notification: Notification) {
        guard let window = notification.object as? NSWindow else { return }
        alignWindowControls(window)
        (window.contentViewController as? BrowserViewController)?.windowResized()
    }

    func windowDidBecomeKey(_ notification: Notification) {
        if let window = notification.object as? NSWindow { alignWindowControls(window) }
    }

    func windowDidEnterFullScreen(_ notification: Notification) {
        guard let window = notification.object as? NSWindow else { return }
        (window.contentViewController as? BrowserViewController)?.observeFullScreenTitlebar(in: window)
    }

    func windowDidExitFullScreen(_ notification: Notification) {
        guard let window = notification.object as? NSWindow else { return }
        alignWindowControls(window)
        (window.contentViewController as? BrowserViewController)?.stopObservingFullScreenTitlebar()
    }

    private func alignWindowControls(_ window: NSWindow) {
        guard !window.styleMask.contains(.fullScreen), let content = window.contentView else { return }
        let centerline = BrowserViewController.tabStripHeight / 2
        let point = content.convert(NSPoint(x: 0, y: content.bounds.maxY - centerline), to: nil)
        for type: NSWindow.ButtonType in [.closeButton, .miniaturizeButton, .zoomButton] {
            guard let button = window.standardWindowButton(type), let parent = button.superview else { continue }
            let y = parent.convert(point, from: nil).y - button.frame.height / 2
            if abs(button.frame.minY - y) > 0.25 {
                button.setFrameOrigin(NSPoint(x: button.frame.minX, y: y))
            }
        }
    }

    func rememberClosedTab(_ snapshot: ClosedTab) {
        if closedTabs.count == 12 { closedTabs.removeFirst() }
        closedTabs.append(snapshot)
    }

    func takeClosedTab() -> ClosedTab? { closedTabs.popLast() }

    func bookmarksChanged() {
        for window in windows {
            (window.contentViewController as? BrowserViewController)?.refreshBookmarks()
        }
    }

    func historyCleared() {
        closedTabs.removeAll()
        AddressSuggestions.shared.clearHistory()
        for window in windows {
            (window.contentViewController as? BrowserViewController)?.historyCleared()
        }
    }

    func passwordsChanged() {
        for browser in browsers { browser.passwordsChanged() }
    }

    private func sleepTabs(_ trigger: TabSleepTrigger) {
        for window in windows {
            (window.contentViewController as? BrowserViewController)?.sleepBackgroundTabs(trigger)
        }
    }

    private func handleEvent(_ event: NSEvent) -> Bool {
        guard let window = event.window, window.attachedSheet == nil,
              let browser = window.contentViewController as? BrowserViewController else { return false }
        if event.type == .leftMouseDown {
            guard !window.styleMask.contains(.fullScreen) else { return false }
            let point = browser.view.convert(event.locationInWindow, from: nil)
            let top = browser.view.bounds.maxY - point.y
            guard (0..<BrowserViewController.tabStripHeight).contains(top), browser.dragRegion?.contains(point.x) == true else { return false }
            if event.clickCount > 1 { browser.handle("window_max") }
            else { window.performDrag(with: event) }
            return true
        }

        let keys = event.modifierFlags.intersection([.command, .control, .option, .shift])
        if keys == [.command], let digit = event.charactersIgnoringModifiers?.first,
           let number = digit.wholeNumberValue, (1...9).contains(number) {
            browser.selectTab(number: number)
            return true
        }
        if event.keyCode == 48 && (keys == [.control] || keys == [.control, .shift]) {
            browser.handle("cycle_tab", data: ["delta": keys.contains(.shift) ? -1.0 : 1.0])
            return true
        }
        if event.keyCode == 96 && keys.isEmpty {
            browser.handle("reload")
            return true
        }
        if event.charactersIgnoringModifiers?.utf16.first == UInt16(NSF12FunctionKey), keys.isEmpty {
            browser.handle("menu", data: ["action": "devtools"])
            return true
        }
        if keys == [.option] && [123, 124].contains(event.keyCode) {
            browser.handle(event.keyCode == 123 ? "back" : "forward")
            return true
        }
        if keys == [.command, .shift] && [51, 117].contains(event.keyCode) {
            browser.handle("clear_history_prompt")
            return true
        }
        return false
    }

    @MainActor private func setupMenu() {
        let main = NSMenu()
        NSApp.mainMenu = main

        func addMenu(_ title: String) -> NSMenu {
            let menu = NSMenu(title: title)
            let item = NSMenuItem()
            item.submenu = menu
            main.addItem(item)
            return menu
        }

        func command(_ menu: NSMenu, _ title: String, _ command: String, _ key: String = "",
                     modifiers: NSEvent.ModifierFlags = [.command]) {
            let item = NSMenuItem(title: title, action: #selector(menuCommand(_:)), keyEquivalent: key)
            item.keyEquivalentModifierMask = modifiers
            item.target = self
            item.representedObject = command
            menu.addItem(item)
        }

        let app = addMenu("SwiftFox")
        command(app, "About SwiftFox", "about")
        command(app, "Check for Updates…", "check_updates")
        app.addItem(.separator())
        app.addItem(withTitle: "Hide SwiftFox", action: #selector(NSApplication.hide(_:)), keyEquivalent: "h")
        app.addItem(withTitle: "Quit SwiftFox", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")

        let file = addMenu("File")
        command(file, "New Tab", "new_tab", "t")
        command(file, "New Window", "new_window", "n")
        command(file, "New Incognito Window", "incognito", "n", modifiers: [.command, .shift])
        file.addItem(.separator())
        command(file, "Close Tab", "close_tab", "w")
        command(file, "Reopen Closed Tab", "reopen_tab", "t", modifiers: [.command, .shift])
        command(file, "Print…", "print", "p")
        command(file, "Copy Page Link", "copy_page_link", "c", modifiers: [.command, .shift])
        command(file, "Copy Clean Link", "copy_clean_link")
        file.addItem(.separator())
        command(file, "Find…", "find", "f")
        command(file, "Find Next", "find_next", "g")
        command(file, "Find Previous", "find_previous", "g", modifiers: [.command, .shift])

        let edit = addMenu("Edit")
        edit.addItem(withTitle: "Undo", action: Selector(("undo:")), keyEquivalent: "z")
        edit.addItem(withTitle: "Redo", action: Selector(("redo:")), keyEquivalent: "Z")
        edit.addItem(.separator())
        edit.addItem(withTitle: "Cut", action: #selector(NSText.cut(_:)), keyEquivalent: "x")
        edit.addItem(withTitle: "Copy", action: #selector(NSText.copy(_:)), keyEquivalent: "c")
        edit.addItem(withTitle: "Paste", action: #selector(NSText.paste(_:)), keyEquivalent: "v")
        edit.addItem(withTitle: "Select All", action: #selector(NSText.selectAll(_:)), keyEquivalent: "a")

        let view = addMenu("View")
        command(view, "Focus Address Bar", "focus_address", "l")
        command(view, "Reload / Stop", "reload", "r")
        command(view, "Zoom In", "zoom_in", "=")
        command(view, "Zoom Out", "zoom_out", "-")
        command(view, "Actual Size", "zoom_reset", "0")
        view.addItem(.separator())
        command(view, "Developer Tools", "devtools", "i", modifiers: [.command, .option])
        command(view, "Sleep Background Tabs", "sleep_background_tabs")
        view.addItem(.separator())
        command(view, "Block Ads & Trackers", "toggle_blocker")
        view.items.last?.state = ContentBlocker.shared.isEnabled ? .on : .off

        let history = addMenu("History")
        command(history, "Show History", "history", "y")
        command(history, "Clear History…", "clear_history_prompt")
        history.addItem(.separator())
        command(history, "Downloads", "downloads", "l", modifiers: [.command, .option])
        command(history, "Passwords", "passwords")

        let bookmarks = addMenu("Bookmarks")
        command(bookmarks, "Show Bookmarks", "bookmarks", "o", modifiers: [.command, .shift])
        command(bookmarks, "Toggle Bookmarks Bar", "toggle_bookmarks", "b", modifiers: [.command, .shift])

        let window = addMenu("Window")
        NSApp.windowsMenu = window
        command(window, "Minimize", "window_min", "m")
        command(window, "Maximize / Restore", "window_max")
    }

    @MainActor @objc private func menuCommand(_ item: NSMenuItem) {
        guard let action = item.representedObject as? String else { return }
        if action == "check_updates" {
            updates.checkNow()
            return
        }
        if action == "toggle_blocker" {
            let blocker = ContentBlocker.shared
            blocker.isEnabled.toggle()
            item.state = blocker.isEnabled ? .on : .off
            return
        }
        if let browser = activeBrowser {
            switch action {
            case "new_tab", "close_tab", "reopen_tab", "focus_address", "reload", "window_min", "window_max", "clear_history_prompt":
                browser.handle(action)
            case "zoom_in": browser.handle("zoom", data: ["delta": 0.1])
            case "zoom_out": browser.handle("zoom", data: ["delta": -0.1])
            case "zoom_reset": browser.handle("zoom", data: ["reset": true])
            default: browser.handle("menu", data: ["action": action])
            }
        } else {
            if action == "incognito" { openWindow(incognito: true) }
            else if ["new_tab", "new_window"].contains(action) { openWindow() }
            else if action == "about" { openWindow(initialURL: InternalPage.about.url) }
            else if action == "reopen_tab", let snapshot = takeClosedTab() {
                let browser = openWindow()
                browser.reopen(snapshot)
            }
        }
    }
}
