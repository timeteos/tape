import { useRemote, useRemoteTagCount } from "@/src/tape/useTarget";
import { useDevices } from "@/src/tape/useAppSnapshot";
import { useState, type ReactNode } from "react";
import { Image, Pressable, useWindowDimensions, View } from "react-native";
import { Text } from "./Text";
import { CollectionSummary } from "./Downloads";
import { GUTTER } from "./ScreenHeader";
import SharedIcon from "./SharedIcon";
import { artworkUri } from "@/src/tape/artwork";
import { tagScope } from "@/src/tape/client";
import type { TagDto } from "@/src/tape/types";
import { makeStyles, useColors } from "./theme";

/** An album's or a tag's picture takes this share of the screen's width, centered. */
export const COVER_SHARE = 0.6;
/** The description shows this many lines until it is opened. */
const DESCRIPTION_LINES = 4;

/**
 * What a listing of tracks is, under the screen's header that names it, in
 * the style of an album's page: centered, with its picture at `COVER_SHARE`
 * of the screen's width, then its facts. For one tag, its picture, its whole
 * description (the first lines, then "more") and how much of it is on
 * this phone (and "Kept" when the phone downloads it by itself); for All music or
 * several tags, only the facts. `children` (the Play bar) goes under it.
 *
 * Its height depends on what it shows: whoever places it measures it. It is
 * placed over a list, whose swipes it lets through: only its buttons take
 * touches (`CollapsingCatalogTop`).
 */
export default function CatalogHeading({
  facts,
  tag,
  children,
}: {
  /** The counts: "4905 songs · 344h 31m · 103 MB on this phone". */
  facts: string;
  /** The one tag the Library shows, when it shows only one. */
  tag: TagDto | null;
  children?: ReactNode;
}) {
  const colors = useColors();
  const styles = useStyles();
  const { width } = useWindowDimensions();
  const size = Math.round(width * COVER_SHARE);
  const cover = artworkUri(tag?.artwork, size);
  const reported = useRemoteTagCount(tag?.id);
  const devices = useDevices();
  const remote = useRemote();
  return (
    <View pointerEvents="box-none">
      <View pointerEvents="box-none" style={styles.top}>
        {cover ? (
          <Image
            accessibilityIgnoresInvertColors
            source={{ uri: cover }}
            style={[styles.picture, styles.inert, { width: size, height: size }]}
          />
        ) : null}
        {tag?.description ? <Description key={tag.id} text={tag.description} /> : null}
        <Text maxFontSizeMultiplier={1.3} style={[styles.facts, styles.inert]}>
          {facts}
        </Text>
        {tag && reported != null ? (
          <Text style={styles.facts}>{reported}/{tag.files.tracks} on {devices.find(d => d.id === remote?.device)?.name ?? "Remote player"}</Text>
        ) : tag ? (
          <View pointerEvents="box-none" style={styles.download}>
            {/* Told, not acted on: the tag's menu (the "…") downloads. */}
            <CollectionSummary files={tag.files} scope={tagScope(tag.id)} />
            {tag.autoDownload ? (
              <View style={[styles.kept, styles.inert]}>
                <SharedIcon name="download" size={12} color={colors.accent} />
                <Text style={styles.keptText}>Kept</Text>
              </View>
            ) : null}
          </View>
        ) : null}
      </View>
      {children}
    </View>
  );
}

/**
 * A tag's description: all of it, wrapping, cut after a few lines with a
 * "more" button. The text takes no touch, so that a swipe on it scrolls the
 * list; the button is the only part that does.
 */
function Description({ text }: { text: string }) {
  const styles = useStyles();
  const [open, setOpen] = useState(false);
  const [long, setLong] = useState(false);
  return (
    <View pointerEvents="box-none" style={styles.description}>
      <Text
        maxFontSizeMultiplier={1.3}
        numberOfLines={open ? undefined : DESCRIPTION_LINES}
        style={[styles.descriptionText, styles.inert]}
      >
        {text}
      </Text>
      {/* The same text uncut, unseen: a text that is cut reports only the lines it shows. */}
      <Text
        accessibilityElementsHidden
        importantForAccessibility="no-hide-descendants"
        maxFontSizeMultiplier={1.3}
        onTextLayout={(event) => setLong(event.nativeEvent.lines.length > DESCRIPTION_LINES)}
        style={[styles.descriptionText, styles.measure, styles.inert]}
      >
        {text}
      </Text>
      {long ? (
        <Pressable
          accessibilityRole="button"
          accessibilityLabel={open ? "Show fewer lines of the description" : "Show the whole description"}
          accessibilityState={{ expanded: open }}
          hitSlop={8}
          onPress={() => setOpen((was) => !was)}
          style={styles.moreButton}
        >
          <Text style={styles.more}>{open ? "less" : "more"}</Text>
        </Pressable>
      ) : null}
    </View>
  );
}

const useStyles = makeStyles((colors) => ({
  top: { alignItems: "center", gap: 12, paddingBottom: 4, paddingHorizontal: GUTTER, paddingTop: 8 },
  picture: { backgroundColor: colors.raised, borderRadius: 10 },
  facts: { color: colors.secondary, fontSize: 13, textAlign: "center" },
  description: { alignItems: "center", alignSelf: "stretch", gap: 2 },
  measure: { left: 0, opacity: 0, position: "absolute", right: 0, top: 0 },
  descriptionText: { color: colors.secondary, fontSize: 14, lineHeight: 19, textAlign: "center" },
  more: { color: colors.accent, fontSize: 13, fontWeight: "600" },
  moreButton: { paddingVertical: 4 },
  // Takes no touch: it falls to the list under the heading, which scrolls.
  inert: { pointerEvents: "none" },
  download: { alignItems: "center", flexDirection: "row", gap: 14 },
  kept: { alignItems: "center", flexDirection: "row", gap: 4 },
  keptText: { color: colors.accent, fontSize: 12 },
}));
