import AppKit
import WebKit

/// Saves downloads in Downloads and keeps a bounded list for the Downloads page.
final class DownloadManager: NSObject, WKDownloadDelegate {
    static let shared = DownloadManager(persistent: true)
    static let didChange = Notification.Name("SwiftFoxDownloadsChanged")

    enum State: String, Codable { case running, finished, failed, cancelled }

    final class Item {
        let id: String
        let source: String
        var filename = ""
        var destination: URL?
        var state = State.running
        var fraction = 0.0
        var received: Int64 = 0
        var expected: Int64 = -1
        var error = ""
        var download: WKDownload?
        var observation: NSKeyValueObservation?

        init(source: String, id: String = UUID().uuidString) {
            self.source = source
            self.id = id
        }
    }

    private struct Record: Codable {
        let id: String
        let filename: String
        let destination: URL?
        let state: State
    }

    private let historyFile: URL?
    private(set) var items: [Item] = []
    private var byDownload: [ObjectIdentifier: Item] = [:]
    private var notifyScheduled = false

    init(persistent: Bool) {
        if persistent, let support = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first {
            let directory = support.appendingPathComponent("SwiftFox", isDirectory: true)
            try? FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
            historyFile = directory.appendingPathComponent("downloads.json")
        } else {
            historyFile = nil
        }
        super.init()
        if let historyFile, let data = try? Data(contentsOf: historyFile),
           let records = try? JSONDecoder().decode([Record].self, from: data) {
            items = records.prefix(100).map { record in
                let item = Item(source: "", id: record.id)
                item.filename = record.filename
                item.destination = record.destination
                item.state = record.state
                item.fraction = record.state == .finished ? 1 : 0
                return item
            }
        }
    }

    var hasActive: Bool { items.contains { $0.state == .running } }

    /// Overall progress 0...100 for running downloads, or nil when nothing is running.
    var activeProgress: Int? {
        let running = items.filter { $0.state == .running }
        guard !running.isEmpty else { return nil }
        let total = running.reduce(0.0) { $0 + $1.fraction } / Double(running.count)
        return Int((total * 100).rounded())
    }

    func track(_ download: WKDownload) {
        let item = Item(source: download.originalRequest?.url?.absoluteString ?? "")
        item.download = download
        item.observation = download.progress.observe(\.fractionCompleted, options: [.new]) { [weak self, weak item] progress, _ in
            DispatchQueue.main.async {
                guard let item else { return }
                item.fraction = progress.fractionCompleted.isFinite ? progress.fractionCompleted : 0
                item.received = progress.completedUnitCount
                item.expected = progress.totalUnitCount
                self?.scheduleNotify()
            }
        }
        items.insert(item, at: 0)
        trimHistory()
        byDownload[ObjectIdentifier(download)] = item
        download.delegate = self
        notify()
    }

    func cancel(id: String) {
        guard let item = items.first(where: { $0.id == id }), item.state == .running else { return }
        // WebKit owns cleanup of partial files. Never delete the destination after
        // cancellation: the operation may already have completed.
        guard let download = item.download else { return }
        download.cancel { [weak self, weak item] _ in
            guard let item, item.state == .running else { return }
            self?.finish(item, state: .cancelled)
        }
    }

    func reveal(id: String) {
        guard let destination = items.first(where: { $0.id == id })?.destination else { return }
        if FileManager.default.fileExists(atPath: destination.path) {
            NSWorkspace.shared.activateFileViewerSelecting([destination])
        } else {
            NSWorkspace.shared.open(destination.deletingLastPathComponent())
        }
    }

    func open(id: String) {
        guard let item = items.first(where: { $0.id == id }), item.state == .finished,
              let destination = item.destination, FileManager.default.fileExists(atPath: destination.path) else { return }
        NSWorkspace.shared.open(destination)
    }

    func clearFinished() {
        items.removeAll { $0.state != .running }
        persistHistory()
        notify()
    }

