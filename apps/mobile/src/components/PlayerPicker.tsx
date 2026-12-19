import { useEffect, useState } from "react";
import { Modal, Pressable, ScrollView, View } from "react-native";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import { tapeMobileClient } from "@/src/tape/client";
import { useDevices } from "@/src/tape/useAppSnapshot";
import { useRemote } from "@/src/tape/useTarget";
import { act } from "./Downloads";
import { forgetPick, pickPlayer } from "./RemoteBanner";
import RemoteVolume from "./RemoteVolume";
import OutputButton from "./OutputButton";
import SharedIcon from "./SharedIcon";
import { Text } from "./Text";
import { makeStyles, useColors } from "./theme";

export default function PlayerPicker({ idle = false, hidden = false }: { idle?: boolean; hidden?: boolean }) {
  const [open, setOpen] = useState(false);
  const remote = useRemote();
  const devices = useDevices();
  const styles = useStyles();
  const colors = useColors();
  const bottom = useSafeAreaInsets().bottom;
  useEffect(() => {
    if (!open) return;
    const picker = (open: boolean) => act(() => tapeMobileClient.dispatchLibrary({ kind: "playerPicker", open }));
    picker(true);
    return () => { picker(false); };
  }, [open]);
  if (!remote || (hidden && !open)) return null;
  // Keep the sheet open if the last peer drops out. A disconnected selection
  // still needs a way back to this phone.
  const peers = devices.filter(d => !d.thisDevice && (d.sync.canProvideFiles || d.id === remote.device));
  if (!open && !remote.device && peers.length === 0) return idle ? null : <OutputButton />;
  const missing = Object.keys(remote.summaries).length ? "Unavailable" : "Connecting…";
  const players = [...devices.filter(d => d.thisDevice), ...peers];
  const name = devices.find(d => d.id === remote.device)?.name ?? "Remote player";
  const label = remote.device ? name + (remote.connected ? "" : " · Disconnected") : "This device";
  const close = () => setOpen(false);
  return (
    <>
      {!hidden && <Pressable accessibilityRole="button" accessibilityLabel={`Choose player, ${label}`}
        onPress={() => setOpen(true)} style={({ pressed }) => [styles.button, remote.device && styles.full, pressed && styles.pressed]}>
        <SharedIcon name="broadcast" size={remote.device ? 20 : 24} color={remote.device ? colors.accent : colors.secondary} />
        {remote.device && <Text numberOfLines={1} style={styles.label}>{label}</Text>}
      </Pressable>}
      <Modal visible={open} transparent animationType="fade" onRequestClose={close}>
        <View style={styles.overlay}>
          <Pressable accessibilityLabel="Close" style={{ flex: 1 }} onPress={close} />
          <View style={[styles.sheet, { paddingBottom: bottom + 12 }]}>
            <Text accessibilityRole="header" style={styles.title}>Choose player</Text>
            <ScrollView>
              {players.map(d => {
                const device = d.thisDevice ? null : d.id;
                const selected = remote.device === device;
                const summary = remote.summaries[d.id];
                const reconnect = selected && device != null && !remote.connected;
                const title = d.thisDevice ? "This device" : d.name;
                const detail = reconnect ? "Disconnected · Tap to reconnect" : !summary ? missing
                  : summary.title ? [summary.title, summary.artist].filter(Boolean).join(" · ") : "Idle";
                return (
                  <View key={d.id} style={d.thisDevice && peers.length > 0 && styles.phone}>
                    <View style={styles.row}>
                      <Pressable accessibilityRole="button" accessibilityState={{ selected }} style={styles.select}
                        onPress={() => {
                          close();
                          if (reconnect) act(() => tapeMobileClient.dispatchLibrary({ kind: "selectPlayer", device }));
                          else if (!selected) {
                            // A pick, not a reconnection: the banner says whose files the marks now show.
                            const pick = pickPlayer(device);
                            act(() => tapeMobileClient.dispatchLibrary({ kind: "selectPlayer", device })
                              .catch((error: unknown) => { forgetPick(pick); throw error; }));
                          }
                        }}>
                        <SharedIcon name={selected ? "check" : "devices"} size={20} color={selected ? colors.accent : colors.muted} />
                        <View style={{ flex: 1 }}>
                          <Text numberOfLines={1} style={styles.name}>{title}</Text>
                          <Text numberOfLines={1} style={styles.detail}>{detail}</Text>
                        </View>
                      </Pressable>
                      {!!summary?.title && !reconnect && (
                        <Pressable accessibilityRole="button" accessibilityLabel={`${summary.playing ? "Pause" : "Play"} on ${title}`}
                          style={styles.button} onPress={() => act(() => tapeMobileClient.dispatchLibrary({
                            kind: "quickPlayback", device: d.id, play: !summary.playing,
                          }))}>
                          <SharedIcon name={summary.playing ? "pause" : "play"} size={22} color={colors.text} />
                        </Pressable>
                      )}
                    </View>
                    {d.thisDevice ? <OutputButton row onOpen={close} /> : !reconnect && summary?.outputs.map(output => (
                      <RemoteVolume key={`${summary.session}/${output.id}`} device={d} session={summary.session} output={output} />
                    ))}
                  </View>
                );
              })}
            </ScrollView>
          </View>
        </View>
      </Modal>
    </>
  );
}

const useStyles = makeStyles(colors => ({
  button: { minWidth: 44, height: 44, alignItems: "center", justifyContent: "center", flexDirection: "row", gap: 6 },
  full: { flexShrink: 1, paddingHorizontal: 12 },
  label: { flexShrink: 1, color: colors.accent, fontSize: 13, fontWeight: "500" },
  pressed: { opacity: 0.6 },
  overlay: { flex: 1, backgroundColor: "rgba(0,0,0,0.45)" },
  sheet: { maxHeight: "75%", backgroundColor: colors.surface, borderTopLeftRadius: 22, borderTopRightRadius: 22, padding: 20 },
  title: { color: colors.text, fontSize: 19, fontWeight: "600", marginBottom: 10 },
  phone: { paddingBottom: 8, marginBottom: 4, borderBottomWidth: 1, borderBottomColor: colors.line },
  row: { flexDirection: "row", alignItems: "center" },
  select: { flex: 1, flexDirection: "row", alignItems: "center", gap: 14, paddingVertical: 13 },
  name: { color: colors.text, fontSize: 16, fontWeight: "500" },
  detail: { color: colors.muted, fontSize: 13, marginTop: 3 },
}));
