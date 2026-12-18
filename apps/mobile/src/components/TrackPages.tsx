import { useTargetFiles, reported } from "@/src/tape/useTarget";
import { memo, useMemo } from "react";
import { requireNativeView } from "expo";
import { Platform, processColor, type NativeSyntheticEvent, type ViewProps } from "react-native";
import { artworkUri } from "@/src/tape/artwork";
import type { TrackDataDto } from "@/src/tape/types";
import { fileMark } from "./Downloads";
import { useColors } from "./theme";

/** A row's cover, in dp: the native page draws it this big (`TrackPage.kt`). */
const ARTWORK_SIZE = 44;

export type TrackTouch = NativeSyntheticEvent<{ id: string; longPress: boolean; pageX: number; pageY: number }>;
type TrackTouchHandler = { onTrackTouch: (event: TrackTouch) => void };
/** `mark`, a character, is this device's; `onRemote` draws the selected remote player's screen instead. */
type Label = { mark: string; onRemote: boolean; id: string; title: string; subtitle: string; duration: string; remote: boolean; current: boolean; artwork: string | null };
type PageColors = { statusOnLeft: boolean; text: number; muted: number; surface: number; accent: number; accentTint: number };
const androidColor = (color: string) => Number(processColor(color)) | 0;
const NativePage = Platform.OS === "android"
  ? requireNativeView<ViewProps & TrackTouchHandler & { labels: Label[]; palette: PageColors }>("TapeMobileBridge")
  : null;

type PageProps = TrackTouchHandler & { first: number; labels: Label[]; palette: PageColors; rowHeight: number };
const Page = memo(function Page({ first, labels, palette, rowHeight, onTrackTouch }: PageProps) {
  if (!NativePage) return null;
  return (
    <NativePage labels={labels} palette={palette} onTrackTouch={onTrackTouch}
      importantForAccessibility="no-hide-descendants"
      style={{ position: "absolute", left: 0, right: 0, top: first * rowHeight, height: labels.length * rowHeight }} />
  );
}, (a, b) => a.onTrackTouch === b.onTrackTouch && a.first === b.first && a.rowHeight === b.rowHeight && a.palette === b.palette &&
  a.labels.length === b.labels.length && a.labels.every((row, i) => {
    const next = b.labels[i];
    return row.mark === next.mark && row.onRemote === next.onRemote && row.id === next.id && row.title === next.title && row.subtitle === next.subtitle && row.duration === next.duration &&
      row.remote === next.remote && row.current === next.current && row.artwork === next.artwork;
  }));

// Small display lists fit within Android's drawing limits, even for a long catalog window.
const PAGE = 16;
export default memo(function TrackPages({ data, rowHeight, currentId, onTrackTouch, statusOnLeft }: TrackTouchHandler & { statusOnLeft: boolean; data: TrackDataDto; rowHeight: number; currentId: string | null }) {
  const colors = useColors();
  const palette = useMemo(() => ({
    statusOnLeft, text: androidColor(colors.text), muted: androidColor(colors.muted), surface: androidColor(colors.surface),
    accent: androidColor(colors.accent), accentTint: androidColor(colors.accentTint),
  }), [colors, statusOnLeft]);
  const files = useTargetFiles();
  const pages = useMemo(() => {
    const groups = [];
    for (let offset = 0; offset < data.rows.length; offset += PAGE) {
      const labels = data.rows.slice(offset, offset + PAGE).map(row => ({
        // On a remote player, a file it lacks cannot be played, as `OffIcon` says elsewhere.
        mark: files == null ? fileMark[row.file] : reported(files, row.blob) ? "" : "⊘", onRemote: reported(files, row.blob) === true, id: row.id, title: row.title || "Unknown Title",
        subtitle: [row.artist, row.album].filter(Boolean).join(" · ") || "Unknown Artist",
        duration: row.durationLabel, remote: !(reported(files, row.blob) ?? row.file === "local"), current: row.id === currentId,
        artwork: artworkUri(row.artwork, ARTWORK_SIZE),
      }));
      groups.push({ first: data.visibleStart + offset, labels });
    }
    return groups;
  }, [data.visibleStart, data.rows, currentId, files]);
  return pages.map(({ first, labels }) => (
    <Page key={first} first={first} labels={labels} palette={palette} rowHeight={rowHeight} onTrackTouch={onTrackTouch} />
  ));
});
