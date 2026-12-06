import AppKit
import WebKit

/// Native find-in-page bar (⌘F). Uses WebKit's own search, so matches are highlighted and
/// scrolled into view without injecting anything into the page.
final class FindBar: NSView, NSSearchFieldDelegate {
    static let height: CGFloat = 36

    var onClose: (() -> Void)?
    weak var page: WKWebView?

    private let field = NSSearchField()
    private let status = NSTextField(labelWithString: "")
    private let previous = NSButton()
    private let next = NSButton()
    private let close = NSButton()

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layer?.backgroundColor = NSColor(calibratedWhite: 0.97, alpha: 1).cgColor

        field.placeholderString = "Find in page"
        field.sendsSearchStringImmediately = true
        field.sendsWholeSearchString = false
        field.delegate = self
        field.target = self
        field.action = #selector(searchChanged)

        status.textColor = .secondaryLabelColor
        status.font = .systemFont(ofSize: 12)
        status.alignment = .right

        configure(previous, symbol: "chevron.up", tip: "Previous match (⇧⌘G)", action: #selector(findPrevious))
        configure(next, symbol: "chevron.down", tip: "Next match (⌘G)", action: #selector(findNext))
        configure(close, symbol: "xmark", tip: "Close (Esc)", action: #selector(closeBar))

        for view in [field, status, previous, next, close] as [NSView] { addSubview(view) }
    }

    required init?(coder: NSCoder) { fatalError("Programmatic view only") }

    private func configure(_ button: NSButton, symbol: String, tip: String, action: Selector) {
        button.image = NSImage(systemSymbolName: symbol, accessibilityDescription: tip)
        button.bezelStyle = .texturedRounded
        button.isBordered = false
        button.toolTip = tip
        button.target = self
        button.action = action
    }

    override func layout() {
        super.layout()
        let h = bounds.height
        let right = bounds.width - 10
        close.frame = NSRect(x: right - 24, y: (h - 24) / 2, width: 24, height: 24)
        next.frame = NSRect(x: close.frame.minX - 28, y: (h - 24) / 2, width: 24, height: 24)
        previous.frame = NSRect(x: next.frame.minX - 26, y: (h - 24) / 2, width: 24, height: 24)
        status.frame = NSRect(x: previous.frame.minX - 96, y: (h - 16) / 2, width: 88, height: 16)
        let fieldWidth = min(280, max(140, status.frame.minX - 18))
        field.frame = NSRect(x: status.frame.minX - fieldWidth - 6, y: (h - 24) / 2, width: fieldWidth, height: 24)
    }

    override func draw(_ dirtyRect: NSRect) {
        super.draw(dirtyRect)
        NSColor(calibratedWhite: 0.86, alpha: 1).setFill()
        NSRect(x: 0, y: 0, width: bounds.width, height: 1).fill()
    }

    func activate(with selection: String? = nil) {
        if let selection, !selection.isEmpty { field.stringValue = selection }
        window?.makeFirstResponder(field)
        field.currentEditor()?.selectAll(nil)
        if !field.stringValue.isEmpty { find(backwards: false) }
    }

    var query: String { field.stringValue }

    @objc private func searchChanged() { find(backwards: false) }
    @objc func findNext() { find(backwards: false) }
    @objc func findPrevious() { find(backwards: true) }
    @objc private func closeBar() { onClose?() }

    private func find(backwards: Bool) {
        let text = field.stringValue
        guard let page, !text.isEmpty else {
            status.stringValue = ""
            return
        }
        let configuration = WKFindConfiguration()
        configuration.backwards = backwards
        configuration.caseSensitive = false
        configuration.wraps = true
        page.find(text, configuration: configuration) { [weak self] result in
            guard let self, self.field.stringValue == text else { return }
            self.status.stringValue = result.matchFound ? "" : "No results"
            self.status.textColor = result.matchFound ? .secondaryLabelColor : .systemRed
        }
    }

    func control(_ control: NSControl, textView: NSTextView, doCommandBy selector: Selector) -> Bool {
        switch selector {
        case #selector(NSResponder.insertNewline(_:)):
            let shift = NSApp.currentEvent?.modifierFlags.contains(.shift) == true
            find(backwards: shift)
            return true
        case #selector(NSResponder.cancelOperation(_:)):
            onClose?()
            return true
        default:
            return false
        }
    }
}
