import { ErrorMessage, ReportButton } from "@/src/components/BugReport";
import { useCallback, useEffect, useState } from "react";
import { Stack, useFocusEffect, useRouter } from "expo-router";
import { ActivityIndicator, Alert, BackHandler, Pressable, ScrollView, StyleSheet, View } from "react-native";
import { Text } from "@/src/components/Text";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import { SheetPull, useSettingsSheet } from "@/src/components/SettingsSheet";

import SharedIcon from "@/src/components/SharedIcon";
import { tapeMobileClient } from "@/src/tape/client";
import { platformInfo, syncStatusText } from "@/src/tape/devices";
import type { DeviceDto } from "@/src/tape/types";
import { errorMessage, useAppSnapshot } from "@/src/tape/useAppSnapshot";
import { fonts, makeStyles, useColors } from "@/src/components/theme";

/**
 * The library's settings: devices management first (last synced datetime,
 * manual sync, adding and removing devices), then leaving the library.
 */
export default function LibraryInfoScreen() {
  const colors = useColors();
  const styles = useStyles();
  const router = useRouter();
  const insets = useSafeAreaInsets();
  const sheet = useSettingsSheet();
  const { state } = useAppSnapshot();
  const info = state?.state === "home" ? state.app.libraryInfo : null;
  const [error, setError] = useState<string | null>(null);
  // Leaving takes seconds, and its command is answered at once: leaving lasts
  // until the library closes (this screen goes away with it) or an error comes.
  const [leaving, setLeaving] = useState<{ before: string | null; cleared: boolean } | null>(null);
  const lastError = state?.state === "home" ? state.app.status.lastError : null;
  // The error that was shown when leaving started is not the failure.
  if (leaving != null) {
    if (lastError == null && !leaving.cleared) setLeaving({ ...leaving, cleared: true });
    else if (lastError != null && (leaving.cleared || lastError !== leaving.before)) setLeaving(null);
  }
  const isLeaving = leaving != null;
  useEffect(() => {
    if (!isLeaving) return;
    const subscription = BackHandler.addEventListener("hardwareBackPress", () => true);
    return () => subscription.remove();
  }, [isLeaving]);

  useFocusEffect(useCallback(() => {
    // Best-effort refresh on focus; queued failures arrive via status.lastError.
    void tapeMobileClient.refreshDeviceName().catch(() => {});
  }, []));

  // Commands only queue: a failure while they run shows in an alert (`useAppSnapshot`).
  const run = async (action: () => Promise<void>) => {
    setError(null);
    try { await action(); return true; }
    catch (cause) { setError(errorMessage(cause)); return false; }
  };

  const confirmRemove = (device: DeviceDto) => {
    Alert.alert(
      `Remove ${device.name}?`,
      `${device.name} will no longer sync this library. To come back, it has to be paired again.`,
      [
        { text: "Cancel", style: "cancel" },
        {
          text: "Remove",
          style: "destructive",
          onPress: () => { void run(() => tapeMobileClient.removeDevice(device.id)); },
        },
      ],
    );
  };

  const syncErrors = info?.devices.flatMap(({ thisDevice, sync }) =>
    !thisDevice && sync.state.kind === "error" ? [sync.state.message] : [],
  ).join("\n");
  const alone = info?.devices.every((device) => device.thisDevice) ?? true;
  const confirmLeave = () => {
    Alert.alert(
      "Leave this library?",
      alone
        ? "This is the only device in this library. Leaving deletes it for good: its tracks, tags and listening history, and the music downloaded to this phone."
        : "This phone forgets the library and deletes the music downloaded to it. Changes that have not reached another device are lost. The other devices keep the library. To come back, this phone has to be paired again.",
      [
        { text: "Cancel", style: "cancel" },
        {
          text: "Leave library",
          style: "destructive",
          onPress: () => {
            setLeaving({ before: lastError, cleared: false });
            void run(tapeMobileClient.leaveLibrary).then((queued) => { if (!queued) setLeaving(null); });
          },
        },
      ],
    );
  };

  return (
    <View style={styles.screen}>
      <Stack.Screen options={{ gestureEnabled: !isLeaving }} />
      <SheetPull>
        <View style={styles.topBar}>
          <Pressable
            accessibilityRole="button"
            accessibilityLabel="Back to Settings"
            accessibilityState={{ disabled: isLeaving }}
            disabled={isLeaving}
            hitSlop={8}
            onPress={() => router.back()}
            style={({ pressed }) => [styles.back, (pressed || isLeaving) && styles.pressed]}
          >
            <SharedIcon name="back" size={20} />
            <Text style={styles.backText}>Settings</Text>
          </Pressable>
        </View>
      </SheetPull>
      <ScrollView {...sheet.scroll} contentContainerStyle={[styles.content, { paddingBottom: 40 + insets.bottom }]}>
        {info == null ? (
          isLeaving ? (
            <View style={styles.leavingNotice} accessible accessibilityLiveRegion="polite" accessibilityLabel="Leaving the library">
              <ActivityIndicator color={colors.accent} />
              <Text style={styles.muted}>Leaving the library…</Text>
            </View>
          ) : (
            <Text style={styles.muted}>Open a library to see its devices.</Text>
          )
        ) : (
          <>
            <Text accessibilityRole="header" style={styles.title}>{info.libraryName}</Text>

            <View style={styles.sectionHeader}>
              <Text accessibilityRole="header" style={styles.section}>Devices</Text>
              <Pressable
                accessibilityRole="button"
                accessibilityLabel={info.syncing ? "Sync now, syncing" : "Sync now"}
                accessibilityState={{ disabled: isLeaving }}
                disabled={isLeaving}
                hitSlop={6}
                onPress={() => void run(tapeMobileClient.syncNow)}
                style={({ pressed }) => [
                  styles.syncButton,
                  (pressed || isLeaving) && styles.pressed,
                ]}
              >
                {info.syncing ? <ActivityIndicator size="small" color={colors.text} /> : null}
                <Text style={styles.syncButtonText}>Sync now</Text>
              </Pressable>
            </View>

            {info.invitationCode != null ? (
              <View style={styles.invitationCard}>
                <Text selectable style={styles.invitationCode}>{info.invitationCode}</Text>
                <Text style={styles.invitationHelp}>
                  On the other device, choose “Join a library” and type this code. It works once, for 5 minutes, on this network.
                </Text>
                <Pressable
                  accessibilityRole="button"
                  accessibilityLabel="Cancel invitation"
                  onPress={() => void run(tapeMobileClient.cancelInvitation)}
                  style={({ pressed }) => [styles.cancelInvitation, pressed && styles.pressed]}
                >
                  <Text style={styles.cancelInvitationText}>Cancel</Text>
                </Pressable>
              </View>
            ) : (
              <Pressable
                accessibilityRole="button"
                accessibilityLabel="Add a device"
                accessibilityHint="Creates a pairing code to connect another device to this library"
                accessibilityState={{ disabled: isLeaving }}
                disabled={isLeaving}
                onPress={() => void run(tapeMobileClient.inviteDevice)}
                style={({ pressed }) => [styles.addDevice, (pressed || isLeaving) && styles.pressed]}
              >
                <SharedIcon name="plus" size={18} color={colors.onAccent} />
                <Text style={styles.addDeviceText}>Add a device</Text>
              </Pressable>
            )}

            <View style={styles.group}>
              {info.devices.map((device, index) => {
                const platform = platformInfo(device.platform);
                const { state, reachability } = device.sync;
                const error = !device.thisDevice && state.kind === "error" ? state.message : null;
                const subtitle = error ?? (device.thisDevice ? `${platform.label} · This device` : platform.label);
                const status = device.thisDevice ? null : syncStatusText(state);
                const dotColor = device.thisDevice
                  ? "transparent"
                  : reachability === "reachable"
                    ? colors.success
                    : reachability === "failing"
                      ? colors.error
                      : colors.warning;
                const reachabilityLabel = device.thisDevice
                  ? null
                  : reachability === "reachable"
                    ? "Reachable"
                    : reachability === "failing"
                      ? "Reached, sync failed"
                      : "Not reachable";
                return (
                  <View key={device.id} style={[styles.device, index > 0 && styles.separated]}>
                    <View style={[styles.dot, { backgroundColor: dotColor }]} />
                    <View accessible={false} accessibilityElementsHidden importantForAccessibility="no-hide-descendants">
                      <SharedIcon name={platform.icon} size={24} color={colors.secondary} />
                    </View>
                    <View
                      style={styles.deviceText}
                      accessible
                      accessibilityLabel={[device.name, subtitle, reachabilityLabel, error == null ? status : null]
                        .filter(Boolean)
                        .join(", ")}
                    >
                      <Text numberOfLines={1} style={styles.text}>{device.name}</Text>
                      <Text numberOfLines={2} style={[styles.small, error != null && styles.problem]}>{subtitle}</Text>
                    </View>
                    {status != null ? (
                      <View style={styles.status}>
                        <View accessible={false} importantForAccessibility="no-hide-descendants" style={styles.statusLine}>
                          <Text
                            style={[
                              styles.statusText,
                              state.kind === "lastSynced" && styles.mono,
                              state.kind === "error" && styles.problem,
                            ]}
                          >
                            {status}
                          </Text>
                          {state.kind === "pairing" ? (
                            <View style={styles.bar}>
                              <View style={[styles.barFill, { width: `${state.percent}%` }]} />
                            </View>
                          ) : null}
                        </View>
                        <Pressable
                          accessibilityRole="button"
                          accessibilityLabel={`Remove ${device.name}`}
                          accessibilityState={{ disabled: isLeaving }}
                          disabled={isLeaving}
                          hitSlop={8}
                          onPress={() => confirmRemove(device)}
                          style={({ pressed }) => [styles.removeButton, (pressed || isLeaving) && styles.pressed]}
                        >
                          <Text style={styles.removeText}>Remove</Text>
                        </Pressable>
                      </View>
                    ) : null}
                  </View>
                );
              })}
            </View>

            {!!syncErrors && <ReportButton title="Library sync failed" detail={syncErrors} />}
            {info.devicesMessage != null && <Text accessibilityLiveRegion="polite" style={styles.muted}>{info.devicesMessage}</Text>}
            {error != null && <ErrorMessage title="Library info error" detail={error} style={styles.error} />}

            <Pressable
              accessibilityRole="button"
              accessibilityLabel="Leave library"
              accessibilityHint="Asks for confirmation"
              accessibilityState={{ disabled: isLeaving }}
              disabled={isLeaving}
              onPress={confirmLeave}
              style={({ pressed }) => [styles.leave, (pressed || isLeaving) && styles.pressed]}
            >
              {isLeaving ? <ActivityIndicator color={colors.error} /> : <SharedIcon name="leave" size={18} color={colors.error} />}
              <Text style={styles.leaveText}>{isLeaving ? "Leaving…" : "Leave library"}</Text>
            </Pressable>
          </>
        )}
      </ScrollView>
    </View>
  );
}

