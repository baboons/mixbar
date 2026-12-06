import AppKit
import Observation
import ServiceManagement

/// UI state, refreshed from the engine about once a second.
@MainActor
@Observable
final class MixbarModel {
    static let shared = MixbarModel()

    private(set) var status: Status?
    private(set) var devices: [DeviceInfo] = []
    private(set) var players: [PlayerInfo] = []
    private(set) var startupError: String?
    var lastError: String?
    /// The "Other Apps" list (everything not playing right now) is expanded.
    var showOtherApps = UserDefaults.standard.bool(forKey: "showOtherApps") {
        didSet { if !demo { UserDefaults.standard.set(showOtherApps, forKey: "showOtherApps") } }
    }
    private(set) var launchAtLogin = SMAppService.mainApp.status == .enabled
    private(set) var cliInstallMessage: String?

    /// Counts menu openings, so views can reset per-opening state.
    private(set) var menuOpens = 0
    private var timer: Timer?
    private var tick = 0
    private var demo = false

    /// Apps that use audio or have settings, sorted by activity (the engine's order).
    var apps: [AppInfo] {
        (status?.apps ?? []).filter { $0.playing || $0.audio || $0.isCustomized || !$0.running }
    }

    var menuBarSymbol: String {
        if status?.recording != nil { return "record.circle" }
        if status?.autoPause.pausedByUs == true { return "pause.circle" }
        return "slider.vertical.3"
    }

    func start() {
        startupError = Engine.start()
        refresh(full: true)
        timer = Timer.scheduledTimer(withTimeInterval: 1, repeats: true) { _ in
            Task { @MainActor in MixbarModel.shared.refresh(full: false) }
        }
    }

    func menuDidOpen() {
        menuOpens += 1
        refresh(full: true)
    }

    /// Shows made-up apps and devices without starting the engine (see `Demo`).
    func startDemo() {
        demo = true
        showOtherApps = true
        (status, devices, players) = Demo.load()
    }

    /// Polls status; devices and players change rarely, so they refresh less often.
    func refresh(full: Bool) {
        guard startupError == nil, !demo else { return }
        tick += 1
        Engine.send(["cmd": "status"], as: Status.self) { [weak self] result in
            if case .success(let s) = result { self?.status = s }
        }
        if full || tick % 5 == 0 {
            Engine.send(["cmd": "devices"], as: [DeviceInfo].self) { [weak self] result in
                if case .success(let d) = result { self?.devices = d }
            }
        }
        if full || tick % 30 == 0 {
            Engine.send(["cmd": "players"], as: [PlayerInfo].self) { [weak self] result in
                if case .success(let p) = result { self?.players = p }
            }
        }
    }

    // MARK: Apps

    private func updateApp(_ key: String, _ change: (inout AppInfo) -> Void) {
        guard var s = status, let i = s.apps.firstIndex(where: { $0.key == key }) else { return }
        change(&s.apps[i])
        status = s
    }

    private func sendAppRequest(_ request: [String: Any]) {
        Engine.send(request, as: AppInfo.self) { [weak self] result in
            switch result {
            case .success(let info): self?.updateApp(info.key) { $0 = info }
            case .failure(let e): self?.lastError = e.message
            }
        }
    }

    func setVolume(_ app: AppInfo, _ volume: Int) {
        updateApp(app.key) { $0.volume = volume }
        sendAppRequest(["cmd": "set_volume", "app": app.key, "volume": volume])
    }

    func toggleMute(_ app: AppInfo) {
        updateApp(app.key) { $0.muted.toggle() }
        sendAppRequest(["cmd": "set_mute", "app": app.key, "muted": !app.muted])
    }

    func setPan(_ app: AppInfo, _ pan: Int) {
        updateApp(app.key) { $0.pan = pan }
        sendAppRequest(["cmd": "set_pan", "app": app.key, "pan": pan])
    }

    func reset(_ app: AppInfo) {
        sendAppRequest(["cmd": "reset", "app": app.key])
    }

    func resetAll() {
        Engine.send(["cmd": "reset"], as: Empty.self) { [weak self] result in
            if case .failure(let e) = result { self?.lastError = e.message }
            self?.refresh(full: false)
        }
    }

