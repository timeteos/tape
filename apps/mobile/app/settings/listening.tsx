import { useEffect, useMemo, useState } from "react";
import { useRouter } from "expo-router";
import { ActivityIndicator, Pressable, ScrollView, View } from "react-native";
import { Text } from "@/src/components/Text";
import { useSafeAreaInsets } from "react-native-safe-area-context";
import { SheetPull, useSettingsSheet } from "@/src/components/SettingsSheet";

import SharedIcon from "@/src/components/SharedIcon";
import { tapeMobileClient } from "@/src/tape/client";
import { plural } from "@/src/tape/format";
import type { ListeningStatsDto, StatsEntryDto, StatsPeriodDto } from "@/src/tape/types";
import { errorMessage } from "@/src/tape/useAppSnapshot";
import { fonts, makeStyles, useColors } from "@/src/components/theme";

const PERIODS: { period: StatsPeriodDto; label: string }[] = [
  { period: "week", label: "Week" },
  { period: "month", label: "Month" },
  { period: "year", label: "Year" },
  { period: "allTime", label: "All time" },
];
const WEEKDAYS = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const BAR_HEIGHT = 96;

/** "1 h 05 min", "12 min", "40 s". */
function duration(seconds: number) {
  if (seconds >= 3600) {
    return `${Math.floor(seconds / 3600)} h ${String(Math.floor(seconds / 60) % 60).padStart(2, "0")} min`;
  }
  return seconds >= 60 ? `${Math.floor(seconds / 60)} min` : `${seconds} s`;
}

/** What this phone's listening says for a period, from the library's play history. */
export default function ListeningScreen() {
  const colors = useColors();
  const styles = useStyles();
  const router = useRouter();
  const insets = useSafeAreaInsets();
  const sheet = useSettingsSheet();
  const [period, setPeriod] = useState<StatsPeriodDto>("week");
  const [back, setBack] = useState(0);
  const [stats, setStats] = useState<ListeningStatsDto | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);

  useEffect(() => {
    let current = true;
    // eslint-disable-next-line react-hooks/set-state-in-effect
    setLoading(true);
    tapeMobileClient.listeningStats(period, back).then(
      (next) => {
        if (!current) return;
        setStats(next);
        setError(null);
        setLoading(false);
      },
      (failure) => {
        if (!current) return;
        setError(errorMessage(failure));
        setLoading(false);
      },
    );
    return () => {
      current = false;
    };
  }, [period, back]);

  const choose = (next: StatsPeriodDto) => {
    setPeriod(next);
    setBack(0);
  };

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
            <SharedIcon name="chevronLeft" size={20} />
            <Text style={styles.backText}>Settings</Text>
          </Pressable>
        </View>
      </SheetPull>
      <ScrollView {...sheet.scroll} contentContainerStyle={[styles.content, { paddingBottom: 40 + insets.bottom }]}>
        <Text accessibilityRole="header" style={styles.title}>Listening</Text>
        <View accessibilityRole="tablist" style={styles.segments}>
          {PERIODS.map((option) => (
            <Pressable
              key={option.period}
              accessibilityRole="tab"
              accessibilityLabel={option.label}
              accessibilityState={{ selected: option.period === period }}
              onPress={() => choose(option.period)}
              style={[styles.segment, option.period === period && styles.segmentOn]}
            >
              <Text style={[styles.segmentText, option.period === period && styles.text]}>{option.label}</Text>
            </Pressable>
          ))}
        </View>

        {stats ? (
          <View style={styles.navigation}>
            {period !== "allTime" ? (
              <Pressable
                accessibilityRole="button"
                accessibilityLabel={`Previous ${periodNoun(period)}`}
                hitSlop={8}
                // From the period asked for, not the last one loaded.
                onPress={() => setBack((value) => value + 1)}
                style={({ pressed }) => [styles.step, pressed && styles.pressed]}
              >
                <SharedIcon name="chevronLeft" size={20} />
              </Pressable>
            ) : null}
            <Text accessibilityLiveRegion="polite" numberOfLines={1} style={styles.period}>{stats.title}</Text>
            {period !== "allTime" ? (
              <Pressable
                accessibilityRole="button"
                accessibilityLabel={`Next ${periodNoun(period)}`}
                accessibilityState={{ disabled: back === 0 }}
                disabled={back === 0}
                hitSlop={8}
                onPress={() => setBack((value) => Math.max(0, value - 1))}
                style={({ pressed }) => [styles.step, back === 0 && styles.disabled, pressed && styles.pressed]}
              >
                <SharedIcon name="chevron" size={20} />
              </Pressable>
            ) : null}
          </View>
        ) : null}

        {error ? <Text accessibilityRole="alert" style={styles.error}>{error}</Text> : null}
        {stats == null ? (
          error ? null : <ActivityIndicator accessibilityLabel="Loading" color={colors.text} />
        ) : (
          <View style={loading && styles.stale}>
            <Statistics key={`${stats.period}:${stats.back}`} stats={stats} />
          </View>
        )}
      </ScrollView>
    </View>
  );
}

