import Foundation

struct AddressSuggestion: Equatable {
    let title: String
    let url: String
    let source: String

    var toolbarValue: [String: String] { ["title": title, "url": url, "kind": source] }
}

final class AddressSuggestions {
    static let shared = AddressSuggestions()

    private struct Entry {
        let item: AddressSuggestion
        let title: String
        let address: String
        let host: String
        let weight: Int

        init?(_ item: AddressSuggestion, weight: Int) {
            guard let url = URL(string: item.url), isWebURL(url), let host = url.host?.lowercased() else { return nil }
            self.item = item
            title = item.title.lowercased()
            address = item.url.lowercased()
            self.host = host.hasPrefix("www.") ? String(host.dropFirst(4)) : host
            self.weight = weight
        }

        func score(_ query: String) -> Int? {
            let matchesTitle = title.contains(query)
            let matchesAddress = address.contains(query)
            guard matchesTitle || matchesAddress || host.contains(query) else { return nil }
            return 10 + weight + (title.hasPrefix(query) || host.hasPrefix(query) ? 50 : 0)
                + (matchesAddress ? 20 : 0) + (matchesTitle ? 15 : 0)
        }
    }

    private let queue = DispatchQueue(label: "com.swiftfox.address-suggestions", qos: .userInitiated)
    // Everything below is confined to queue.
    private var bookmarkRevision: Int?
    private var historyRevision: Int?
    private var bookmarks: [Entry] = []
    private var history: [Entry] = []

    func search(_ query: String, completion: @escaping ([AddressSuggestion]) -> Void) -> DispatchWorkItem {
        let bookmarkStore = BookmarkManager.shared
        let historyStore = HistoryManager.shared
        let bookmarkRevision = bookmarkStore.revision
        let historyRevision = historyStore.revision
        let savedBookmarks = bookmarkStore.getAll()
        let savedHistory = historyStore.getAll()

        let work = DispatchWorkItem {
            if self.bookmarkRevision != bookmarkRevision {
                self.bookmarks = savedBookmarks.compactMap {
                    Entry(AddressSuggestion(title: $0.title, url: $0.urlString, source: "bookmark"), weight: 30)
                }
                self.bookmarkRevision = bookmarkRevision
            }
            if self.historyRevision != historyRevision {
                self.history = savedHistory.compactMap {
                    Entry(AddressSuggestion(title: $0.title, url: $0.urlString, source: "history"), weight: min($0.visitCount, 40))
                }
                self.historyRevision = historyRevision
            }

            let results = self.rank(query)
            DispatchQueue.main.async { completion(results) }
        }
        queue.async(execute: work)
        return work
    }

    func clearHistory() {
        queue.async {
            self.history.removeAll()
            self.historyRevision = nil
        }
    }

    private func rank(_ query: String) -> [AddressSuggestion] {
        var best: [(item: AddressSuggestion, score: Int)] = []
        for entry in [bookmarks, history].lazy.joined() {
            guard let score = entry.score(query) else { continue }
            if let existing = best.firstIndex(where: { $0.item.url == entry.item.url }) {
                guard score > best[existing].score else { continue }
                best.remove(at: existing)
            }
            let index = best.firstIndex { score > $0.score || (score == $0.score && entry.item.url < $0.item.url) }
                ?? best.endIndex
            guard index < 8 else { continue }
            best.insert((entry.item, score), at: index)
            if best.count > 8 { best.removeLast() }
        }
        return best.map(\.item)
    }
}