    func download(_ download: WKDownload, decideDestinationUsing response: URLResponse, suggestedFilename: String,
                  completionHandler: @escaping (URL?) -> Void) {
        guard let item = byDownload[ObjectIdentifier(download)] else { completionHandler(nil); return }
        let folder = FileManager.default.urls(for: .downloadsDirectory, in: .userDomainMask).first
            ?? FileManager.default.homeDirectoryForCurrentUser
        do {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        } catch {
            item.filename = suggestedFilename
            item.error = error.localizedDescription
            finish(item, state: .failed)
            completionHandler(nil)
            return
        }
        let reserved = Set(items.compactMap { $0.state == .running ? $0.destination : nil })
        let destination = Self.uniqueDestination(in: folder, for: suggestedFilename, reserved: reserved)
        item.filename = destination.lastPathComponent
        item.destination = destination
        if response.expectedContentLength > 0 { item.expected = response.expectedContentLength }
        notify()
        completionHandler(destination)
    }

    func downloadDidFinish(_ download: WKDownload) {
        guard let item = byDownload[ObjectIdentifier(download)] else { return }
        item.fraction = 1
        finish(item, state: .finished)
        if let destination = item.destination {
            // Bounces the Downloads stack in the Dock, the same signal Safari sends.
            DistributedNotificationCenter.default().post(name: .init("com.apple.DownloadFileFinished"),
                                                         object: destination.resolvingSymlinksInPath().path)
        }
    }

    func download(_ download: WKDownload, didFailWithError error: Error, resumeData: Data?) {
        guard let item = byDownload[ObjectIdentifier(download)], item.state == .running else { return }
        item.error = error.localizedDescription
        finish(item, state: .failed)
    }

    private func finish(_ item: Item, state: State) {
        item.state = state
        item.observation = nil
        if let download = item.download { byDownload[ObjectIdentifier(download)] = nil }
        item.download = nil
        trimHistory()
        persistHistory()
        notify()
    }

    private func trimHistory() {
        var finished = 0
        items.removeAll { item in
            guard item.state != .running else { return false }
            finished += 1
            return finished > 100
        }
    }

    private func persistHistory() {
        guard let historyFile else { return }
        let records = items.filter { $0.state != .running }.map {
            Record(id: $0.id, filename: $0.filename, destination: $0.destination, state: $0.state)
        }
        do {
            try JSONEncoder().encode(records).write(to: historyFile, options: .atomic)
        } catch {
            NSLog("SwiftFox could not save download history: %@", String(describing: error))
        }
    }

    static func uniqueDestination(in folder: URL, for suggested: String, reserved: Set<URL>) -> URL {
        var name = suggested.replacingOccurrences(of: "/", with: "_").replacingOccurrences(of: ":", with: "_")
        name = name.trimmingCharacters(in: .whitespacesAndNewlines)
        if name.isEmpty || name.hasPrefix(".") { name = "download" + name }
        let base = (name as NSString).deletingPathExtension
        let ext = (name as NSString).pathExtension
        var candidate = folder.appendingPathComponent(name)
        var counter = 1
        while reserved.contains(candidate) || FileManager.default.fileExists(atPath: candidate.path) {
            let numbered = ext.isEmpty ? "\(base) (\(counter))" : "\(base) (\(counter)).\(ext)"
            candidate = folder.appendingPathComponent(numbered)
            counter += 1
        }
        return candidate
    }

    private func scheduleNotify() {
        guard !notifyScheduled else { return }
        notifyScheduled = true
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.4) { [weak self] in
            self?.notifyScheduled = false
            self?.notify()
        }
    }

    private func notify() {
        NotificationCenter.default.post(name: Self.didChange, object: self)
    }

    /// JSON-friendly rows for the downloads page.
    func rows() -> [[String: Any]] {
        items.map { item in
            [
                "id": item.id,
                "name": item.filename.isEmpty ? (URL(string: item.source)?.lastPathComponent ?? "Download") : item.filename,
                "source": item.source,
                "state": item.state.rawValue,
                "percent": Int((item.fraction * 100).rounded()),
                "received": item.received,
                "expected": item.expected,
                "error": item.error,
                "exists": item.destination.map { FileManager.default.fileExists(atPath: $0.path) } ?? false,
            ]
        }
    }
}