const periodNoun = (period: StatsPeriodDto) => (period === "allTime" ? "period" : period);

function Statistics({ stats }: { stats: ListeningStatsDto }) {
  const styles = useStyles();
  const { totals } = stats;
  if (totals.seconds === 0 && totals.listens === 0) {
    return <Text style={styles.muted}>No listening in this period.</Text>;
  }
  const comparison =
    stats.previousSeconds != null && stats.previousSeconds > 0
      ? `${totals.seconds >= stats.previousSeconds ? "+" : ""}${Math.round(
          (totals.seconds / stats.previousSeconds - 1) * 100,
        )}% vs ${stats.previousLabel}`
      : "";
  const share = totals.libraryTracks > 0 ? Math.floor((totals.tracks * 100) / totals.libraryTracks) : 0;
  const cards: { label: string; value: string; detail: string }[] = [
    { label: "Listening time", value: duration(totals.seconds), detail: comparison },
    { label: "Listens", value: String(totals.listens), detail: "" },
    { label: "Tracks played", value: String(totals.tracks), detail: `${share}% of the library` },
    {
      label: "Days with music",
      value: stats.daysInPeriod != null ? `${totals.days} / ${stats.daysInPeriod}` : String(totals.days),
      detail: "",
    },
  ];
  const perDay = stats.period === "week" || stats.period === "month";

  return (
    <View style={styles.sections}>
      <View style={styles.cards}>
        {cards.map((card) => (
          <View key={card.label} accessible accessibilityLabel={[card.label, card.value, card.detail].filter(Boolean).join(", ")} style={[styles.card, styles.totalCard]}>
            <Text style={styles.cardTitle}>{card.label}</Text>
            <Text style={styles.value}>{card.value}</Text>
            {card.detail ? <Text style={styles.small}>{card.detail}</Text> : null}
          </View>
        ))}
      </View>
      <BarChart
        title={perDay ? "Listening time per day" : "Listening time per month"}
        buckets={totals.buckets}
      />
      <Ranking title="Top artists" entries={totals.artists} unit="listen" />
      <Ranking title="Top albums" entries={totals.albums} unit="listen" />
      <Ranking title="Top tracks" entries={totals.topTracks} unit="listen" />
      <Heatmap hours={totals.hours} />
      <Ranking title="On which device" entries={totals.devices} time />
    </View>
  );
}

