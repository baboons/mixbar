import { showHUD } from "@raycast/api";
import { showFailureToast } from "@raycast/utils";
import { AutoPauseInfo, mixbar } from "./lib/mixbar";

export default async function ToggleAutoPause() {
  try {
    const current = await mixbar<AutoPauseInfo>({ cmd: "auto_pause" });
    const info = await mixbar<AutoPauseInfo>({ cmd: "auto_pause", enabled: !current.enabled });
    await showHUD(info.enabled ? `Auto-pause on · ${info.player_name ?? info.player}` : "Auto-pause off");
  } catch (error) {
    await showFailureToast(error, { title: "Couldn't toggle auto-pause" });
  }
}
