<p align="center">
  <img src="docs/icon.png" width="128" alt="">
</p>

<h1 align="center">Mixbar</h1>

<p align="center">
  A volume mixer for your Mac's menu bar.<br>
  Turn each app up or down, pause your music when something else plays, and record what you hear.
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/menu-dark.png">
    <img src="docs/menu-light.png" width="384" alt="Mixbar's menu: system volume, output devices, a volume slider for each app, auto-pause and recording">
  </picture>
</p>

## What it does

- **Volume per app.** Set any app from silent to 200%, mute it, or shift its sound left or right.
- **Auto-pause.** Your music pauses while a video or call plays, and picks up again when it's quiet.
- **Recording.** Save everything you hear, or just one app, as a WAV file.
- **Output.** Switch between speakers and headphones and set the volume in the same place.
- **Your way.** Use the menu bar, the `mixbar` command or Raycast.

There's no audio driver to install. Mixbar uses the audio taps built into macOS, and it leaves
apps you haven't changed alone.

## Install

You need macOS 14.2 or later, [Rust](https://rustup.rs) and the Xcode Command Line Tools.

```sh
make install
```

This builds Mixbar, puts it in Applications, adds the `mixbar` command and opens the app. The
first time an app plays sound, macOS asks whether Mixbar may capture audio. Allow it, because
that's how Mixbar can tell which apps are playing and change their volume.

## Command line

```sh
mixbar                          # what's playing, and how loud
mixbar volume spotify 40        # 0–200, or +10 / -10
mixbar mute slack               # also unmute and toggle
mixbar output airpods           # switch output
mixbar autopause on --player spotify
mixbar record ~/Desktop/call.wav
```

`mixbar --help` lists the rest. Add `--json` to any command when scripting.

## Raycast

```sh
make raycast
```

Once Mixbar's commands appear in Raycast, press Ctrl-C. The commands stay installed. They are
App Volumes, Switch Output Device, Set App Volume, Toggle Mute for Frontmost App, Toggle
Auto-Pause and Toggle Recording.

## More

[How it works](docs/how-it-works.md) covers the architecture, the protocol, development and
known limitations.