function BarChart({ title, buckets }: { title: string; buckets: StatsEntryDto[] }) {
  const styles = useStyles();
  const [selected, setSelected] = useState<number | null>(null);
  const max = Math.max(1, ...buckets.map((bucket) => bucket.value));
  const every = Math.max(1, Math.ceil(buckets.length / 6));
  const shown = selected != null ? buckets[selected] : null;
  return (
    <View style={styles.card}>
      <Text accessibilityRole="header" style={styles.cardTitle}>{title}</Text>
      <Text accessibilityLiveRegion="polite" style={styles.small}>
        {shown ? `${shown.name} · ${duration(shown.value)}` : `Peak ${duration(max)}`}
      </Text>
      <View style={styles.bars}>
        {buckets.map((bucket, index) => (
          <Pressable
            key={`${index}-${bucket.name}`}
            accessibilityRole="button"
            accessibilityLabel={`${bucket.name}, ${duration(bucket.value)}`}
            accessibilityState={{ selected: selected === index }}
            onPress={() => setSelected(selected === index ? null : index)}
            style={styles.barSlot}
          >
            <View
              style={[
                styles.bar,
                { height: Math.max(bucket.value > 0 ? 2 : 0, (BAR_HEIGHT * bucket.value) / max) },
                selected != null && selected !== index && styles.barDim,
              ]}
            />
          </Pressable>
        ))}
      </View>
      <View style={styles.axis} importantForAccessibility="no-hide-descendants" accessibilityElementsHidden>
        {buckets.map((bucket, index) => (
          <View key={`${index}-${bucket.name}`} style={styles.axisSlot}>
            {index % every === 0 ? (
              <Text
                numberOfLines={1}
                // The first and last labels stay inside the card.
                style={[
                  styles.axisLabel,
                  index === 0 && styles.axisFirst,
                  index === buckets.length - 1 && index !== 0 && styles.axisLast,
                ]}
              >
                {bucket.detail}
              </Text>
            ) : null}
          </View>
        ))}
      </View>
    </View>
  );
}

function Ranking({
  title,
  entries,
  time = false,
  unit = "listen",
}: {
  title: string;
  entries: StatsEntryDto[];
  time?: boolean;
  unit?: string;
}) {
  const styles = useStyles();
  const max = Math.max(1, ...entries.map((entry) => entry.value));
  return (
    <View style={styles.card}>
      <Text accessibilityRole="header" style={styles.cardTitle}>{title}</Text>
      {entries.length === 0 ? <Text style={styles.small}>Nothing yet.</Text> : null}
      {entries.map((entry, index) => {
        const value = time ? duration(entry.value) : String(entry.value);
        return (
          <View
            key={`${index}-${entry.name}`}
            accessible
            accessibilityLabel={[entry.name || "Unknown", entry.detail, time ? value : plural(entry.value, unit)]
              .filter(Boolean)
              .join(", ")}
            style={styles.entry}
          >
            <View style={styles.entryHead}>
              <Text numberOfLines={1} style={styles.entryName}>{entry.name || "Unknown"}</Text>
              <Text style={styles.entryValue}>{value}</Text>
            </View>
            {entry.detail ? <Text numberOfLines={1} style={styles.small}>{entry.detail}</Text> : null}
            <View style={styles.track}>
              <View style={[styles.fill, { width: `${(100 * entry.value) / max}%` }]} />
            </View>
          </View>
        );
      })}
    </View>
  );
}

