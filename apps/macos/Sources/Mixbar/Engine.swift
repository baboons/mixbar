import CMixbar
import Foundation

/// Thin wrapper over the Rust engine's C ABI. All calls are thread-safe; requests are funnelled
/// through one serial queue so they apply in the order the UI made them.
enum Engine {
    private static let queue = DispatchQueue(label: "mixbar.engine", qos: .userInitiated)

    /// Starts the engine. Returns an error message if it could not start.
    static func start() -> String? {
        guard let error = mixbar_start() else { return nil }
        defer { mixbar_free_string(error) }
        return String(cString: error)
    }

    static func stop() {
        mixbar_stop()
    }

    static var version: String {
        String(cString: mixbar_version())
    }

    private static func requestSync(_ json: Data) -> Data {
        let text = String(decoding: json, as: UTF8.self)
        guard let reply = text.withCString({ mixbar_request($0) }) else {
            return Data(#"{"ok":false,"error":"no reply"}"#.utf8)
        }
        defer { mixbar_free_string(reply) }
        return Data(String(cString: reply).utf8)
    }

    /// Sends a request; `completion` runs on the main actor with the decoded reply.
    static func send<T: Decodable & Sendable>(
        _ request: [String: Any],
        as type: T.Type,
        completion: (@MainActor @Sendable (Result<T, EngineError>) -> Void)? = nil
    ) {
        guard let json = try? JSONSerialization.data(withJSONObject: request) else { return }
        queue.async {
            let reply = requestSync(json)
            guard let completion else { return }
            let result = decode(reply, as: T.self)
            Task { @MainActor in completion(result) }
        }
    }

    static func call<T: Decodable & Sendable>(_ request: [String: Any], as type: T.Type) async -> Result<T, EngineError> {
        await withCheckedContinuation { continuation in
            send(request, as: type) { continuation.resume(returning: $0) }
        }
    }

    private static func decode<T: Decodable>(_ data: Data, as type: T.Type) -> Result<T, EngineError> {
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        do {
            let envelope = try decoder.decode(Envelope<T>.self, from: data)
            if envelope.ok, let value = envelope.data {
                return .success(value)
            }
            return .failure(EngineError(message: envelope.error ?? "Unknown error"))
        } catch {
            return .failure(EngineError(message: "Could not read the engine's reply: \(error)"))
        }
    }
}

struct EngineError: Error, Sendable {
    let message: String
}

struct Envelope<T: Decodable>: Decodable {
    let ok: Bool
    let data: T?
    let error: String?
}

/// For requests whose reply we ignore.
struct Empty: Decodable, Sendable {
    init(from decoder: Decoder) throws {}
}

// MARK: - Protocol models (crates/mixbar-core/src/protocol.rs)

struct AppInfo: Decodable, Identifiable, Hashable, Sendable {
    var key: String
    var name: String
    var bundleId: String?
    var path: String?
    var pids: [Int32]
    var running: Bool
    var audio: Bool
    var playing: Bool
    /// Seconds since the app last played: 0 while playing, nil if not since Mixbar started.
    var lastPlayedSecs: Int?
    var volume: Int
    var muted: Bool
    var pan: Int
    var routed: Bool
    var level: Float
    var system: Bool
    var error: String?

    var id: String { key }
    var isCustomized: Bool { volume != 100 || muted || pan != 0 }
}

struct DeviceInfo: Decodable, Identifiable, Hashable, Sendable {
    var id: UInt32
    var uid: String
    var name: String
    var transport: String
    var isDefault: Bool
    var volume: Int?
    var muted: Bool?
    var outputChannels: Int

    enum CodingKeys: String, CodingKey {
        case id, uid, name, transport, volume, muted, outputChannels
        case isDefault = "default"
    }

    var symbol: String {
        if name.contains("AirPods Max") { return "airpodsmax" }
        if name.contains("AirPods Pro") { return "airpodspro" }
        if name.contains("AirPods") { return "airpods" }
        switch transport {
        case "bluetooth": return "headphones"
        case "airplay": return "airplayaudio"
        case "hdmi", "displayport": return "display"
        case "built-in": return "speaker.wave.2.fill"
        default: return "hifispeaker.fill"
        }
    }
}

struct AutoPauseInfo: Decodable, Hashable, Sendable {
    var enabled: Bool
    var player: String?
    var playerName: String?
    var playerRunning: Bool
    var pauseDelayMs: Int
    var maxUnpauseDelayMs: Int
    var pausedByUs: Bool
    var otherAudio: Bool
    var lastError: String?
}

struct PlayerInfo: Decodable, Identifiable, Hashable, Sendable {
    var bundleId: String
    var name: String
    var installed: Bool
    var running: Bool
    var id: String { bundleId }
}

struct RecordingInfo: Decodable, Hashable, Sendable {
    var path: String
    var app: String?
    var seconds: Double
    var sampleRate: Double
    var droppedFrames: Int
    var level: Float
}

struct Status: Decodable, Sendable {
    var version: String
    var output: DeviceInfo?
    var apps: [AppInfo]
    var autoPause: AutoPauseInfo
    var recording: RecordingInfo?
    /// "granted", "denied" or "unknown".
    var audioCapture: String
}
