import AppKit
import SwiftUI

/// The menu bar window, styled after macOS's own Sound and Control Center menus.
struct MenuView: View {
    @Environment(MixbarModel.self) private var model

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if let error = model.startupError {
                StartupErrorView(message: error)
            } else {
                Header()
                if model.status?.audioCapture == "denied" {
                    PermissionBanner()
                }
                SystemVolume()
                    .padding(.horizontal, 14)
                    .padding(.bottom, 4)
                MenuDivider()
                OutputSection()
                MenuDivider()
                AppsSection()
                MenuDivider()
                ControlsSection()
                MessagesFooter()
            }
        }
        .padding(.top, 10)
        .padding(.bottom, 6)
        .frame(width: 320)
    }
}

// MARK: - Building blocks

private struct MenuDivider: View {
    var body: some View {
        Divider().padding(.horizontal, 14).padding(.vertical, 6)
    }
}

private struct SectionHeader<Trailing: View>: View {
    let title: String
    @ViewBuilder var trailing: Trailing

    var body: some View {
        HStack {
            Text(title)
                .font(.system(size: 12, weight: .semibold))
                .foregroundStyle(.secondary)
            Spacer()
            trailing
        }
        .padding(.horizontal, 14)
        .padding(.bottom, 3)
    }
}

extension SectionHeader where Trailing == EmptyView {
    init(_ title: String) {
        self.init(title: title) { EmptyView() }
    }
}

/// A full-width row with the rounded hover highlight native menus use.
private struct MenuRow: ViewModifier {
    @ViewState private var hovering = false

    func body(content: Content) -> some View {
        content
            .padding(.horizontal, 6)
            .padding(.vertical, 3)
            .background(
                RoundedRectangle(cornerRadius: 6, style: .continuous)
                    .fill(hovering ? Color.primary.opacity(0.08) : .clear)
            )
            .contentShape(Rectangle())
            .onHover { hovering = $0 }
            .padding(.horizontal, 8)
    }
}

extension View {
    fileprivate func menuRow() -> some View { modifier(MenuRow()) }
}

/// Control Center's round icon: tinted with a white glyph when on, grey when off.
private struct RoundIcon: View {
    let symbol: String
    var isOn: Bool
    var tint: Color = .accentColor

    var body: some View {
        Image(systemName: symbol)
            .font(.system(size: 12, weight: .medium))
            .foregroundStyle(isOn ? Color.white : Color.primary.opacity(0.85))
            .frame(width: 26, height: 26)
            .background(Circle().fill(isOn ? tint : Color.primary.opacity(0.1)))
    }
}

/// The thick Control Center volume slider, with the speaker glyph inside the fill.
private struct CapsuleSlider: View {
    let fraction: Double
    let symbol: String
    var dimmed = false
    let onSymbolTap: () -> Void
    let onChange: (Double) -> Void
    let onEnd: () -> Void

    private let height: CGFloat = 24

    var body: some View {
        GeometryReader { geo in
            let travel = max(geo.size.width - height, 1)
            ZStack(alignment: .leading) {
                Capsule()
                    .fill(Color.primary.opacity(0.1))
                    .overlay(Capsule().strokeBorder(Color.primary.opacity(0.06), lineWidth: 0.5))
                Capsule()
                    .fill(Color.white.opacity(dimmed ? 0.6 : 1))
                    .frame(width: height + travel * min(max(fraction, 0), 1))
                    .shadow(color: .black.opacity(0.22), radius: 1.5, y: 0.5)
            }
            .contentShape(Capsule())
            .gesture(
                DragGesture(minimumDistance: 0)
                    .onChanged { onChange(min(max(($0.location.x - height / 2) / travel, 0), 1)) }
                    .onEnded { _ in onEnd() }
            )
            .overlay(alignment: .leading) {
                Button(action: onSymbolTap) {
                    Image(systemName: symbol)
                        .font(.system(size: 11, weight: .semibold))
                        .foregroundStyle(Color.black.opacity(0.55))
                        .frame(width: height, height: height)
                        .contentShape(Circle())
                }
                .buttonStyle(.plain)
            }
        }
        .frame(height: height)
    }
}

/// A slim 0–200% slider. 100% (untouched) is marked and snaps; the boost range turns orange.
private struct VolumeSlider: View {
    let value: Double
    let muted: Bool
    let onChange: (Double) -> Void
    let onEnd: () -> Void

    private let knob: CGFloat = 14
    private let track: CGFloat = 4

