import { showHUD } from "@raycast/api";
import { showFailureToast } from "@raycast/utils";
import { homedir } from "node:os";
import { join } from "node:path";
import { mixbar, RecordingInfo, Status } from "./lib/mixbar";

function recordingPath(): string {
  const stamp = new Date().toISOString().replace(/[:T]/g, ".").slice(0, 19);
  return join(homedir(), "Desktop", `Mixbar Recording ${stamp}.wav`);
}

export default async function ToggleRecording() {
  try {
    const status = await mixbar<Status>({ cmd: "status" });
    if (status.recording) {
      const info = await mixbar<RecordingInfo>({ cmd: "record_stop" });
      await showHUD(`Saved ${info.seconds.toFixed(1)}s to ${info.path.replace(homedir(), "~")}`);
    } else {
      await mixbar<RecordingInfo>({ cmd: "record_start", path: recordingPath() });
      await showHUD("Recording system audio… run again to stop");
    }
  } catch (error) {
    await showFailureToast(error, { title: "Recording failed" });
  }
}
