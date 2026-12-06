import AppKit
import SwiftUI

@main
struct MixbarApp: App {
    @NSApplicationDelegateAdaptor(AppDelegate.self) private var appDelegate

    var body: some Scene {
        // The menu bar item and its window are AppKit (see StatusMenu); SwiftUI wants a scene.
        Settings { EmptyView() }
    }
}

@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate {
    private var statusMenu: StatusMenu?

    func applicationDidFinishLaunching(_ notification: Notification) {
        // Menu bar only, even when run outside the bundle (LSUIElement covers the bundled app).
        NSApp.setActivationPolicy(.accessory)

        // One Mixbar at a time: a second copy (say, build/ next to /Applications) would only show
        // an error, because the first already runs the engine.
        if let id = Bundle.main.bundleIdentifier,
           NSRunningApplication.runningApplications(withBundleIdentifier: id).contains(where: { $0 != .current }) {
            exit(0)
        }

        let args = CommandLine.arguments
        if args.contains("--demo") {
            MixbarModel.shared.startDemo()
        } else {
            MixbarModel.shared.start()
        }

        // Screenshots: `Mixbar --demo --snapshot menu.png [--appearance dark|light]` renders the
        // menu offscreen and exits. Without --demo, use MIXBAR_HOME=<tmp dir> so it doesn't clash
        // with a running Mixbar.
        if let i = args.firstIndex(of: "--snapshot"), i + 1 < args.count {
            let path = args[i + 1]
            let appearance = args.firstIndex(of: "--appearance").flatMap { $0 + 1 < args.count ? args[$0 + 1] : nil }
            DispatchQueue.main.asyncAfter(deadline: .now() + 2) {
                Self.snapshot(to: URL(fileURLWithPath: path), appearance: appearance)
                exit(0)
            }
            return
        }
        if args.contains("--panel-test") {
            PanelTest.run(model: MixbarModel.shared)
            return
        }
        statusMenu = StatusMenu(model: MixbarModel.shared)
    }

    private static func snapshot(to url: URL, appearance: String?) {
        let corner = RoundedRectangle(cornerRadius: 12, style: .continuous)
        let view = MenuView()
            .environment(MixbarModel.shared)
            .background(Color(nsColor: .windowBackgroundColor))
            .clipShape(corner)
            .overlay(corner.strokeBorder(Color.primary.opacity(0.12), lineWidth: 1))
            .shadow(color: .black.opacity(0.3), radius: 16, y: 8)
            .padding(32)
        let host = NSHostingView(rootView: view)
        switch appearance {
        case "dark": host.appearance = NSAppearance(named: .darkAqua)
        case "light": host.appearance = NSAppearance(named: .aqua)
        default: break
        }
        let window = NSWindow(contentRect: .zero, styleMask: .borderless, backing: .buffered, defer: false)
        window.isOpaque = false
        window.backgroundColor = .clear
        window.contentView = host
        window.setContentSize(host.fittingSize)
        window.setFrameOrigin(NSPoint(x: -10_000, y: -10_000))
        window.orderFrontRegardless()
        host.layoutSubtreeIfNeeded()
        guard let rep = host.bitmapImageRepForCachingDisplay(in: host.bounds) else { return }
        host.cacheDisplay(in: host.bounds, to: rep)
        try? rep.representation(using: .png, properties: [:])?.write(to: url)
    }

    func applicationWillTerminate(_ notification: Notification) {
        // Removes every tap so apps instantly play normally again, and resumes a paused player.
        Engine.stop()
    }
}