    var body: some View {
        GeometryReader { geo in
            let travel = max(geo.size.width - knob, 1)
            let x = knob / 2 + travel * value / 200
            let mid = knob / 2 + travel / 2
            let fill = muted ? Color.secondary.opacity(0.5) : Color.accentColor
            ZStack(alignment: .leading) {
                Capsule().fill(Color.primary.opacity(0.12)).frame(height: track)
                Capsule().fill(fill).frame(width: max(min(x, mid), track), height: track)
                if value > 100 {
                    Capsule()
                        .fill(muted ? fill : Color.orange)
                        .frame(width: x - mid + track, height: track)
                        .offset(x: mid - track / 2)
                }
                RoundedRectangle(cornerRadius: 1)
                    .fill(Color.primary.opacity(0.3))
                    .frame(width: 2, height: 8)
                    .offset(x: mid - 1)
                Circle()
                    .fill(Color(white: 0.97))
                    .overlay(Circle().strokeBorder(Color.black.opacity(0.12), lineWidth: 0.5))
                    .shadow(color: .black.opacity(0.3), radius: 1, y: 0.5)
                    .frame(width: knob, height: knob)
                    .offset(x: x - knob / 2)
            }
            .frame(maxHeight: .infinity)
            .contentShape(Rectangle())
            .gesture(
                DragGesture(minimumDistance: 0)
                    .onChanged { g in
                        let v = min(max((g.location.x - knob / 2) / travel * 200, 0), 200)
                        onChange(abs(v - 100) < 4 ? 100 : v)
                    }
                    .onEnded { _ in onEnd() }
            )
        }
        .frame(height: 16)
        .accessibilityElement()
        .accessibilityLabel("Volume")
        .accessibilityValue(muted ? "Muted" : "\(Int(value.rounded())) percent")
        .accessibilityAdjustableAction { direction in
            switch direction {
            case .increment: onChange(min(value + 10, 200)); onEnd()
            case .decrement: onChange(max(value - 10, 0)); onEnd()
            @unknown default: break
            }
        }
    }
}

// MARK: - Header and system volume

private struct Header: View {
    @Environment(MixbarModel.self) private var model

    var body: some View {
        HStack {
            Text("Mixbar")
                .font(.system(size: 13, weight: .bold))
            Spacer()
            Menu {
                Toggle("Launch at Login", isOn: Binding(
                    get: { model.launchAtLogin },
                    set: { model.setLaunchAtLogin($0) }
                ))
                Button("Install Command-Line Tool") { model.installCommandLineTool() }
                Button("Reset All Apps to 100%") { model.resetAll() }
                Button("Show Settings File") {
                    let file = FileManager.default.homeDirectoryForCurrentUser
                        .appendingPathComponent("Library/Application Support/Mixbar/settings.json")
                    NSWorkspace.shared.activateFileViewerSelecting([file])
                }
                Divider()
                Text("Mixbar \(Engine.version)")
                Button("Quit Mixbar") { NSApp.terminate(nil) }
                    .keyboardShortcut("q")
            } label: {
                Image(systemName: "ellipsis.circle")
                    .font(.system(size: 14))
                    .foregroundStyle(.secondary)
            }
            .menuStyle(.borderlessButton)
            .menuIndicator(.hidden)
            .fixedSize()
            .help("Settings")
        }
        .padding(.horizontal, 14)
        .padding(.bottom, 8)
    }
}

private struct SystemVolume: View {
    @Environment(MixbarModel.self) private var model
    @ViewState private var dragging: Double?

    var body: some View {
        if let output = model.status?.output {
            if let volume = output.volume {
                let shown = dragging ?? Double(volume)
                let muted = output.muted == true
                CapsuleSlider(
                    fraction: shown / 100,
                    symbol: symbol(shown, muted: muted),
                    dimmed: muted,
                    onSymbolTap: { model.toggleSystemMute() },
                    onChange: { f in
                        dragging = f * 100
                        let v = Int((f * 100).rounded())
                        if v != volume { model.setSystemVolume(v) }
                    },
                    onEnd: { dragging = nil }
                )
                .help(muted ? "Muted" : "\(Int(shown.rounded()))%")
            } else {
                Text("\(output.name) has a fixed volume")
                    .font(.system(size: 12))
                    .foregroundStyle(.secondary)
            }
        }
    }

    private func symbol(_ volume: Double, muted: Bool) -> String {
        if muted || volume == 0 { return "speaker.slash.fill" }
        if volume < 33 { return "speaker.wave.1.fill" }
        if volume < 66 { return "speaker.wave.2.fill" }
        return "speaker.wave.3.fill"
    }
}

// MARK: - Output devices

