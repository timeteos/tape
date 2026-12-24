import { ErrorMessage, ReportButton, errorAlert } from "@/src/components/BugReport";
import { useCallback, useState } from "react";
import { useFocusEffect, useRouter } from "expo-router";
import { Pressable, ScrollView, View } from "react-native";
import { Text } from "@/src/components/Text";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import { SheetPull, useSettingsSheet } from "@/src/components/SettingsSheet";
import { LinkRow, Row, Section, Segmented, StackedRow, SwitchRow } from "@/src/components/SettingsList";
import { tapeMobileClient } from "@/src/tape/client";
import { formatBytes } from "@/src/tape/downloads";
import { receiveMusic } from "@/src/tape/share";
import { errorMessage, useApp } from "@/src/tape/useAppSnapshot";
import type { NotificationSettingsDto, RailSideDto, ThemeChoiceDto } from "@/src/tape/types";
import SharedIcon from "@/src/components/SharedIcon";
import { fonts, makeStyles, useColors } from "@/src/components/theme";

/** The themes, as on desktop: "System" follows the phone's appearance. */
const THEMES: { value: ThemeChoiceDto; label: string }[] = [
  { value: "system", label: "System" },
  { value: "light", label: "Light" },
  { value: "dark", label: "Dark" },
];
const RAIL_SIDES: { value: RailSideDto; label: string }[] = [
  { value: "left", label: "Left" },
  { value: "right", label: "Right" },
];

/** What the notification permission is, in a word or two. */
function permissionText(permission: NotificationSettingsDto["permission"]) {
  switch (permission) {
    case "granted":
    case "notRequired":
      return "Allowed";
    case "denied":
      return "Off in system settings";
    case "unsupported":
      return "Unavailable";
    case "notDetermined":
      return "Not asked yet";
    default:
      return "Checking…";
  }
}

/**
 * Settings, in the desktop's order and with its icons: the library's pages
 * (devices, storage, listening, ranking), then this phone's settings by the
 * desktop page they are on, then About.
 */
export default function Settings() {
  const styles = useStyles();
  const router = useRouter();
  const insets = useSafeAreaInsets();
  const sheet = useSettingsSheet();
  const app = useApp();
  const [error, setError] = useState<string | null>(null);

  useFocusEffect(useCallback(() => {
    void tapeMobileClient.refreshNotificationPermission().catch(() => {});
  }, []));

  const run = async (action: () => Promise<void>) => {
    setError(null);
    try { await action(); }
    catch (cause) { setError(errorMessage(cause)); }
  };

  const notifications = app?.notificationSettings ?? null;

  return (
    <View style={styles.screen}>
      <SheetPull>
        <View style={styles.topBar}>
          <Text accessibilityRole="header" style={styles.heading}>Settings</Text>
          <Pressable
            accessibilityRole="button"
            accessibilityLabel="Close Settings"
            hitSlop={8}
            onPress={sheet.close}
            style={({ pressed }) => [styles.done, pressed && styles.pressed]}
          >
            <Text style={styles.doneText}>Done</Text>
          </Pressable>
        </View>
      </SheetPull>
      <ScrollView {...sheet.scroll} contentContainerStyle={[styles.content, { paddingBottom: 24 + insets.bottom }]}>
        {app == null ? (
          <Text style={styles.muted}>Open a library to see its settings.</Text>
        ) : (
          <>
            <Section title={app.libraryInfo.libraryName}>
              <LinkRow
                icon="devices"
                label="Devices & sync"
                hint="Manage devices, trigger sync, or leave the library"
                onPress={() => router.push("/settings/library-info")}
              />
              <LinkRow
                icon="broadcast"
                label="Receive music"
                detail="From a device nearby, by QR code or code"
                hint="Copies music another Tape device shares into this library"
                onPress={() => void run(() => receiveMusic(router))}
              />
              <LinkRow
                icon="storage"
                label="Storage"
                detail={`${formatBytes(app.tags.libraryFiles.localBytes)} of music on this phone`}
                hint="Automatic downloads, and what is on this phone to remove some of it"
                onPress={() => router.push("/settings/storage")}
              />
              <LinkRow
                icon="listening"
                label="Listening"
                detail="By week, month or year"
                onPress={() => router.push("/settings/listening")}
              />
              <LinkRow
                icon="ranking"
                label="Ranking"
                detail="Your tracks by Elo, from duels"
                onPress={() => router.push("/settings/ranking")}
              />
            </Section>

            <Section title="Appearance" icon="appearance">
              <StackedRow label="Theme">
                <Segmented
                  label="Theme"
                  options={THEMES}
                  value={app.theme}
                  onChange={(theme) => void run(() => tapeMobileClient.setTheme(theme))}
                />
              </StackedRow>
            </Section>

            <Section title="Browsing" icon="sliders">
              <StackedRow label="Scrollbar side">
                <Segmented
                  label="Scrollbar side"
                  options={RAIL_SIDES}
                  value={app.railSide}
                  onChange={(side) => void run(() => tapeMobileClient.setRailSide(side))}
                />
              </StackedRow>
            </Section>

            <Section title="Playback" icon="playing">
              <SwitchRow
                label="Normalize volume"
                detail="Plays loud albums quieter, so every album sounds about as loud."
                value={app.volumeNormalization}
                onChange={(on) => void run(() => tapeMobileClient.setVolumeNormalization(on))}
              />
            </Section>

            {notifications != null ? (
              <Section title="Notifications" icon="notifications">
                <Row label="Permission">
                  {notifications.permission === "notDetermined" ? (
                    <Pressable
                      accessibilityRole="button"
                      disabled={notifications.pending}
                      onPress={() => void run(tapeMobileClient.requestNotificationPermission)}
                      style={({ pressed }) => [styles.allow, pressed && styles.pressed]}
                    >
                      <Text style={styles.allowText}>{notifications.pending ? "Waiting…" : "Allow"}</Text>
                    </Pressable>
                  ) : (
                    <Text style={styles.muted}>{permissionText(notifications.permission)}</Text>
                  )}
                </Row>
                <SwitchRow
                  label="Download errors"
                  value={notifications.downloadErrors}
                  onChange={(enabled) => void run(() => tapeMobileClient.setNotificationPreferences(enabled))}
                />
              </Section>
            ) : null}

            <Section title="About Tape" icon="info">
              <SwitchRow
                label="Send usage statistics"
                value={app.telemetry}
                onChange={(on) => void run(() => tapeMobileClient.setTelemetry(on))}
              />
              <TelemetryPreview />
              <ReportButton title="Mobile app" detail="" />
            </Section>
          </>
        )}
        {error && <ErrorMessage title="Settings error" detail={error} style={styles.error} />}
      </ScrollView>
    </View>
  );
}

