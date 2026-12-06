import AppKit
import WebKit

/// Offers to save sign-ins after a login form is submitted and fills them back in when the user
/// focuses a login field. The script runs in its own content world, so page scripts cannot call
/// the native bridge or see the helper functions.
final class PasswordAutofill: NSObject, WKScriptMessageHandler {
    static let messageName = "swiftfoxPasswords"
    static let world = WKContentWorld.world(name: "SwiftFox Passwords")

    static let userScript = WKUserScript(
        source: """
            (() => {
              if (globalThis.__sfPw) return;
              const post = message => {
                try { window.webkit.messageHandlers.swiftfoxPasswords.postMessage(message); } catch (_) {}
              };
              const shown = el => !!el && !el.disabled && !el.readOnly &&
                (el.offsetWidth > 0 || el.offsetHeight > 0 || el.getClientRects().length > 0);
              const isPassword = el => el instanceof HTMLInputElement && el.type === 'password';
              const isUser = el => el instanceof HTMLInputElement &&
                ['text', 'email', 'tel', ''].includes(el.type) &&
                !/one-time-code/i.test(el.autocomplete || '');
              const scopeOf = el => (el && (el.form || el.closest('form'))) || document;
              const passwords = root => [...root.querySelectorAll('input[type="password"]')].filter(shown);
              const userFor = (pw, root) => {
                const inputs = [...root.querySelectorAll('input')];
                const index = pw ? inputs.indexOf(pw) : inputs.length;
                let fallback = null;
                for (let i = index - 1; i >= 0; i--) {
                  const input = inputs[i];
                  if (!isUser(input)) continue;
                  if (shown(input)) return input;
                  if (!fallback && input.value) fallback = input;
                }
                return root.querySelector('input[autocomplete~="username"]') || fallback;
              };

              let lastSentAt = 0;
              let typedUser = '';
              let lastGesture = 0;
              const filled = new WeakSet();

              const capture = root => {
                const list = passwords(root).filter(pw => pw.value);
                if (!list.length) return;
                // Sign-up and change-password forms put the new password last.
                const pw = list[list.length - 1];
                const user = userFor(pw, root);
                const username = ((user && user.value) || typedUser || '').trim();
                if (Date.now() - lastSentAt < 1500) return;
                lastSentAt = Date.now();
                post({type: 'save', username, password: pw.value});
              };
              const loginScope = el => {
                const root = scopeOf(el);
                return passwords(root).length ? root : (passwords(document).length ? document : null);
              };

              document.addEventListener('submit', event => {
                if (event.isTrusted) capture(scopeOf(event.target));
              }, true);
              document.addEventListener('click', event => {
                if (!event.isTrusted) return;
                const button = event.target.closest &&
                  event.target.closest('button, input[type="submit"], input[type="image"], [role="button"]');
                const root = button && loginScope(button);
                if (root) capture(root);
              }, true);
              document.addEventListener('keydown', event => {
                if (!event.isTrusted) return;
                if (event.key === 'Tab') lastGesture = Date.now();
                if (event.key !== 'Enter' || !(event.target instanceof HTMLInputElement)) return;
                const root = loginScope(event.target);
                if (root) capture(root);
              }, true);
              document.addEventListener('input', event => {
                const el = event.target;
                if (isUser(el) && (/user|mail|login|account|phone/i.test(el.name + el.id + el.autocomplete) || el.type === 'email'))
                  typedUser = el.value;
              }, true);
              document.addEventListener('pointerdown', event => {
                if (event.isTrusted) lastGesture = Date.now();
              }, true);
              document.addEventListener('focusin', event => {
                const el = event.target;
                if (Date.now() - lastGesture > 1000 || filled.has(el) || !(isPassword(el) || isUser(el)) || el.value) return;
                if (!isPassword(el) && !passwords(scopeOf(el)).length &&
                    !/username|email/i.test(el.autocomplete || '') && el.type !== 'email') return;
                post({type: 'fill'});
              }, true);

              const setValue = (el, value) => {
                if (!el) return;
                Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(el, value);
                el.dispatchEvent(new Event('input', {bubbles: true}));
                el.dispatchEvent(new Event('change', {bubbles: true}));
                filled.add(el);
              };
              globalThis.__sfPw = {
                fill(origin, username, password) {
                  if (location.origin !== origin) return;
                  const focused = document.activeElement;
                  if (!(isPassword(focused) || isUser(focused)) || !shown(focused) || focused.value) return;
                  const root = scopeOf(focused);
                  const pw = isPassword(focused) ? focused : passwords(root)[0] || null;
                  const user = isUser(focused) ? focused : userFor(pw, root);
                  if (user && username && !user.value) setValue(user, username);
                  if (pw) setValue(pw, password);

                }
              };
            })();
            """,
        injectionTime: .atDocumentEnd,
        forMainFrameOnly: true,
        in: world
    )

