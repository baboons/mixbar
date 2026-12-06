import { Color, getPreferenceValues, Icon, Image } from "@raycast/api";
import { execFile } from "node:child_process";
import { createConnection } from "node:net";
import { homedir } from "node:os";
import { join } from "node:path";

/** Bundle id of the menu bar app, launched on demand when the engine isn't running. */
const APP_BUNDLE_ID = "com.baboons.mixbar";

// Mirrors crates/mixbar-core/src/protocol.rs.

export interface AppInfo {
  key: string;
  name: string;
  bundle_id: string | null;
  path: string | null;
  pids: number[];
  running: boolean;
  audio: boolean;
  playing: boolean;
  /** Seconds since the app last played: 0 while playing, null if not since Mixbar started. */
  last_played_secs?: number | null;
  volume: number;
  muted: boolean;
  pan: number;
  routed: boolean;
  level: number;
  system: boolean;
  error: string | null;
}

export interface DeviceInfo {
  id: number;
  uid: string;
  name: string;
  transport: string;
  default: boolean;
  volume: number | null;
  muted: boolean | null;
  output_channels: number;
}

export interface AutoPauseInfo {
  enabled: boolean;
  player: string | null;
  player_name: string | null;
  player_running: boolean;
  pause_delay_ms: number;
  max_unpause_delay_ms: number;
  paused_by_us: boolean;
  other_audio: boolean;
  last_error: string | null;
}

export interface RecordingInfo {
  path: string;
  app: string | null;
  seconds: number;
  sample_rate: number;
  dropped_frames: number;
  level: number;
}

export interface Status {
  version: string;
  output: DeviceInfo | null;
  apps: AppInfo[];
  auto_pause: AutoPauseInfo;
  recording: RecordingInfo | null;
}

export type Request =
  | { cmd: "status" }
  | { cmd: "apps"; all?: boolean }
  | { cmd: "get_app"; app: string }
  | { cmd: "set_volume"; app: string; volume: number }
  | { cmd: "adjust_volume"; app: string; delta: number }
  | { cmd: "set_mute"; app: string; muted?: boolean }
  | { cmd: "set_pan"; app: string; pan: number }
  | { cmd: "reset"; app?: string }
  | { cmd: "devices" }
  | { cmd: "set_output"; device: string }
  | { cmd: "set_system_volume"; volume: number }
  | { cmd: "adjust_system_volume"; delta: number }
  | { cmd: "set_system_mute"; muted?: boolean }
  | { cmd: "auto_pause"; enabled?: boolean; player?: string }
  | { cmd: "record_start"; path: string; app?: string }
  | { cmd: "record_stop" };

export class MixbarError extends Error {}

function socketPath(): string {
  const { socketPath } = getPreferenceValues<Preferences>();
  return socketPath?.trim() || join(homedir(), "Library/Application Support/Mixbar/mixbar.sock");
}

function isNotRunning(error: unknown): boolean {
  const code = (error as NodeJS.ErrnoException)?.code;
  return code === "ENOENT" || code === "ECONNREFUSED";
}

/** One request/response over the engine's Unix socket (newline-delimited JSON). */
function send<T>(path: string, request: Request, timeoutMs = 8000): Promise<T> {
  return new Promise((resolve, reject) => {
    const socket = createConnection(path);
    let buffer = "";
    const timer = setTimeout(() => {
      socket.destroy();
      reject(new MixbarError("Mixbar didn't answer in time"));
    }, timeoutMs);
    socket.setEncoding("utf8");
    socket.on("connect", () => socket.write(JSON.stringify(request) + "\n"));
    socket.on("data", (chunk: string) => {
      buffer += chunk;
      const end = buffer.indexOf("\n");
      if (end < 0) return;
      clearTimeout(timer);
      socket.end();
      try {
        const reply = JSON.parse(buffer.slice(0, end)) as { ok: boolean; data?: T; error?: string };
        if (reply.ok) resolve(reply.data as T);
        else reject(new MixbarError(reply.error ?? "Unknown error"));
      } catch (error) {
        reject(error);
      }
    });
    socket.on("error", (error) => {
      clearTimeout(timer);
      reject(error);
    });
  });
}

function launchApp(): Promise<void> {
  return new Promise((resolve) => execFile("/usr/bin/open", ["-g", "-b", APP_BUNDLE_ID], () => resolve()));
}

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

/** Sends a request to Mixbar, launching the menu bar app first if it isn't running. */
export async function mixbar<T>(request: Request): Promise<T> {
  const path = socketPath();
  try {
    return await send<T>(path, request);
  } catch (error) {
    if (!isNotRunning(error)) throw error;
  }
  await launchApp();
  for (let attempt = 0; attempt < 40; attempt++) {
    await sleep(200);
    try {
      return await send<T>(path, request);
    } catch (error) {
      if (!isNotRunning(error)) throw error;
    }
  }
  throw new MixbarError("Mixbar isn't running. Open Mixbar.app, or run `mixbar daemon` in a terminal.");
}

// Presentation helpers shared by the commands.

export function volumeText(app: Pick<AppInfo, "muted" | "volume">): string {
  return app.muted ? "Muted" : `${app.volume}%`;
}

export function appIcon(app: AppInfo): Image.ImageLike {
  return app.path ? { fileIcon: app.path } : Icon.Terminal;
}

export function volumeColor(app: AppInfo): Color {
  if (app.muted) return Color.Red;
  if (app.volume === 100) return Color.SecondaryText;
  return app.volume > 100 ? Color.Purple : Color.Orange;
}

export function panText(pan: number): string | null {
  if (pan === 0) return null;
  return pan < 0 ? `L${-pan}` : `R${pan}`;
}

export function deviceIcon(device: DeviceInfo): Icon {
  switch (device.transport) {
    case "bluetooth":
      return Icon.Headphones;
    case "hdmi":
    case "displayport":
      return Icon.Monitor;
    case "airplay":
      return Icon.Livestream;
    case "built-in":
      return Icon.Desktop;
    default:
      return Icon.Speaker;
  }
}

export function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

/** "Just now", "12 min ago", "3 h ago"... */
export function playedAgo(secs: number): string {
  if (secs < 60) return "Just now";
  if (secs < 3600) return `${Math.floor(secs / 60)} min ago`;
  if (secs < 86400) return `${Math.floor(secs / 3600)} h ago`;
  return `${Math.floor(secs / 86400)} d ago`;
}
