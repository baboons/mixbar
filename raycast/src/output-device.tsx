import { Action, ActionPanel, Color, Icon, Keyboard, List, showHUD, showToast, Toast } from "@raycast/api";
import { useCachedPromise } from "@raycast/utils";
import { DeviceInfo, deviceIcon, errorMessage, mixbar } from "./lib/mixbar";

const VOLUME_PRESETS = [0, 10, 25, 50, 75, 100];

export default function OutputDevice() {
  const { data, isLoading, error, revalidate } = useCachedPromise(() => mixbar<DeviceInfo[]>({ cmd: "devices" }), [], {
    keepPreviousData: true,
  });

  async function run(action: () => Promise<DeviceInfo>, hud?: (d: DeviceInfo) => string) {
    try {
      const device = await action();
      if (hud) await showHUD(hud(device));
      else revalidate();
    } catch (e) {
      await showToast({ style: Toast.Style.Failure, title: "Mixbar", message: errorMessage(e) });
    }
  }

  const devices = [...(data ?? [])].sort((a, b) => Number(b.default) - Number(a.default));

  return (
    <List isLoading={isLoading} searchBarPlaceholder="Filter output devices">
      {error && devices.length === 0 ? (
        <List.EmptyView icon={Icon.SpeakerOff} title="Can't reach Mixbar" description={errorMessage(error)} />
      ) : (
        devices.map((device) => (
          <List.Item
            key={device.uid}
            icon={deviceIcon(device)}
            title={device.name}
            subtitle={device.transport}
            accessories={[
              ...(device.default ? [{ tag: { value: "Current", color: Color.Green } }] : []),
              device.muted
                ? { icon: { source: Icon.SpeakerOff, tintColor: Color.Red }, tooltip: "Muted" }
                : { text: device.volume === null ? "Fixed volume" : `${device.volume}%` },
            ]}
            actions={
              <ActionPanel>
                {!device.default && (
                  <Action
                    title="Switch to This Device"
                    icon={Icon.Checkmark}
                    onAction={() =>
                      run(
                        () => mixbar<DeviceInfo>({ cmd: "set_output", device: device.uid }),
                        (d) => `Output: ${d.name}`,
                      )
                    }
                  />
                )}
                {device.default && device.volume !== null && (
                  <ActionPanel.Submenu title="Set Volume" icon={Icon.SpeakerOn}>
                    {VOLUME_PRESETS.map((v) => (
                      <Action
                        key={v}
                        title={`${v}%`}
                        onAction={() => run(() => mixbar<DeviceInfo>({ cmd: "set_system_volume", volume: v }))}
                      />
                    ))}
                  </ActionPanel.Submenu>
                )}
                {device.default && (
                  <Action
                    title={device.muted ? "Unmute Output" : "Mute Output"}
                    icon={device.muted ? Icon.SpeakerOn : Icon.SpeakerOff}
                    shortcut={{ modifiers: ["cmd"], key: "m" }}
                    onAction={() => run(() => mixbar<DeviceInfo>({ cmd: "set_system_mute", muted: !device.muted }))}
                  />
                )}
                <Action.CopyToClipboard
                  title="Copy Device UID"
                  content={device.uid}
                  shortcut={Keyboard.Shortcut.Common.Copy}
                />
              </ActionPanel>
            }
          />
        ))
      )}
    </List>
  );
}
