import { ErrorMessage } from "@/src/components/BugReport";
import { useCallback, useEffect, useState } from "react";
import { useFocusEffect, useRouter } from "expo-router";
import { ActivityIndicator, Pressable, ScrollView, View } from "react-native";
import { Text } from "@/src/components/Text";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import { SheetPull, useSettingsSheet } from "@/src/components/SettingsSheet";
import Svg, { Path } from "react-native-svg";

import { act, Icon } from "@/src/components/Downloads";
import { Section, Segmented, StackedRow, SwitchRow, ToggleChips } from "@/src/components/SettingsList";
import { tagScope, tapeMobileClient, type StorageKind } from "@/src/tape/client";
import { confirmRemoval, formatBytes, tracksText } from "@/src/tape/downloads";
import type { StorageDto } from "@/src/tape/types";
import { errorMessage, useApp, useDownloads } from "@/src/tape/useAppSnapshot";
import { makeStyles, useColors } from "@/src/components/theme";

const GB = 1_000_000_000;
/** The free-space margins to choose from, as on desktop with 2 GB added. */
const MARGINS = [1, 2, 5, 10, 20].map((gb) => gb * GB);
const KINDS: { kind: StorageKind; label: string }[] = [
  { kind: "album", label: "Albums" },
  { kind: "artist", label: "Artists" },
  { kind: "tag", label: "Tags" },
];

/**
 * Storage, as the desktop's page: what downloads by itself, then what is on
 * this phone, to free space: Tape's share of the disk, then the albums,
 * artists or tags here, the largest first, each removable.
 */