private struct OutputSection: View {
    @Environment(MixbarModel.self) private var model

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            SectionHeader("Output")
            if model.devices.isEmpty {
                Text("No output devices")
                    .font(.system(size: 13))
                    .foregroundStyle(.secondary)
                    .padding(.horizontal, 14)
            }
            ForEach(model.devices) { device in
                Button {
                    model.selectOutput(device)
                } label: {
                    HStack(spacing: 10) {
                        RoundIcon(symbol: device.symbol, isOn: device.isDefault)
                        Text(device.name)
                            .font(.system(size: 13))
                            .lineLimit(1)
                        Spacer(minLength: 0)
                    }
                    .menuRow()
                }
                .buttonStyle(.plain)
            }
        }
    }
}

// MARK: - Apps

private struct AppsSection: View {
    @Environment(MixbarModel.self) private var model
    /// The grouping and order shown when the pointer entered the list. Held until it leaves, so
    /// rows never jump or vanish under the cursor when an app starts or stops playing.
    @ViewState private var held: AppsLayout?
    private let rowHeight: CGFloat = 46

    var body: some View {
        let layout = AppsLayout(model.apps, holding: held)
        VStack(alignment: .leading, spacing: 0) {
            SectionHeader("Playing")
            if layout.playing.isEmpty {
                Text("Nothing is playing right now.")
                    .font(.system(size: 12))
                    .foregroundStyle(.secondary)
                    .padding(.horizontal, 14)
                    .padding(.vertical, 6)
            }
            ForEach(layout.playing) { AppRow(app: $0) }

            if !layout.other.isEmpty {
                Button {
                    model.showOtherApps.toggle()
                } label: {
                    HStack(spacing: 6) {
                        Text("Other Apps")
                            .font(.system(size: 12, weight: .semibold))
                            .foregroundStyle(.secondary)
                        Text("\(layout.other.count)")
                            .font(.system(size: 11, weight: .medium).monospacedDigit())
                            .foregroundStyle(.tertiary)
                        Spacer()
                        Image(systemName: "chevron.right")
                            .font(.system(size: 10, weight: .bold))
                            .foregroundStyle(.secondary)
                            .rotationEffect(.degrees(model.showOtherApps ? 90 : 0))
                    }
                    .frame(height: 22)
                    .menuRow()
                }
                .buttonStyle(.plain)
                .padding(.top, 4)
                .help(model.showOtherApps ? "Hide apps that aren't playing" : "Show apps that aren't playing")

                if model.showOtherApps {
                    ScrollView {
                        VStack(spacing: 0) {
                            ForEach(layout.other) { AppRow(app: $0) }
                        }
                    }
                    .scrollIndicators(.automatic)
                    .frame(height: min(CGFloat(layout.other.count) * rowHeight, rowHeight * 5.5))
                }
            }
        }
        .onHover { inside in held = inside ? AppsLayout(model.apps, holding: nil) : nil }
        .onChange(of: model.menuOpens) { held = nil }
    }
}

/// Apps split into "playing now" and the rest, keeping the engine's activity order.
private struct AppsLayout {
    var playing: [AppInfo] = []
    var other: [AppInfo] = []

    init(_ apps: [AppInfo], holding held: AppsLayout?) {
        guard let held else {
            playing = apps.filter(\.playing)
            other = apps.filter { !$0.playing }
            return
        }
        // Same rows in the same places, with fresh values; newcomers go at the end of their group.
        let current = Dictionary(apps.map { ($0.key, $0) }, uniquingKeysWith: { first, _ in first })
        playing = held.playing.compactMap { current[$0.key] }
        other = held.other.compactMap { current[$0.key] }
        let known = Set((held.playing + held.other).map(\.key))
        for app in apps where !known.contains(app.key) {
            if app.playing { playing.append(app) } else { other.append(app) }
        }
    }
}

private struct AppRow: View {
    @Environment(MixbarModel.self) private var model
    let app: AppInfo
    @ViewState private var dragValue: Double?

    private var shown: Double { dragValue ?? Double(app.volume) }