/** "Show what is sent": the ping itself, as the JSON this phone sends. */
function TelemetryPreview() {
  const styles = useStyles();
  const colors = useColors();
  const [shown, setShown] = useState<string | null>(null);
  const toggle = async () => {
    if (shown != null) {
      setShown(null);
      return;
    }
    setShown("…");
    try { setShown(await tapeMobileClient.telemetryPreview()); }
    catch (cause) {
      setShown(null);
      errorAlert("Couldn’t load usage statistics", errorMessage(cause));
    }
  };
  return (
    <View>
      <Pressable
        accessibilityRole="button"
        accessibilityState={{ expanded: shown != null }}
        onPress={() => void toggle()}
        style={({ pressed }) => [styles.disclosure, pressed && styles.pressed]}
      >
        <Text style={styles.disclosureText}>Show what is sent</Text>
        <SharedIcon name={shown != null ? "chevronDown" : "chevron"} size={16} color={colors.faint} />
      </Pressable>
      {shown != null ? <Text selectable style={styles.json}>{shown}</Text> : null}
    </View>
  );
}

const useStyles = makeStyles((colors) => ({
  screen: { flex: 1, backgroundColor: colors.background },
  topBar: { alignItems: "center", borderBottomColor: colors.line, borderBottomWidth: 1, flexDirection: "row", justifyContent: "space-between", minHeight: 48, paddingLeft: 20, paddingRight: 8 },
  heading: { color: colors.text, fontSize: 17, fontWeight: "700" },
  done: { minHeight: 44, justifyContent: "center", paddingHorizontal: 12 },
  doneText: { color: colors.accent, fontSize: 17, fontWeight: "600" },
  content: { padding: 16, gap: 24 },
  muted: { color: colors.muted, fontSize: 15 },
  pressed: { opacity: 0.6 },
  allow: { backgroundColor: colors.accent, borderRadius: 16, minHeight: 32, justifyContent: "center", paddingHorizontal: 14 },
  allowText: { color: colors.onAccent, fontSize: 15, fontWeight: "600" },
  error: { color: colors.error, fontSize: 15 },
  disclosure: { alignItems: "center", flexDirection: "row", gap: 12, minHeight: 52, paddingHorizontal: 16, paddingVertical: 10 },
  disclosureText: { color: colors.text, flex: 1, fontSize: 16 },
  json: { color: colors.secondary, fontFamily: fonts.mono, fontSize: 12, paddingBottom: 12, paddingHorizontal: 16 },
}));
