import { LaunchProps, showHUD } from "@raycast/api";
import { showFailureToast } from "@raycast/utils";
import { AppInfo, mixbar, Request, volumeText } from "./lib/mixbar";

/** "50", "50%", "+10", "-10", "mute", "unmute", "toggle", "reset" */
function parse(app: string, value: string): Request {
  const v = value.trim().toLowerCase().replace(/%$/, "");
  switch (v) {
    case "mute":
      return { cmd: "set_mute", app, muted: true };
    case "unmute":
      return { cmd: "set_mute", app, muted: false };
    case "toggle":
      return { cmd: "set_mute", app };
    case "reset":
      return { cmd: "reset", app };
  }
  if (/^[+-]\d+$/.test(v)) return { cmd: "adjust_volume", app, delta: parseInt(v, 10) };
  if (/^\d+$/.test(v)) {
    const volume = parseInt(v, 10);
    if (volume > 200) throw new Error("Volume goes from 0 to 200");
    return { cmd: "set_volume", app, volume };
  }
  throw new Error(`Use 0-200, +N, -N, mute, unmute, toggle or reset (got "${value}")`);
}

export default async function SetAppVolume(props: LaunchProps<{ arguments: Arguments.SetAppVolume }>) {
  try {
    const info = await mixbar<AppInfo>(parse(props.arguments.app, props.arguments.volume));
    await showHUD(`${info.name}: ${volumeText(info)}`);
  } catch (error) {
    await showFailureToast(error, { title: "Couldn't set volume" });
  }
}
