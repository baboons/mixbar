import AppKit
import Observation
import SwiftUI

/// The menu bar item and its window.
///
/// Hand-rolled rather than SwiftUI's MenuBarExtra: that window resizes around its bottom edge,
/// so the menu drifts away from the menu bar whenever its height changes (expanding "Other
/// Apps", an app starting to play). Here the window is sized from the top, always.
@MainActor
final class StatusMenu: NSObject {
    private let item = NSStatusBar.system.statusItem(withLength: NSStatusItem.squareLength)
    private let panel: MenuPanel
    private let model: MixbarModel
    private var monitors: [Any] = []

    init(model: MixbarModel) {
        self.model = model
        panel = MenuPanel(content: MenuView().environment(model))
        super.init()
        if let button = item.button {
            button.target = self
            button.action = #selector(toggle)
            button.sendAction(on: [.leftMouseDown, .rightMouseDown])
            button.setAccessibilityLabel("Mixbar")
        }
        trackIcon()
    }

    /// Keeps the menu bar icon in step with the model (recording, auto-paused, normal).
    private func trackIcon() {
        let symbol = withObservationTracking {
            model.menuBarSymbol
        } onChange: { [weak self] in
            Task { @MainActor in self?.trackIcon() }
        }
        item.button?.image = NSImage(systemSymbolName: symbol, accessibilityDescription: "Mixbar")
    }

    @objc private func toggle() {
        if panel.isVisible { close() } else { open() }
    }

    private func open() {
        guard let button = item.button, let buttonWindow = button.window else { return }
        model.menuDidOpen()
        let anchor = buttonWindow.convertToScreen(button.convert(button.bounds, to: nil))
        panel.show(below: anchor, on: buttonWindow.screen)
        button.highlight(true)
        // Close like a menu: on any click outside, or Escape.
        if let m = NSEvent.addGlobalMonitorForEvents(matching: [.leftMouseDown, .rightMouseDown], handler: { [weak self] _ in
            MainActor.assumeIsolated { self?.close() }
        }) {
            monitors.append(m)
        }
        if let m = NSEvent.addLocalMonitorForEvents(matching: .keyDown, handler: { [weak self] event in
            guard event.keyCode == 53 else { return event } // Escape
            MainActor.assumeIsolated { self?.close() }
            return nil
        }) {
            monitors.append(m)
        }
    }

    private func close() {
        panel.orderOut(nil)
        item.button?.highlight(false)
        monitors.forEach(NSEvent.removeMonitor)
        monitors = []
    }
}

/// A borderless, menu-like panel whose top edge stays put while its content changes height.
final class MenuPanel: NSPanel {
    static let cornerRadius: CGFloat = 10
    /// Where the top edge goes; set while the panel is open.
    private var top: CGFloat?
    private var left: CGFloat = 0
    private var screenFrame: NSRect?

