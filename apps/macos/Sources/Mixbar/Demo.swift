import Foundation

/// Made-up state for screenshots: `Mixbar --demo --snapshot menu.png`.
/// The engine is never started, so no real app is touched and no real device names show up.
enum Demo {
    static func load() -> (Status?, [DeviceInfo], [PlayerInfo]) {
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        func decode<T: Decodable>(_ json: String, as: T.Type) -> T? {
            do { return try decoder.decode(T.self, from: Data(json.utf8)) } catch {
                FileHandle.standardError.write(Data("demo data: \(error)\n".utf8))
                return nil
            }
        }
        return (decode(status, as: Status.self), decode(devices, as: [DeviceInfo].self) ?? [], decode(players, as: [PlayerInfo].self) ?? [])
    }

    private static func app(_ name: String, _ bundleId: String, _ path: String, playing: Bool = false,
                            playedAgo: Int? = nil, volume: Int = 100, muted: Bool = false, pan: Int = 0) -> String {
        let ago = playing ? "0" : playedAgo.map(String.init) ?? "null"
        return """
        {"key":"\(bundleId)","name":"\(name)","bundle_id":"\(bundleId)","path":"\(path)","pids":[1],
         "running":true,"audio":true,"playing":\(playing),"last_played_secs":\(ago),
         "volume":\(volume),"muted":\(muted),"pan":\(pan),
         "routed":\(volume != 100 || muted || pan != 0),"level":\(playing ? 0.3 : 0),"system":false,"error":null}
        """
    }

    private static let airpods = """
        {"id":1,"uid":"demo-airpods","name":"AirPods Pro","transport":"bluetooth","default":true,"volume":55,"muted":false,"output_channels":2}
        """

    private static let devices = """
        [\(airpods),
         {"id":2,"uid":"demo-display","name":"Studio Display Speakers","transport":"displayport","default":false,"volume":70,"muted":false,"output_channels":2},
         {"id":3,"uid":"demo-builtin","name":"Mac mini Speakers","transport":"built-in","default":false,"volume":40,"muted":false,"output_channels":2}]
        """

    private static let players = """
        [{"bundle_id":"com.apple.Music","name":"Music","installed":true,"running":true},
         {"bundle_id":"com.spotify.client","name":"Spotify","installed":true,"running":false}]
        """

    private static let status = """
        {"version":"0.1.0","output":\(airpods),"apps":[
          \(app("Google Chrome", "com.google.Chrome", "/Applications/Google Chrome.app", playing: true, volume: 60)),
          \(app("Microsoft Teams", "com.microsoft.teams2", "/Applications/Microsoft Teams.app", playing: true, volume: 140)),
          \(app("Music", "com.apple.Music", "/System/Applications/Music.app", playedAgo: 40)),
          \(app("Discord", "com.hnc.Discord", "/Applications/Discord.app", playedAgo: 720, volume: 80, pan: -30)),
          \(app("Slack", "com.tinyspeck.slackmacgap", "/Applications/Slack.app", playedAgo: 3900, muted: true)),
          \(app("Messages", "com.apple.MobileSMS", "/System/Applications/Messages.app"))],
         "auto_pause":{"enabled":true,"player":"com.apple.Music","player_name":"Music","player_running":true,
           "pause_delay_ms":1500,"max_unpause_delay_ms":3500,"paused_by_us":true,"other_audio":true,"last_error":null},
         "recording":null,"audio_capture":"granted"}
        """
}
