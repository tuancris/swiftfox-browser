import Foundation

public struct HistoryItem: Codable, Identifiable {
    public let id: UUID
    public let title: String
    public let urlString: String
    public let timestamp: Date
    public var visitCount: Int

    public init(id: UUID = UUID(), title: String, urlString: String, timestamp: Date = Date(), visitCount: Int = 1) {
        self.id = id
        self.title = title.isEmpty ? urlString : title
        self.urlString = urlString
        self.timestamp = timestamp
        self.visitCount = visitCount
    }
}

public class HistoryManager {
    private static var instance: HistoryManager?
    public static var shared: HistoryManager {
        if let instance { return instance }
        let manager = HistoryManager()
        instance = manager
        return manager
    }

    static func flushIfOpened() { instance?.flush() }
    private let fileURL: URL
    private(set) var revision = 0
    private var items: [HistoryItem] = []
    private var pendingSave: DispatchWorkItem?
    private let queue = DispatchQueue(label: "com.swiftfox.history", qos: .utility)

    private init() {
        let appSupport = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first!
        let swiftFoxDir = appSupport.appendingPathComponent("SwiftFox", isDirectory: true)
        try? FileManager.default.createDirectory(at: swiftFoxDir, withIntermediateDirectories: true)
        self.fileURL = swiftFoxDir.appendingPathComponent("history.json")
        load()
    }

    private func load() {
        guard let data = try? Data(contentsOf: fileURL),
              let decoded = try? JSONDecoder().decode([HistoryItem].self, from: data) else {
            return
        }
        self.items = decoded
    }

    private func save() {
        pendingSave?.cancel()
        let snapshot = items
        let fileURL = fileURL
        let save = DispatchWorkItem {
            do {
                try JSONEncoder().encode(snapshot).write(to: fileURL, options: .atomic)
            } catch {
                NSLog("SwiftFox history write failed: %@", String(describing: error))
            }
        }
        pendingSave = save
        queue.asyncAfter(deadline: .now() + .milliseconds(250), execute: save)
    }

    func flush() {
        guard let save = pendingSave else { return }
        save.cancel()
        pendingSave = nil
        let snapshot = items
        queue.sync {
            do {
                try JSONEncoder().encode(snapshot).write(to: fileURL, options: .atomic)
            } catch {
                NSLog("SwiftFox history write failed: %@", String(describing: error))
            }
        }
    }

    public func add(title: String, urlString: String) {
        guard !urlString.isEmpty, !urlString.hasPrefix("about:"), !urlString.hasPrefix("file:") else { return }
        
        if let idx = items.firstIndex(where: { $0.urlString == urlString }) {
            let existing = items[idx]
            items.remove(at: idx)
            let updated = HistoryItem(
                id: existing.id,
                title: title.isEmpty ? existing.title : title,
                urlString: urlString,
                timestamp: Date(),
                visitCount: existing.visitCount + 1
            )
            items.insert(updated, at: 0)
        } else {
            let newItem = HistoryItem(title: title, urlString: urlString)
            items.insert(newItem, at: 0)
        }

        // Limit to 5000 entries for lightweight storage
        if items.count > 5000 {
            items = Array(items.prefix(5000))
        }
        revision &+= 1
        save()
    }

    public func getAll() -> [HistoryItem] {
        return items
    }

    func updateTitle(_ title: String, for url: URL) {
        guard !title.isEmpty, let index = items.firstIndex(where: { $0.urlString == url.absoluteString }),
              items[index].title != title else { return }
        let entry = items[index]
        items[index] = HistoryItem(id: entry.id, title: title, urlString: entry.urlString,
                                   timestamp: entry.timestamp, visitCount: entry.visitCount)
        revision &+= 1
        save()
    }

    func clearAll() throws {
        pendingSave?.cancel()
        pendingSave = nil
        try queue.sync {
            try JSONEncoder().encode([HistoryItem]()).write(to: fileURL, options: .atomic)
        }
        items.removeAll()
        revision &+= 1
    }
}