const useStyles = makeStyles((colors) => ({
  screen: { flex: 1, backgroundColor: colors.background },
  topBar: { borderBottomColor: colors.line, borderBottomWidth: 1, paddingHorizontal: 10, paddingVertical: 8 },
  back: { alignSelf: "flex-start", alignItems: "center", flexDirection: "row", gap: 4, padding: 6 },
  backText: { color: colors.text, fontSize: 15, fontWeight: "600" },
  content: { gap: 14, padding: 16 },
  title: { color: colors.text, fontSize: 28, fontWeight: "700" },
  sectionHeader: { alignItems: "center", flexDirection: "row", justifyContent: "space-between", minHeight: 36 },
  section: { color: colors.muted, fontSize: 13, fontWeight: "600", letterSpacing: 0.4, textTransform: "uppercase" },
  syncButton: {
    alignItems: "center",
    backgroundColor: colors.surface,
    borderColor: colors.lineStrong,
    borderRadius: 8,
    borderWidth: 1,
    flexDirection: "row",
    gap: 6,
    minHeight: 34,
    paddingHorizontal: 12,
  },
  syncButtonText: { color: colors.text, fontSize: 14, fontWeight: "600" },
  addDevice: {
    alignItems: "center",
    backgroundColor: colors.accent,
    borderRadius: 10,
    flexDirection: "row",
    gap: 8,
    justifyContent: "center",
    minHeight: 48,
    paddingHorizontal: 16,
  },
  addDeviceText: { color: colors.onAccent, fontSize: 16, fontWeight: "600" },
  invitationCard: {
    alignItems: "center",
    backgroundColor: colors.surface,
    borderColor: colors.lineStrong,
    borderRadius: 12,
    borderWidth: 1,
    gap: 10,
    padding: 16,
  },
  invitationCode: {
    color: colors.text,
    fontFamily: fonts.mono,
    fontSize: 26,
    fontWeight: "600",
    letterSpacing: 1.2,
  },
  invitationHelp: { color: colors.muted, fontSize: 13, textAlign: "center" },
  cancelInvitation: {
    borderColor: colors.lineStrong,
    borderRadius: 8,
    borderWidth: 1,
    minHeight: 36,
    justifyContent: "center",
    paddingHorizontal: 16,
  },
  cancelInvitationText: { color: colors.text, fontSize: 14, fontWeight: "500" },
  group: {
    backgroundColor: colors.surface,
    borderColor: colors.line,
    borderRadius: 12,
    borderWidth: StyleSheet.hairlineWidth,
    overflow: "hidden",
  },
  separated: { borderTopColor: colors.line, borderTopWidth: StyleSheet.hairlineWidth },
  device: { alignItems: "center", flexDirection: "row", gap: 10, minHeight: 68, paddingHorizontal: 14, paddingVertical: 12 },
  dot: { borderRadius: 4, height: 7, marginRight: -2, width: 7 },
  deviceText: { flex: 1, gap: 2, minWidth: 0 },
  text: { color: colors.text, fontSize: 16, fontWeight: "500" },
  small: { color: colors.muted, fontSize: 13 },
  status: { alignItems: "flex-end", gap: 2 },
  statusLine: { alignItems: "flex-end", gap: 4 },
  statusText: { color: colors.muted, fontSize: 12 },
  mono: { fontFamily: fonts.mono, fontVariant: ["tabular-nums"] },
  bar: { backgroundColor: colors.line, height: 2, width: 64 },
  barFill: { backgroundColor: colors.text, height: 2 },
  problem: { color: colors.error },
  removeButton: { justifyContent: "center", minHeight: 32, paddingLeft: 8 },
  removeText: { color: colors.secondary, fontSize: 14, fontWeight: "500" },
  leavingNotice: { alignItems: "center", flexDirection: "row", gap: 10 },
  muted: { color: colors.secondary, fontSize: 14 },
  error: { color: colors.error, fontSize: 14 },
  leave: {
    alignItems: "center",
    borderColor: colors.error,
    borderRadius: 10,
    borderWidth: 1,
    flexDirection: "row",
    gap: 8,
    justifyContent: "center",
    marginTop: 16,
    minHeight: 48,
  },
  leaveText: { color: colors.error, fontSize: 16, fontWeight: "600" },
  pressed: { opacity: 0.6 },
}));
