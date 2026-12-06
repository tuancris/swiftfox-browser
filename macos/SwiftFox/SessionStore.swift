import Foundation

/// Remembers the tabs of regular (non-incognito) windows so they come back on the next launch.
/// Restored tabs stay asleep until selected, so a big session costs almost no memory at startup.
struct SessionTab: Codable, Equatable {
    var url: String
    var title: String
    var zoom: Double
}

struct SessionWindow: Codable, Equatable {
    var tabs: [SessionTab]
    var active: Int
}

enum SessionStore {
    private static var fileURL: URL = {
        let appSupport = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first!
        let directory = appSupport.appendingPathComponent("SwiftFox", isDirectory: true)
        try? FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        return directory.appendingPathComponent("session.json")
    }()

    private static var lastSaved: [SessionWindow]?

    static func load() -> [SessionWindow] {
        guard let data = try? Data(contentsOf: fileURL),
              let windows = try? JSONDecoder().decode([SessionWindow].self, from: data) else { return [] }
        return windows.filter { !$0.tabs.isEmpty }
    }

    static func save(_ windows: [SessionWindow]) {
        guard windows != lastSaved else { return }
        do {
            try JSONEncoder().encode(windows).write(to: fileURL, options: .atomic)
            lastSaved = windows
        } catch {
            NSLog("SwiftFox session write failed: %@", String(describing: error))
        }
    }
}
