import SwiftUI

/// Recent SDKs declare `@State` as a macro whose plugin (SwiftUIMacros) ships only with Xcode.
/// Naming the property wrapper through a typealias skips macro lookup, so the app also builds
/// with just the Command Line Tools.
typealias ViewState<Value> = SwiftUI.State<Value>
