import Sparkle

@MainActor
final class AppUpdates {
    private var controller: SPUStandardUpdaterController?

    func start() {
        let updater = SPUStandardUpdaterController(
            startingUpdater: false, updaterDelegate: nil, userDriverDelegate: nil
        )
        updater.updater.clearFeedURLFromUserDefaults()
        updater.startUpdater()
        controller = updater
    }

    func checkNow() {
        controller?.checkForUpdates(nil)
    }
}
