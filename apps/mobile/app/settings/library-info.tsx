import { useEffect, useState } from "react";
import { Stack, useRouter } from "expo-router";
import { ActivityIndicator, Alert, BackHandler, Pressable, ScrollView, View } from "react-native";
import { Text } from "@/src/components/Text";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import { useSettingsSheet } from "@/src/components/SettingsSheet";

import SharedIcon from "@/src/components/SharedIcon";
import { tapeMobileClient } from "@/src/tape/client";
import { platformInfo, syncStatus } from "@/src/tape/devices";
import { errorMessage, useAppSnapshot } from "@/src/tape/useAppSnapshot";
import { makeStyles, useColors } from "@/src/components/theme";

/**
 * The library's information: its devices, read only, and leaving the library.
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
  // Relative times move on: render again each minute.
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), 30_000);
    return () => clearInterval(timer);
  }, []);

  // Commands only queue: a failure while they run arrives as the status error.
  const run = async (action: () => Promise<void>) => {
    setError(null);
    try { await action(); return true; }
    catch (cause) { setError(errorMessage(cause)); return false; }
  };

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
            </View>

            {info.devices.map((device) => {
              const platform = platformInfo(device.platform);
              const status = device.thisDevice ? { text: "This device", problem: false } : syncStatus(device.sync, now);
              return (
                <View key={device.id} style={styles.device}>
                  <View accessible={false} accessibilityElementsHidden importantForAccessibility="no-hide-descendants">
                    <SharedIcon name={platform.icon} size={24} color={colors.secondary} />
                  </View>
                  <View style={styles.deviceText} accessible accessibilityLabel={`${device.name}, ${platform.label}, ${status.text}`}>
                    <Text numberOfLines={1} style={styles.text}>{device.name}</Text>
                    <Text style={[styles.small, status.problem && styles.problem]}>{`${platform.label} · ${status.text}`}</Text>
                  </View>
                </View>
              );
            })}

            {info.devicesMessage != null && <Text accessibilityLiveRegion="polite" style={styles.muted}>{info.devicesMessage}</Text>}
            {(error ?? lastError) != null && <Text accessibilityRole="alert" style={styles.error}>{error ?? lastError}</Text>}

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
  content: { gap: 12, padding: 16 },
  title: { color: colors.text, fontSize: 28, fontWeight: "700" },
  sectionHeader: { alignItems: "center", flexDirection: "row", justifyContent: "space-between", minHeight: 32 },
  section: { color: colors.muted, fontSize: 12, letterSpacing: 0.6, textTransform: "uppercase" },
  device: { alignItems: "center", flexDirection: "row", gap: 12, minHeight: 56 },
  deviceText: { flex: 1, gap: 2, minWidth: 0 },
  text: { color: colors.text, fontSize: 16 },
  small: { color: colors.muted, fontSize: 13 },
  problem: { color: colors.error },
  leavingNotice: { alignItems: "center", flexDirection: "row", gap: 10 },
  muted: { color: colors.secondary, fontSize: 14 },
  error: { color: colors.error, fontSize: 14 },
  leave: {
    alignItems: "center",
    borderColor: colors.error,
    borderRadius: 8,
    borderWidth: 1,
    flexDirection: "row",
    gap: 8,
    justifyContent: "center",
    marginTop: 24,
    minHeight: 48,
  },
  leaveText: { color: colors.error, fontSize: 16, fontWeight: "600" },
  pressed: { opacity: 0.6 },
}));
