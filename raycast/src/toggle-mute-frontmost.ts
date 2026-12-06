import { getFrontmostApplication, showHUD } from "@raycast/api";
import { showFailureToast } from "@raycast/utils";
import { AppInfo, mixbar } from "./lib/mixbar";

export default async function ToggleMuteFrontmost() {
  try {
    const front = await getFrontmostApplication();
    const info = await mixbar<AppInfo>({ cmd: "set_mute", app: front.bundleId ?? front.name });
    await showHUD(info.muted ? `Muted ${info.name}` : `Unmuted ${info.name}`);
  } catch (error) {
    await showFailureToast(error, { title: "Couldn't toggle mute" });
  }
}