    var body: some View {
        HStack(spacing: 10) {
            AppIcon(path: app.path)
                .frame(width: 28, height: 28)
                .opacity(app.running ? 1 : 0.4)

            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 5) {
                    Text(app.name)
                        .font(.system(size: 13))
                        .lineLimit(1)
                        .layoutPriority(1)
                    if app.playing {
                        Image(systemName: "waveform")
                            .font(.system(size: 10, weight: .bold))
                            .foregroundStyle(.green)
                            .symbolEffect(.variableColor.iterative.dimInactiveLayers, options: .repeating, isActive: true)
                            .help("Playing now")
                    } else if let secs = app.lastPlayedSecs {
                        Text(Self.ago(secs))
                            .font(.system(size: 11))
                            .foregroundStyle(.tertiary)
                            .lineLimit(1)
                            .help("Last played")
                    }
                    if app.pan != 0 {
                        Text(app.pan < 0 ? "L \(-app.pan)" : "R \(app.pan)")
                            .font(.system(size: 9, weight: .semibold).monospacedDigit())
                            .foregroundStyle(.secondary)
                            .padding(.horizontal, 4)
                            .padding(.vertical, 1)
                            .background(Capsule().fill(Color.primary.opacity(0.08)))
                            .help("Balance")
                    }
                    if let error = app.error {
                        Image(systemName: "exclamationmark.triangle.fill")
                            .font(.system(size: 10))
                            .foregroundStyle(.yellow)
                            .help(error)
                    }
                    Spacer(minLength: 4)
                    Text(app.muted ? "Muted" : "\(Int(shown.rounded()))%")
                        .font(.system(size: 11, weight: .medium).monospacedDigit())
                        .foregroundStyle(valueColor)
                }
                VolumeSlider(
                    value: shown,
                    muted: app.muted,
                    onChange: { v in
                        dragValue = v
                        let rounded = Int(v.rounded())
                        if rounded != app.volume { model.setVolume(app, rounded) }
                    },
                    onEnd: { dragValue = nil }
                )
                .opacity(app.muted ? 0.5 : 1)
                .allowsHitTesting(!app.muted)
                .help("100% leaves the app untouched; above that boosts it")
            }

            Button {
                model.toggleMute(app)
            } label: {
                Image(systemName: app.muted ? "speaker.slash.fill" : "speaker.wave.2.fill")
                    .font(.system(size: 11))
                    .foregroundStyle(app.muted ? Color.red : Color.secondary)
                    .frame(width: 22, height: 22)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .help(app.muted ? "Unmute \(app.name)" : "Mute \(app.name)")
        }
        .frame(height: 40)
        .menuRow()
        .contextMenu {
            Button("Reset to 100%") { model.reset(app) }
            Menu("Volume") {
                ForEach([0, 25, 50, 75, 100, 125, 150, 200], id: \.self) { v in
                    Button("\(v)%") { model.setVolume(app, v) }
                }
            }
            Menu("Balance") {
                Button("Left") { model.setPan(app, -100) }
                Button("Slightly Left") { model.setPan(app, -50) }
                Button("Center") { model.setPan(app, 0) }
                Button("Slightly Right") { model.setPan(app, 50) }
                Button("Right") { model.setPan(app, 100) }
            }
        }
    }

    static func ago(_ secs: Int) -> String {
        switch secs {
        case ..<60: "Just now"
        case ..<3600: "\(secs / 60) min ago"
        case ..<86_400: "\(secs / 3600) h ago"
        default: "\(secs / 86_400) d ago"
        }
    }

    private var valueColor: Color {
        if app.muted { return .secondary }
        if shown > 100.5 { return .orange }
        if shown < 99.5 { return .primary }
        return .secondary
    }
}

private struct AppIcon: View {
    let path: String?
    var body: some View {
        Image(nsImage: IconCache.icon(for: path))
            .resizable()
            .interpolation(.high)
    }
}

@MainActor
private enum IconCache {
    static var cache: [String: NSImage] = [:]
    static let generic = NSWorkspace.shared.icon(for: .unixExecutable)

    static func icon(for path: String?) -> NSImage {
        guard let path else { return generic }
        if let cached = cache[path] { return cached }
        let icon = NSWorkspace.shared.icon(forFile: path)
        cache[path] = icon
        return icon
    }
}

// MARK: - Auto-pause and recording

private struct ControlsSection: View {
    @Environment(MixbarModel.self) private var model

