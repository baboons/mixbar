# How Mixbar works

Mixbar does the job of [Background Music](https://github.com/kyleneideck/BackgroundMusic) in a
different way. Background Music installs a virtual audio driver and plays *all* audio through it.
Mixbar uses Core Audio **process taps** (macOS 14.2+) and only touches the apps you change.

## Pieces

```
mixbar CLI ─┐                     ┌─ Mixbar.app (SwiftUI menu bar) ─────────────┐
Raycast ────┼─ Unix socket ──────►│  Rust engine, linked in as a static library │
scripts ────┘  (JSON lines)       └─────────────────────────────────────────────┘
```

| Folder | What's in it |
|---|---|
| `crates/mixbar-core` | The engine: Core Audio, taps, DSP, app grouping, auto-pause, recording, protocol |
| `crates/mixbar-cli` | The `mixbar` command, and `mixbar daemon` to run the engine without the app |
| `crates/mixbar-ffi` | The C interface the Swift app links |
| `apps/macos` | The SwiftUI menu bar app |
| `raycast` | The Raycast extension |

## Changing an app's volume

For each app you've changed, the engine sets up a route:

```
app ──► process tap (mutes the app) ──► private aggregate device ──► gain, balance, soft clip ──► speakers
```

1. **Grouping.** Helper processes are grouped under the app you recognise. Chrome's renderers
   belong to Chrome, and Safari's WebKit service belongs to Safari. Settings are stored by bundle
   ID, so they survive relaunches.
2. **Tapping.** The tap is created as soon as the app connects to the audio system, before it
   plays anything, so it never starts at full volume.
3. **Playback.** When the app starts playing, Mixbar plays its audio at the new volume on the
   device the app chose. 50% is about −12 dB. Above 100%, it rounds off peaks instead of clipping them harshly.
4. **Idle.** Three seconds after the app goes quiet, Mixbar stops its playback, so it never keeps
   your Mac awake.
5. **Cleanup.** Taps belong to Mixbar's process. Resetting an app, quitting Mixbar or a crash
   removes them, and the app plays normally again.

**What's playing.** Many apps keep an audio stream open while silent, games and call apps
especially, so an open stream doesn't mean anything is playing. Mixbar listens to each app that
has one open, through a listen-only tap that doesn't change what you hear. The app counts as
playing if it made a sound in the last 3 seconds. Apps you've adjusted are measured by their
route, before the volume change, so a muted app still shows as playing.

**Auto-pause.** Mixbar listens to every app except your music player and muted apps. If other
audio plays for 1.5 s, it pauses the player. Once it's quiet, Mixbar waits about a tenth of the
time the other audio played (0.35 s to 3.5 s) and then resumes. These timings are Background
Music's. The player is controlled through AppleScript, so macOS asks once for Automation access.

**Permission.** Without the audio capture permission, taps only return silence. A tap would then
silence the app it taps, so Mixbar doesn't create taps while the permission is denied and shows
how to turn it on instead.

## Protocol

The CLI, Raycast and your own scripts send one JSON object per line to
`~/Library/Application Support/Mixbar/mixbar.sock`:

```
→ {"cmd":"set_volume","app":"Spotify","volume":40}
← {"ok":true,"data":{"name":"Spotify","volume":40,"muted":false,"playing":true,...}}
```

`mixbar raw '<json>'` sends one by hand. All commands and types are in
[`protocol.rs`](../crates/mixbar-core/src/protocol.rs). Settings are saved in `settings.json` in
the same folder. The app logs to `~/Library/Logs/Mixbar.log`.

## Development

```sh
make test          # Rust tests + Raycast type-check and lint
make app           # build/Mixbar.app
make screenshots   # re-render the README images from demo data
make icon          # re-render the icon
```

To run a second engine with its own settings, next to the installed app:

```sh
MIXBAR_HOME=/tmp/mixbar-dev cargo run -p mixbar-cli -- daemon --verbose
MIXBAR_SOCKET=/tmp/mixbar-dev/mixbar.sock cargo run -p mixbar-cli -- apps
```

Builds are signed ad hoc, so macOS asks for the audio permission again after every rebuild. To
avoid that, set `SIGN_IDENTITY="Apple Development: …"` when you run `make`.

## Limitations

- Mixbar plays changed apps itself, which adds about 10 ms of latency. Apps at 100% are untouched.
- Recordings capture apps at their original volume and leave muted apps out.
- If an app plays to several devices at once, its changed audio goes to the default device.
- Auto-pause supports Spotify, Music, VLC, Swinsian and VOX.