/** Seconds listened per weekday (Monday first) and hour. */
function Heatmap({ hours }: { hours: number[] }) {
  const colors = useColors();
  const styles = useStyles();
  const [selected, setSelected] = useState<number | null>(null);
  const max = Math.max(1, ...hours);
  const busiest = useMemo(() => {
    let best = -1;
    hours.forEach((value, index) => {
      if (value > 0 && (best < 0 || value > hours[best])) best = index;
    });
    return best;
  }, [hours]);
  const slot = (index: number) => `${WEEKDAYS[Math.floor(index / 24)]} ${index % 24}:00–${(index % 24) + 1}:00`;
  const summary =
    selected != null
      ? `${slot(selected)} · ${duration(hours[selected] ?? 0)}`
      : busiest >= 0
        ? `Busiest: ${slot(busiest)}`
        : "";
  return (
    <View style={styles.card}>
      <Text accessibilityRole="header" style={styles.cardTitle}>When you listen</Text>
      <Text accessibilityLiveRegion="polite" style={styles.small}>{summary}</Text>
      {/* Its 168 cells are for sight; the busiest slot above says it. */}
      <View importantForAccessibility="no-hide-descendants" accessibilityElementsHidden style={styles.heat}>
        {WEEKDAYS.map((day, dayIndex) => (
          <View key={day} style={styles.heatRow}>
            <Text style={styles.heatDay}>{day}</Text>
            {Array.from({ length: 24 }, (_, hour) => {
              const index = dayIndex * 24 + hour;
              const value = hours[index] ?? 0;
              return (
                <Pressable
                  key={hour}
                  onPress={() => setSelected(selected === index ? null : index)}
                  style={[
                    styles.heatCell,
                    { backgroundColor: colors.accent, opacity: 0.08 + (0.92 * value) / max },
                    selected === index && styles.heatSelected,
                  ]}
                />
              );
            })}
          </View>
        ))}
        <View style={styles.heatScale}>
          {["0h", "6h", "12h", "18h", "24h"].map((label) => (
            <Text key={label} style={styles.axisLabelStatic}>{label}</Text>
          ))}
        </View>
      </View>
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
  segments: { borderColor: colors.line, borderRadius: 8, borderWidth: 1, flexDirection: "row", overflow: "hidden" },
  segment: { alignItems: "center", flex: 1, paddingVertical: 8 },
  segmentOn: { backgroundColor: colors.active },
  segmentText: { color: colors.muted, fontSize: 14 },
  text: { color: colors.text },
  navigation: { alignItems: "center", flexDirection: "row", gap: 8, justifyContent: "center" },
  step: { alignItems: "center", height: 40, justifyContent: "center", width: 40 },
  period: { color: colors.secondary, flexShrink: 1, fontSize: 15, textAlign: "center" },
  sections: { gap: 12 },
  cards: { flexDirection: "row", flexWrap: "wrap", gap: 12 },
  card: {
    backgroundColor: colors.surface,
    borderColor: colors.line,
    borderRadius: 10,
    borderWidth: 1,
    gap: 8,
    padding: 12,
  },
  totalCard: { flexBasis: "47%", flexGrow: 1, gap: 4 },
  cardTitle: { color: colors.secondary, fontSize: 12 },
  value: { color: colors.text, fontSize: 22, fontWeight: "600" },
  small: { color: colors.muted, fontSize: 12 },
  muted: { color: colors.secondary, fontSize: 14 },
  error: { color: colors.error, fontSize: 14 },
  bars: { alignItems: "flex-end", flexDirection: "row", gap: 2, height: BAR_HEIGHT },
  barSlot: { flex: 1, height: BAR_HEIGHT, justifyContent: "flex-end" },
  bar: { backgroundColor: colors.accent, borderTopLeftRadius: 2, borderTopRightRadius: 2 },
  barDim: { opacity: 0.4 },
  axis: { flexDirection: "row", gap: 2, height: 16 },
  axisSlot: { flex: 1 },
  axisLabel: {
    color: colors.muted,
    fontSize: 10,
    left: "50%",
    marginLeft: -24,
    position: "absolute",
    textAlign: "center",
    width: 48,
  },
  axisFirst: { left: 0, marginLeft: 0, textAlign: "left" },
  axisLast: { left: undefined, marginLeft: 0, right: 0, textAlign: "right" },
  entry: { gap: 4 },
  entryHead: { flexDirection: "row", gap: 8, justifyContent: "space-between" },
  entryName: { color: colors.text, flex: 1, fontSize: 14 },
  entryValue: { color: colors.secondary, fontSize: 13, fontFamily: fonts.mono, fontVariant: ["tabular-nums"] },
  track: { backgroundColor: colors.raised, height: 3 },
  fill: { backgroundColor: colors.accent, height: 3 },
  heat: { gap: 3 },
  heatRow: { alignItems: "center", flexDirection: "row", gap: 2 },
  heatDay: { color: colors.muted, fontSize: 10, width: 28 },
  heatCell: { borderRadius: 2, flex: 1, height: 14 },
  heatSelected: { borderColor: colors.text, borderWidth: 1 },
  heatScale: { flexDirection: "row", justifyContent: "space-between", paddingLeft: 30 },
  axisLabelStatic: { color: colors.muted, fontSize: 10 },
  stale: { opacity: 0.5 },
  disabled: { opacity: 0.3 },
  pressed: { opacity: 0.6 },
}));