    var body: some View {
        let info = model.status?.autoPause
        let recording = model.status?.recording
        VStack(spacing: 0) {
            ToggleRow(
                symbol: info?.pausedByUs == true ? "pause.fill" : "music.note",
                isOn: info?.enabled == true,
                title: "Auto-Pause Music",
                subtitle: autoPauseSubtitle(info),
                action: { model.setAutoPause(enabled: !(info?.enabled ?? false)) }
            ) {
                Menu {
                    ForEach(model.players) { p in
                        Button {
                            model.setPlayer(p.bundleId)
                        } label: {
                            if p.bundleId == info?.player {
                                Label(p.name, systemImage: "checkmark")
                            } else {
                                Text(p.installed ? p.name : "\(p.name) (not installed)")
                            }
                        }
                        .disabled(!p.installed)
                    }
                } label: {
                    Text(info?.playerName ?? "Player")
                        .font(.system(size: 12))
                }
                .menuStyle(.borderlessButton)
                .fixedSize()
                .help("Music player to pause")
            }
            if let error = info?.lastError, info?.enabled == true {
                Text(error)
                    .font(.system(size: 11))
                    .foregroundStyle(.orange)
                    .lineLimit(3)
                    .padding(.horizontal, 50)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            ToggleRow(
                symbol: recording == nil ? "record.circle" : "stop.fill",
                isOn: recording != nil,
                tint: .red,
                title: recording == nil ? "Record System Audio" : "Recording",
                subtitle: recording.map {
                    "\(Duration.seconds($0.seconds).formatted(.time(pattern: .minuteSecond))) · click to stop and save"
                } ?? "Saves a WAV file to your Desktop",
                action: { model.toggleRecording() }
            ) { EmptyView() }
        }
    }

    private func autoPauseSubtitle(_ info: AutoPauseInfo?) -> String {
        guard let info, info.enabled else { return "Pause music for calls and videos" }
        let name = info.playerName ?? "Your player"
        if info.pausedByUs { return "Paused \(name) until it's quiet" }
        if !info.playerRunning { return "\(name) isn't running" }
        return "Pauses \(name) when other apps play"
    }
}

private struct ToggleRow<Trailing: View>: View {
    let symbol: String
    let isOn: Bool
    var tint: Color = .accentColor
    let title: String
    let subtitle: String
    let action: () -> Void
    @ViewBuilder var trailing: Trailing

    var body: some View {
        HStack(spacing: 8) {
            Button(action: action) {
                HStack(spacing: 10) {
                    RoundIcon(symbol: symbol, isOn: isOn, tint: tint)
                    VStack(alignment: .leading, spacing: 1) {
                        Text(title).font(.system(size: 13))
                        Text(subtitle)
                            .font(.system(size: 11))
                            .foregroundStyle(.secondary)
                            .lineLimit(1)
                    }
                    Spacer(minLength: 0)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            trailing
        }
        .menuRow()
    }
}

// MARK: - Messages

private struct MessagesFooter: View {
    @Environment(MixbarModel.self) private var model

    var body: some View {
        if model.lastError != nil || model.cliInstallMessage != nil {
            VStack(alignment: .leading, spacing: 6) {
                if let error = model.lastError {
                    HStack(alignment: .top, spacing: 6) {
                        Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.orange)
                        Text(error).lineLimit(4).textSelection(.enabled)
                        Spacer()
                        Button { model.lastError = nil } label: { Image(systemName: "xmark") }
                            .buttonStyle(.plain)
                            .foregroundStyle(.secondary)
                    }
                }
                if let message = model.cliInstallMessage {
                    Text(message)
                        .foregroundStyle(.secondary)
                        .textSelection(.enabled)
                }
            }
            .font(.system(size: 11))
            .padding(.horizontal, 14)
            .padding(.top, 6)
        }
    }
}

private struct PermissionBanner: View {
    var body: some View {
        HStack(alignment: .top, spacing: 10) {
            Image(systemName: "lock.fill")
                .font(.system(size: 12, weight: .semibold))
                .foregroundStyle(.white)
                .frame(width: 26, height: 26)
                .background(Circle().fill(Color.orange))
            VStack(alignment: .leading, spacing: 4) {
                Text("Mixbar can't hear other apps")
                    .font(.system(size: 13, weight: .semibold))
                Text("Allow it under Screen & System Audio Recording. Until then, apps play untouched.")
                    .font(.system(size: 11))
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                Button("Open Privacy Settings…") {
                    NSWorkspace.shared.open(URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_AudioCapture")!)
                }
                .controlSize(.small)
                .padding(.top, 2)
            }
        }
        .padding(10)
        .background(RoundedRectangle(cornerRadius: 10, style: .continuous).fill(Color.orange.opacity(0.12)))
        .padding(.horizontal, 10)
        .padding(.bottom, 10)
    }
}

private struct StartupErrorView: View {
    let message: String

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Label("Mixbar couldn't start", systemImage: "exclamationmark.triangle.fill")
                .font(.headline)
                .foregroundStyle(.orange)
            Text(message)
                .font(.callout)
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
            Button("Quit Mixbar") { NSApp.terminate(nil) }
        }
        .padding(14)
    }
}