    // MARK: Output

    func selectOutput(_ device: DeviceInfo) {
        Engine.send(["cmd": "set_output", "device": device.uid], as: DeviceInfo.self) { [weak self] result in
            if case .failure(let e) = result { self?.lastError = e.message }
            self?.refresh(full: true)
        }
    }

    func setSystemVolume(_ volume: Int) {
        if var s = status, s.output != nil {
            s.output?.volume = volume
            status = s
        }
        Engine.send(["cmd": "set_system_volume", "volume": volume], as: DeviceInfo.self) { [weak self] result in
            if case .failure(let e) = result { self?.lastError = e.message }
        }
    }

    func toggleSystemMute() {
        Engine.send(["cmd": "set_system_mute"], as: DeviceInfo.self) { [weak self] result in
            if case .failure(let e) = result { self?.lastError = e.message }
            self?.refresh(full: false)
        }
    }

    // MARK: Auto-pause

    func setAutoPause(enabled: Bool) {
        Engine.send(["cmd": "auto_pause", "enabled": enabled], as: AutoPauseInfo.self) { [weak self] result in
            switch result {
            case .success(let info): self?.status?.autoPause = info
            case .failure(let e): self?.lastError = e.message
            }
        }
    }

    func setPlayer(_ bundleId: String) {
        Engine.send(["cmd": "auto_pause", "player": bundleId], as: AutoPauseInfo.self) { [weak self] result in
            switch result {
            case .success(let info): self?.status?.autoPause = info
            case .failure(let e): self?.lastError = e.message
            }
        }
    }

    // MARK: Recording

    func toggleRecording() {
        if status?.recording != nil {
            Engine.send(["cmd": "record_stop"], as: RecordingInfo.self) { [weak self] result in
                switch result {
                case .success(let info): NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: info.path)])
                case .failure(let e): self?.lastError = e.message
                }
                self?.refresh(full: false)
            }
        } else {
            let formatter = DateFormatter()
            formatter.dateFormat = "yyyy-MM-dd 'at' HH.mm.ss"
            let folder = FileManager.default.urls(for: .desktopDirectory, in: .userDomainMask).first
                ?? FileManager.default.homeDirectoryForCurrentUser
            let url = folder.appendingPathComponent("Mixbar Recording \(formatter.string(from: Date())).wav")
            Engine.send(["cmd": "record_start", "path": url.path], as: RecordingInfo.self) { [weak self] result in
                if case .failure(let e) = result { self?.lastError = e.message }
                self?.refresh(full: false)
            }
        }
    }

    // MARK: App settings

    func setLaunchAtLogin(_ enabled: Bool) {
        do {
            if enabled { try SMAppService.mainApp.register() } else { try SMAppService.mainApp.unregister() }
        } catch {
            lastError = "Launch at login: \(error.localizedDescription)"
        }
        launchAtLogin = SMAppService.mainApp.status == .enabled
    }

    /// Symlinks the bundled `mixbar` CLI into the first writable bin directory on PATH.
    func installCommandLineTool() {
        let cli = Bundle.main.bundleURL.appendingPathComponent("Contents/Helpers/mixbar")
        guard FileManager.default.isExecutableFile(atPath: cli.path) else {
            cliInstallMessage = "The CLI is missing from the app bundle."
            return
        }
        let home = FileManager.default.homeDirectoryForCurrentUser.path
        let candidates = ["/opt/homebrew/bin", "/usr/local/bin", "\(home)/.local/bin"]
        for dir in candidates where FileManager.default.isWritableFile(atPath: dir) {
            let link = "\(dir)/mixbar"
            try? FileManager.default.removeItem(atPath: link)
            do {
                try FileManager.default.createSymbolicLink(atPath: link, withDestinationPath: cli.path)
                cliInstallMessage = "Installed \(link)"
                return
            } catch {
                continue
            }
        }
        cliInstallMessage = "No writable bin folder. Run: sudo ln -sf '\(cli.path)' /usr/local/bin/mixbar"
    }
}
