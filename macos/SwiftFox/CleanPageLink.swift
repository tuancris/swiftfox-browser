import Foundation

/// Strip common campaign parameters without re-encoding the remaining query or fragment.
func cleanPageLink(_ link: String) -> String {
    let (beforeFragment, fragment) = split(link[...], at: "#")
    let (base, query) = split(beforeFragment, at: "?")
    guard let query else { return link }

    let fields = query.split(separator: "&", omittingEmptySubsequences: false)
    let kept = fields.filter { field in
        let (rawKey, _) = split(field, at: "=")
        guard let key = rawKey.removingPercentEncoding?.lowercased() else { return true }
        return !key.hasPrefix("utm_") && !["fbclid", "gclid", "msclkid", "dclid"].contains(key)
    }
    guard fields.count != kept.count else { return link }
    let cleanQuery = kept.isEmpty ? "" : "?" + kept.joined(separator: "&")
    return String(base) + cleanQuery + (fragment.map { "#" + $0 } ?? "")
}

private func split(_ text: Substring, at separator: Character) -> (Substring, Substring?) {
    guard let index = text.firstIndex(of: separator) else { return (text, nil) }
    return (text[..<index], text[text.index(after: index)...])
}
