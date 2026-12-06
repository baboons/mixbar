import { Action, ActionPanel, Color, Icon, Keyboard, List, showToast, Toast } from "@raycast/api";
import { useCachedPromise } from "@raycast/utils";
import { useEffect, useState } from "react";
import {
  AppInfo,
  appIcon,
  errorMessage,
  mixbar,
  panText,
  playedAgo,
  Request,
  volumeColor,
  volumeText,
} from "./lib/mixbar";

const VOLUME_PRESETS = [0, 10, 25, 50, 75, 100, 125, 150, 200];

export default function AppVolumes() {
  const [showAll, setShowAll] = useState(false);
  const { data, isLoading, error, mutate, revalidate } = useCachedPromise(
    (all: boolean) => mixbar<AppInfo[]>({ cmd: "apps", all }),
    [showAll],
    { keepPreviousData: true },
  );

  // Keep "playing" indicators fresh while the list is open.
  useEffect(() => {
    const timer = setInterval(revalidate, 1500);
    return () => clearInterval(timer);
  }, [revalidate]);

  async function apply(app: AppInfo, request: Request, optimistic: (a: AppInfo) => AppInfo) {
    try {
      await mutate(mixbar<AppInfo>(request), {
        optimisticUpdate: (apps) => apps?.map((a) => (a.key === app.key ? optimistic(a) : a)),
        shouldRevalidateAfter: true,
      });
    } catch (e) {
      await showToast({ style: Toast.Style.Failure, title: `Couldn't update ${app.name}`, message: errorMessage(e) });
    }
  }

  const apps = data ?? [];
  // The engine sorts by activity: playing now, then most recently played, then the rest.
  const playing = apps.filter((a) => a.playing);
  const rest = apps.filter((a) => !a.playing);

  const item = (app: AppInfo) => {
    const pan = panText(app.pan);
    return (
      <List.Item
        key={app.key}
        icon={appIcon(app)}
        title={app.name}
        subtitle={app.running ? undefined : "Not running"}
        keywords={[app.bundle_id ?? "", app.key]}
        accessories={[
          ...(app.error ? [{ icon: { source: Icon.Warning, tintColor: Color.Yellow }, tooltip: app.error }] : []),
          ...(app.playing ? [{ icon: { source: Icon.Waveform, tintColor: Color.Green }, tooltip: "Playing now" }] : []),
          ...(!app.playing && app.last_played_secs != null
            ? [{ text: playedAgo(app.last_played_secs), tooltip: "Last played" }]
            : []),
          ...(pan ? [{ tag: pan, tooltip: "Balance" }] : []),
          { tag: { value: volumeText(app), color: volumeColor(app) }, tooltip: "Volume" },
        ]}
        actions={
          <ActionPanel title={app.name}>
            <ActionPanel.Submenu title="Set Volume" icon={Icon.SpeakerOn}>
              {VOLUME_PRESETS.map((v) => (
                <Action
                  key={v}
                  title={v === 100 ? "100% (Untouched)" : `${v}%`}
                  icon={app.volume === v && !app.muted ? Icon.Checkmark : undefined}
                  onAction={() =>
                    apply(app, { cmd: "set_volume", app: app.key, volume: v }, (a) => ({ ...a, volume: v }))
                  }
                />
              ))}
            </ActionPanel.Submenu>
            <Action
              title={app.muted ? "Unmute" : "Mute"}
              icon={app.muted ? Icon.SpeakerOn : Icon.SpeakerOff}
              shortcut={{ modifiers: ["cmd"], key: "m" }}
              onAction={() =>
                apply(app, { cmd: "set_mute", app: app.key, muted: !app.muted }, (a) => ({ ...a, muted: !a.muted }))
              }
            />
            <Action
              title="Increase Volume"
              icon={Icon.SpeakerUp}
              shortcut={{ modifiers: ["opt"], key: "arrowUp" }}
              onAction={() =>
                apply(app, { cmd: "adjust_volume", app: app.key, delta: 10 }, (a) => ({
                  ...a,
                  volume: Math.min(200, a.volume + 10),
                  muted: false,
                }))
              }
            />
            <Action
              title="Decrease Volume"
              icon={Icon.SpeakerDown}
              shortcut={{ modifiers: ["opt"], key: "arrowDown" }}
              onAction={() =>
                apply(app, { cmd: "adjust_volume", app: app.key, delta: -10 }, (a) => ({
                  ...a,
                  volume: Math.max(0, a.volume - 10),
                }))
              }
            />
            <ActionPanel.Submenu title="Balance" icon={Icon.Switch} shortcut={{ modifiers: ["cmd"], key: "b" }}>
              {[
                ["Left", -100],
                ["Slightly Left", -50],
                ["Center", 0],
                ["Slightly Right", 50],
                ["Right", 100],
              ].map(([title, pan]) => (
                <Action
                  key={title}
                  title={title as string}
                  icon={app.pan === pan ? Icon.Checkmark : undefined}
                  onAction={() =>
                    apply(app, { cmd: "set_pan", app: app.key, pan: pan as number }, (a) => ({
                      ...a,
                      pan: pan as number,
                    }))
                  }
                />
              ))}
            </ActionPanel.Submenu>
            <Action
              title="Reset to 100%"
              icon={Icon.RotateAntiClockwise}
              shortcut={{ modifiers: ["cmd", "shift"], key: "r" }}
              onAction={() =>
                apply(app, { cmd: "reset", app: app.key }, (a) => ({ ...a, volume: 100, muted: false, pan: 0 }))
              }
            />
            <ActionPanel.Section>
              {app.bundle_id && (
                <Action.CopyToClipboard
                  title="Copy Bundle Identifier"
                  content={app.bundle_id}
                  shortcut={Keyboard.Shortcut.Common.Copy}
                />
              )}
              <Action
                title={showAll ? "Show Apps Only" : "Show All Processes"}
                icon={Icon.Eye}
                shortcut={{ modifiers: ["cmd", "shift"], key: "a" }}
                onAction={() => setShowAll((v) => !v)}
              />
            </ActionPanel.Section>
          </ActionPanel>
        }
      />
    );
  };

  return (
    <List
      isLoading={isLoading}
      searchBarPlaceholder="Filter apps by name"
      searchBarAccessory={
        <List.Dropdown tooltip="Which apps" value={showAll ? "all" : "apps"} onChange={(v) => setShowAll(v === "all")}>
          <List.Dropdown.Item title="Apps" value="apps" icon={Icon.AppWindow} />
          <List.Dropdown.Item title="All Processes" value="all" icon={Icon.Gear} />
        </List.Dropdown>
      }
    >
      {error && apps.length === 0 ? (
        <List.EmptyView icon={Icon.SpeakerOff} title="Can't reach Mixbar" description={errorMessage(error)} />
      ) : (
        <>
          <List.Section title="Playing">{playing.map(item)}</List.Section>
          <List.Section title="Other Apps">{rest.map(item)}</List.Section>
        </>
      )}
    </List>
  );
}