    init<Content: View>(content: Content) {
        super.init(contentRect: NSRect(x: 0, y: 0, width: 320, height: 400),
                   styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
        isFloatingPanel = true
        level = .statusBar
        backgroundColor = .clear
        isOpaque = false
        hasShadow = true
        hidesOnDeactivate = false
        isReleasedWhenClosed = false
        animationBehavior = .none
        collectionBehavior = [.moveToActiveSpace, .fullScreenAuxiliary, .transient, .ignoresCycle]

        let background = NSVisualEffectView()
        background.material = .menu
        background.blendingMode = .behindWindow
        background.state = .active
        background.maskImage = Self.roundedMask(radius: Self.cornerRadius)

        // SwiftUI sizes the window to the menu's ideal size (the hosting view's constraints);
        // setFrame below decides where it goes.
        let root = content
            .fixedSize()
            .overlay(RoundedRectangle(cornerRadius: Self.cornerRadius).strokeBorder(Color.primary.opacity(0.12), lineWidth: 1))
        let hosting = NSHostingView(rootView: root)
        hosting.translatesAutoresizingMaskIntoConstraints = false
        background.addSubview(hosting)
        NSLayoutConstraint.activate([
            hosting.topAnchor.constraint(equalTo: background.topAnchor),
            hosting.bottomAnchor.constraint(equalTo: background.bottomAnchor),
            hosting.leadingAnchor.constraint(equalTo: background.leadingAnchor),
            hosting.trailingAnchor.constraint(equalTo: background.trailingAnchor),
        ])
        contentView = background
    }

    override var canBecomeKey: Bool { true }
    override var canBecomeMain: Bool { false }

    /// Opens the panel under `anchor` (screen coordinates), kept inside `screen` if given.
    func show(below anchor: NSRect, on screen: NSScreen?) {
        top = anchor.minY - 5
        left = anchor.minX
        screenFrame = screen?.visibleFrame
        contentView?.layoutSubtreeIfNeeded()
        setFrame(frame, display: false)
        orderFrontRegardless()
        makeKey()
    }

    // Every resize, whoever asks for it (AppKit fitting the window to SwiftUI's size included),
    // keeps the top edge under the menu bar instead of AppKit's default, the bottom edge.
    override func setFrame(_ frameRect: NSRect, display flag: Bool) {
        super.setFrame(anchored(frameRect), display: flag)
        invalidateShadow()
    }

    override func setFrame(_ frameRect: NSRect, display displayFlag: Bool, animate animateFlag: Bool) {
        super.setFrame(anchored(frameRect), display: displayFlag, animate: animateFlag)
    }

    private func anchored(_ rect: NSRect) -> NSRect {
        guard let top else { return rect }
        var r = rect
        r.origin.y = top - r.height
        r.origin.x = left
        if let screen = screenFrame {
            r.origin.x = min(max(left, screen.minX + 6), screen.maxX - r.width - 6)
        }
        return r
    }

    private static func roundedMask(radius: CGFloat) -> NSImage {
        let edge = radius * 2 + 1
        let image = NSImage(size: NSSize(width: edge, height: edge), flipped: false) { rect in
            NSColor.black.setFill()
            NSBezierPath(roundedRect: rect, xRadius: radius, yRadius: radius).fill()
            return true
        }
        image.capInsets = NSEdgeInsets(top: radius, left: radius, bottom: radius, right: radius)
        image.resizingMode = .stretch
        return image
    }
}

/// `Mixbar --demo --panel-test`: opens the menu (at 1% opacity, so it's not noticeable),
/// collapses and expands "Other Apps", and prints where the top edge was each time. SwiftUI
/// doesn't lay out windows that aren't on screen, so it has to be on screen.
@MainActor
enum PanelTest {
    static func run(model: MixbarModel) {
        model.showOtherApps = false
        let panel = MenuPanel(content: MenuView().environment(model))
        let screen = NSScreen.main?.visibleFrame ?? .zero
        panel.alphaValue = 0.01
        panel.show(below: NSRect(x: screen.midX, y: screen.maxY, width: 24, height: 22), on: NSScreen.main)
        let steps: [(String, Bool)] = [("collapsed", false), ("expanded", true), ("collapsed", false), ("expanded", true), ("collapsed", false)]
        var tops: [CGFloat] = []
        var heights: [CGFloat] = []
        func step(_ i: Int) {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.4) {
                MainActor.assumeIsolated {
                    let f = panel.frame
                    print("\(steps[i].0): top \(f.maxY), height \(f.height)")
                    tops.append(f.maxY)
                    heights.append(f.height)
                    if i + 1 < steps.count {
                        model.showOtherApps = steps[i + 1].1
                        step(i + 1)
                    } else {
                        // The height must actually change, or the test proves nothing.
                        let ok = Set(tops).count == 1 && Set(heights).count == 2
                        print(ok ? "PASS: top edge never moved" : "FAIL: top edge moved, or height never changed")
                        exit(ok ? 0 : 1)
                    }
                }
            }
        }
        step(0)
    }
}
