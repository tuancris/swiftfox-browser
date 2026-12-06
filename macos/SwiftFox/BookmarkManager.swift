import Foundation

public struct BookmarkItem: Codable, Identifiable {
    public let id: UUID
    public var title: String
    public var urlString: String
    public var iconName: String?

    public init(id: UUID = UUID(), title: String, urlString: String, iconName: String? = nil) {
        self.id = id
        self.title = title
        self.urlString = urlString
        self.iconName = iconName
    }
}

public class BookmarkManager {
    public static let shared = BookmarkManager()
    private let fileURL: URL
    private(set) var revision = 0
    private var bookmarks: [BookmarkItem] = []

    private init() {
        let appSupport = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first!
        let swiftFoxDir = appSupport.appendingPathComponent("SwiftFox", isDirectory: true)
        try? FileManager.default.createDirectory(at: swiftFoxDir, withIntermediateDirectories: true)
        self.fileURL = swiftFoxDir.appendingPathComponent("bookmarks.json")
        load()
    }

    private func load() {
        if let data = try? Data(contentsOf: fileURL),
           let decoded = try? JSONDecoder().decode([BookmarkItem].self, from: data) {
            self.bookmarks = decoded
        } else {
            // Default bookmarks
            self.bookmarks = [
                BookmarkItem(title: "Google", urlString: "https://www.google.com"),
                BookmarkItem(title: "GitHub", urlString: "https://github.com"),
                BookmarkItem(title: "YouTube", urlString: "https://www.youtube.com"),
                BookmarkItem(title: "Gmail", urlString: "https://mail.google.com")
            ]
        }
    }

    public func getAll() -> [BookmarkItem] {
        bookmarks
    }

    private func update(_ bookmarks: [BookmarkItem]) throws {
        let data = try JSONEncoder().encode(bookmarks)
        try data.write(to: fileURL, options: .atomic)
        self.bookmarks = bookmarks
        revision &+= 1
    }

    func toggle(title: String, urlString: String) throws {
        if isBookmarked(urlString: urlString) {
            try remove(urlString: urlString)
        } else {
            let item = BookmarkItem(title: title, urlString: urlString)
            try update(bookmarks + [item])
        }
    }

    func remove(urlString: String) throws {
        try update(bookmarks.filter { $0.urlString != urlString })
    }

    func isBookmarked(urlString: String) -> Bool {
        bookmarks.contains { $0.urlString == urlString }
    }
}