export default function StorageScreen() {
  const colors = useColors();
  const styles = useStyles();
  const router = useRouter();
  const insets = useSafeAreaInsets();
  const sheet = useSettingsSheet();
  const app = useApp();
  const [kind, setKind] = useState<StorageKind>("album");
  const [storage, setStorage] = useState<StorageDto | null>(null);
  const [error, setError] = useState<string | null>(null);
  // Read again when the files here change (a removal, a download).
  const localBytes = app?.tags.libraryFiles.localBytes;
  const [focused, setFocused] = useState(false);
  useFocusEffect(useCallback(() => {
    setFocused(true);
    return () => setFocused(false);
  }, []));
  useEffect(() => {
    if (!focused) return;
    let current = true;
    tapeMobileClient.storage(kind).then(
      (next) => current && (setStorage(next), setError(null)),
      (failure) => current && setError(errorMessage(failure)),
    );
    return () => {
      current = false;
    };
  }, [focused, kind, localBytes]);

  const tape = storage?.library.localBytes ?? 0;
  const total = storage?.totalBytes ?? null;
  const free = storage?.freeBytes ?? null;
  const share = (bytes: number) => (total ? `${(100 * bytes) / total}%` : "0%") as `${number}%`;

  return (
    <View style={styles.screen}>
      <SheetPull>
        <View style={styles.topBar}>
          <Pressable
            accessibilityRole="button"
            accessibilityLabel="Back to Settings"
            hitSlop={8}
            onPress={() => router.back()}
            style={({ pressed }) => [styles.back, pressed && styles.pressed]}
          >
            <Svg width={20} height={20} viewBox="0 0 24 24" fill="none">
              <Path d="M15 5l-7 7 7 7" stroke={colors.text} strokeWidth={2} strokeLinecap="round" strokeLinejoin="round" />
            </Svg>
            <Text style={styles.backText}>Settings</Text>
          </Pressable>
        </View>
      </SheetPull>
      <ScrollView {...sheet.scroll} contentContainerStyle={[styles.content, { paddingBottom: 40 + insets.bottom }]}>
        <Text style={styles.title}>Storage</Text>
        {app != null ? <AutomaticDownloads /> : null}
        <Text style={styles.section}>On this phone</Text>
        {storage == null ? (
          error ? <ErrorMessage title="Storage error" detail={error} style={styles.error} /> : <ActivityIndicator color={colors.text} />
        ) : (
          <>
            {total != null && free != null ? (
              <>
                <View style={styles.bar}>
                  <View style={[styles.tape, { width: share(tape) }]} />
                  <View style={[styles.other, { width: share(Math.max(0, total - free - tape)) }]} />
                </View>
                <View style={styles.legend}>
                  <Legend color={colors.accent} text={`Tape ${formatBytes(tape)}`} />
                  <Legend color={colors.faint} text="Other" />
                  <Legend color={colors.raised} text={`${formatBytes(free)} free`} />
                </View>
              </>
            ) : (
              <Text style={styles.muted}>{`Tape uses ${formatBytes(tape)} on this phone.`}</Text>
            )}
            <View style={styles.segments}>
              {KINDS.map((option) => (
                <Pressable
                  key={option.kind}
                  accessibilityRole="button"
                  accessibilityState={{ selected: option.kind === kind }}
                  onPress={() => setKind(option.kind)}
                  style={[styles.segment, option.kind === kind && styles.segmentOn]}
                >
                  <Text style={[styles.segmentText, option.kind === kind && styles.text]}>{option.label}</Text>
                </Pressable>
              ))}
            </View>
            <Text style={styles.section}>Largest on this phone</Text>
            {storage.collections.length === 0 ? (
              <Text style={styles.muted}>
                {kind === "tag" ? "No tagged track is on this phone." : "Nothing is on this phone."}
              </Text>
            ) : (
              storage.collections.map((collection) => {
                const { files } = collection;
                const count =
                  files.local === files.tracks
                    ? tracksText(files.tracks)
                    : `${files.local} of ${tracksText(files.tracks)}`;
                return (
                  <View key={collection.id} style={styles.row}>
                    <View style={styles.rowText}>
                      <Text numberOfLines={1} style={styles.text}>{collection.name || "Unknown"}</Text>
                      <Text style={styles.small}>{`${count} · ${formatBytes(files.localBytes)}`}</Text>
                    </View>
                    <Pressable
                      accessibilityRole="button"
                      accessibilityLabel={`Remove ${collection.name} from this phone`}
                      hitSlop={8}
                      onPress={() =>
                        act(() =>
                          confirmRemoval(
                            kind === "tag"
                              ? tagScope(collection.id)
                              : { kind, id: collection.id },
                            collection.name,
                          ),
                        )
                      }
                      style={({ pressed }) => [styles.minus, pressed && styles.pressed]}
                    >
                      <Icon name="minus" color={colors.error} />
                    </Pressable>
                  </View>
                );
              })
            )}
            {app?.downloads.message ? <Text style={styles.small}>{app.downloads.message}</Text> : null}
            {tape > 0 ? (
              <Pressable
                accessibilityRole="button"
                onPress={() => act(() => confirmRemoval({ kind: "library", id: "" }, "all downloads"))}
                style={({ pressed }) => [styles.removeAll, pressed && styles.pressed]}
              >
                <Icon name="trash" color={colors.error} />
                <Text style={styles.removeAllText}>Remove all downloads…</Text>
                <Text style={styles.small}>{formatBytes(tape)}</Text>
              </Pressable>
            ) : null}
          </>
        )}
      </ScrollView>
    </View>
  );
}

/** What the tags' row says: none yet, or what the kept ones weigh. */
function keptText(tags: number, kept: number | undefined) {
  if (tags === 0) return "No tags yet";
  const what = "Their tracks download to this phone";
  return kept != null ? `${what} · ${formatBytes(kept)} kept` : what;
}