    private weak var browser: BrowserViewController?
    init(browser: BrowserViewController) {
        self.browser = browser
    }

    func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
        guard message.frameInfo.isMainFrame, let page = message.webView,
              browser?.isActivePage(page) == true, let body = message.body as? [String: Any],
              let type = body["type"] as? String else { return }
        let security = message.frameInfo.securityOrigin
        guard let origin = PasswordVault.origin(protocol: security.protocol, host: security.host,
                                                port: security.port) else { return }
        switch type {
        case "save":
            guard let password = body["password"] as? String, !password.isEmpty,
                  password.count <= 4096 else { return }
            let username = body["username"] as? String ?? ""
            guard username.utf8.count <= 2048 else { return }
            offerToSave(origin: origin, username: username, password: password)
        case "fill":
            fill(page: page, frame: message.frameInfo, origin: origin)
        default:
            break
        }
    }

    private func fill(page: WKWebView, frame: WKFrameInfo, origin: String) {
        guard PasswordVault.shared.hasCredentials(for: origin) else { return }
        let saved = PasswordVault.shared.credentials(for: origin)
        let host = URL(string: origin)?.host ?? origin
        let menu = NSMenu(title: "Saved passwords")
        let heading = NSMenuItem(title: "Fill saved password for \(host)", action: nil, keyEquivalent: "")
        heading.isEnabled = false
        menu.addItem(heading)
        menu.addItem(.separator())
        for credential in saved {
            let item = NSMenuItem(title: credential.username.isEmpty ? "(no username)" : credential.username,
                                  action: #selector(pickCredential(_:)), keyEquivalent: "")
            item.target = self
            item.representedObject = Pick(credential: credential, page: page, frame: frame)
            menu.addItem(item)
        }
        guard let window = page.window else { return }
        let location = page.convert(window.mouseLocationOutsideOfEventStream, from: nil)
        menu.popUp(positioning: nil, at: location, in: page)
    }

    private final class Pick {
        let credential: SavedPassword
        weak var page: WKWebView?
        let frame: WKFrameInfo
        init(credential: SavedPassword, page: WKWebView, frame: WKFrameInfo) {
            self.credential = credential
            self.page = page
            self.frame = frame
        }
    }

    @objc private func pickCredential(_ item: NSMenuItem) {
        guard let pick = item.representedObject as? Pick, let page = pick.page else { return }
        apply(pick.credential, page: page, frame: pick.frame)
    }

    private func apply(_ credential: SavedPassword, page: WKWebView, frame: WKFrameInfo) {
        page.callAsyncJavaScript("globalThis.__sfPw?.fill(origin, username, password)",
                                 arguments: ["origin": credential.origin, "username": credential.username,
                                             "password": credential.password],
                                 in: frame, in: Self.world) { _ in }
        PasswordVault.shared.markUsed(id: credential.id)
    }

    private func offerToSave(origin: String, username: String, password: String) {
        let vault = PasswordVault.shared
        let decision = vault.decision(origin: origin, username: username, password: password)
        if case .none = decision { return }
        guard let window = browser?.view.window, window.attachedSheet == nil else { return }

        let host = URL(string: origin)?.host ?? origin
        let alert = NSAlert()
        alert.icon = NSImage(systemSymbolName: "key.fill", accessibilityDescription: nil)
        let account = username.isEmpty ? "" : " for \(username)"
        if case .update = decision {
            alert.messageText = "Update saved password\(account) on \(host)?"
            alert.addButton(withTitle: "Update")
            alert.addButton(withTitle: "Not Now")
        } else {
            alert.messageText = "Save password\(account) on \(host)?"
            alert.addButton(withTitle: "Save")
            alert.addButton(withTitle: "Not Now")
            alert.addButton(withTitle: "Never for This Site")
        }
        alert.informativeText = "SwiftFox encrypts it and keeps it only on this Mac. It is never uploaded anywhere."
        alert.beginSheetModal(for: window) { [weak self] response in
            do {
                switch response {
                case .alertFirstButtonReturn:
                    try vault.save(origin: origin, username: username, password: password)
                    self?.browser?.passwordsChanged()
                case .alertThirdButtonReturn:
                    try vault.neverSave(origin)
                default:
                    break
                }
            } catch {
                NSLog("SwiftFox could not save a password: %@", String(describing: error))
            }
        }
    }
}
