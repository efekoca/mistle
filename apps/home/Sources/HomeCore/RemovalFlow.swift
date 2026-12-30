import Observation

@MainActor
@Observable
final class RemovalFlow: Identifiable {
    enum Step: Int, CaseIterable {
        case login, wallpaper, pause, quit

        var title: String {
            switch self {
            case .login: tr("Turn Off Launch at Login")
            case .wallpaper: tr("Restore Wallpapers")
            case .pause: tr("Pause Effects")
            case .quit: tr("Quit Mistle")
            }
        }

        var command: Command {
            switch self {
            case .login: .setLaunchAtLogin(false)
            case .wallpaper: .setWallpaper(false)
            case .pause: .setPaused(true)
            case .quit: .quit
            }
        }
    }

    enum Result: Equatable {
        case working, confirming, pending
        case done(String), failed(String)
    }

    private(set) var current = Step.login
    private(set) var results: [Step: Result] = [:]
    private(set) var pending: [String] = []
    private(set) var attempt = 0

    var busy: Bool { results[current] == .working || results[current] == .confirming }
    var quitting: Bool { current == .quit && busy }
    var canContinue: Bool { current != .quit && results[current] != nil && !busy }
    var complete: Bool {
        Step.allCases.dropLast().allSatisfy { step in
            if case .done = results[step] { return true }
            return false
        }
    }

    func start() -> Command? {
        guard !busy else { return nil }
        attempt += 1
        results[current] = .working
        return current.command
    }

    func skip() {
        guard canContinue, let next = Step(rawValue: current.rawValue + 1) else { return }
        current = next
    }

    func fail(_ reason: String) {
        guard busy else { return }
        results[current] = .failed(reason)
    }

    func receive(_ state: AgentState) {
        if let keys = state.wallpaperRestoreKeys {
            pending = keys.map { key in
                if let screen = state.namedScreens.first(where: { $0.key == key }) {
                    return tr("{0}: check the Space where you used Mistle.", screen.name)
                }
                return tr("Disconnected display ({0}): reconnect it to retry.", key)
            }
        }
        // Keep earlier results current if a display returns or the menu resumes effects.
        for step in Step.allCases.dropLast() {
            switch results[step] {
            case .working where state.applied == step.command, .confirming, .pending, .done:
                let result = check(step, state)
                results[step] = result
                if current == step, case .done = result { skip() }
            default: break
            }
        }
    }

    private func check(_ step: Step, _ state: AgentState) -> Result {
        switch step {
        case .login:
            guard state.launchAtLoginAvailable, !state.launchAtLogin, state.launchAtLoginRequiresApproval == false
            else { return .failed(tr("Check Mistle under Login Items in System Settings.")) }
            return .done(tr("Launch at Login is off."))
        case .wallpaper:
            if state.wallpaperChanging == true { return .confirming }
            guard !state.wallpaper, state.wallpaperRestoreKeys != nil
            else { return .failed(tr("Mistle couldn’t confirm the wallpaper change.")) }
            return pending.isEmpty ? .done(tr("No saved images left to restore.")) : .pending
        case .pause:
            guard state.paused, state.breakUntilMs == nil || state.pausedManually == true
            else { return .failed(tr("Mistle couldn’t confirm a lasting pause.")) }
            return .done(tr("Effects are paused."))
        case .quit:
            return .working
        }
    }
}