/** What downloads to this phone by itself, and the free space it leaves. */
function AutomaticDownloads() {
  const styles = useStyles();
  const app = useApp();
  const stopped = useDownloads().autoDownloadStopped;
  if (app == null) return null;
  const margins = MARGINS.includes(app.autoDownloadMarginBytes)
    ? MARGINS
    : [...MARGINS, app.autoDownloadMarginBytes].sort((a, b) => a - b);
  return (
    <Section
      title="Automatic downloads"
      footer={stopped != null ? (
        <Text accessibilityRole="alert" style={styles.warning}>
          {`Stopped: ${formatBytes(stopped)} more would leave less than ${formatBytes(app.autoDownloadMarginBytes)} free.`}
        </Text>
      ) : undefined}
    >
      <SwitchRow
        label="Keep the whole library"
        detail={`Download every track to this phone · ${formatBytes(app.tags.libraryFiles.bytes)}`}
        value={app.autoDownloadLibrary}
        onChange={(keep) => act(() => tapeMobileClient.setAutoDownloadLibrary(keep))}
      />
      {/* The whole library is kept: a tag's choice would change nothing. */}
      {!app.autoDownloadLibrary ? (
        <StackedRow label="Keep these tags" detail={keptText(app.tags.tags.length, app.tags.keptFiles?.bytes)}>
          {app.tags.tags.length > 0 ? (
            <ToggleChips
              items={[...app.tags.tags]
                .sort((a, b) => a.name.localeCompare(b.name, undefined, { sensitivity: "base" }))
                .map((tag) => ({
                  key: tag.id,
                  label: tag.name,
                  detail: formatBytes(tag.files.bytes),
                  on: tag.autoDownload,
                  onPress: () => act(() => tapeMobileClient.setAutoDownloadTag(tag.id, !tag.autoDownload)),
                }))}
            />
          ) : null}
        </StackedRow>
      ) : null}
      <StackedRow label="Free space to leave" detail="Automatic downloads stop before less is left">
        <Segmented
          label="Free space to leave"
          options={margins.map((bytes) => ({ value: bytes, label: formatBytes(bytes) }))}
          value={app.autoDownloadMarginBytes}
          onChange={(bytes) => act(() => tapeMobileClient.setAutoDownloadMargin(bytes))}
        />
      </StackedRow>
    </Section>
  );
}

function Legend({ color, text }: { color: string; text: string }) {
  const styles = useStyles();
  return (
    <View style={styles.legendItem}>
      <View style={[styles.swatch, { backgroundColor: color }]} />
      <Text style={styles.small}>{text}</Text>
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
  bar: { backgroundColor: colors.raised, borderRadius: 5, flexDirection: "row", height: 10, overflow: "hidden" },
  tape: { backgroundColor: colors.accent },
  other: { backgroundColor: colors.faint },
  legend: { flexDirection: "row", flexWrap: "wrap", gap: 14 },
  legendItem: { alignItems: "center", flexDirection: "row", gap: 5 },
  swatch: { borderRadius: 2, height: 9, width: 9 },
  segments: { borderColor: colors.line, borderRadius: 8, borderWidth: 1, flexDirection: "row", overflow: "hidden" },
  segment: { alignItems: "center", flex: 1, paddingVertical: 8 },
  segmentOn: { backgroundColor: colors.active },
  segmentText: { color: colors.muted, fontSize: 14 },
  warning: { color: colors.warning, fontSize: 13, paddingHorizontal: 4 },
  section: { color: colors.muted, fontSize: 12, letterSpacing: 0.6, textTransform: "uppercase" },
  row: { alignItems: "center", flexDirection: "row", gap: 12, minHeight: 48 },
  rowText: { flex: 1, gap: 2, minWidth: 0 },
  text: { color: colors.text, fontSize: 15 },
  small: { color: colors.muted, fontSize: 12 },
  muted: { color: colors.secondary, fontSize: 14 },
  error: { color: colors.error, fontSize: 14 },
  minus: {
    alignItems: "center",
    borderColor: colors.error,
    borderRadius: 14,
    borderWidth: 1.3,
    height: 28,
    justifyContent: "center",
    width: 28,
  },
  removeAll: {
    alignItems: "center",
    borderTopColor: colors.line,
    borderTopWidth: 1,
    flexDirection: "row",
    gap: 10,
    marginTop: 8,
    paddingTop: 14,
  },
  removeAllText: { color: colors.error, flex: 1, fontSize: 15 },
  pressed: { opacity: 0.6 },
}));
