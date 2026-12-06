import WebKit

enum TabActivity {
    static let messageName = "tabActivity"
    static let world = WKContentWorld.world(name: "SwiftFox Tab Activity")
    static let userScript = WKUserScript(
        source: """
            (() => {
              let edited = false;
              const track = event => {
                if (!event.isTrusted || edited) return;
                edited = true;
                window.webkit.messageHandlers.tabActivity.postMessage('edited');
              };
              for (const type of ['beforeinput', 'input', 'change'])
                document.addEventListener(type, track, {capture: true, passive: true});
              globalThis.__swiftFoxMaySleep = () => !edited && !window.opener &&
                !document.pictureInPictureElement && !document.fullscreenElement;
            })();
            """,
        injectionTime: .atDocumentStart,
        forMainFrameOnly: false,
        in: world
    )
}
