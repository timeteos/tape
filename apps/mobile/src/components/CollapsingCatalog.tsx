import type { ReactNode } from "react";
import { StyleSheet, View } from "react-native";
import Animated, {
  useAnimatedScrollHandler,
  useAnimatedStyle,
  type SharedValue,
} from "react-native-reanimated";
import { HEADING_HEIGHT } from "./CatalogHeading";
import { PLAY_BAR_HEIGHT } from "./PlayBar";
import { colors } from "./theme";

/** The height of the Library's tab row. */
export const TAB_BAR_HEIGHT = 44;
/** What scrolls away with the catalog: the heading and the Play bar. */
export const COLLAPSING_HEIGHT = HEADING_HEIGHT + PLAY_BAR_HEIGHT;
/** The whole top of the Library, which each list leaves free at its top. */
export const CATALOG_TOP = COLLAPSING_HEIGHT + TAB_BAR_HEIGHT;

/**
 * The top of the Library: the heading, the Play bar and the tab row, over its
 * lists. Each list leaves [`CATALOG_TOP`] free at its top (`TopInset`), and
 * the offset of the list on screen moves this up with its first rows: the
 * heading and the Play bar scroll away, the tab row stays under the screen's
 * header. `offsets` are those of the lists, one per page of the pager, and
 * `page` is where the pager is (1.5: halfway from the second page to the
 * third): swiping between two lists moves this from the collapse of one to
 * the collapse of the other, at the pace of the swipe. Place it after the
 * lists, in a view that clips.
 */
export function CollapsingCatalogTop({
  offsets,
  page,
  children,
}: {
  offsets: SharedValue<number>[];
  page: SharedValue<number>;
  children: ReactNode;
}) {
  const style = useAnimatedStyle(() => {
    const position = Math.min(Math.max(page.get(), 0), offsets.length - 1);
    const from = Math.min(Math.floor(position), offsets.length - 2);
    const collapse = (list: number) =>
      Math.min(Math.max(offsets[list].get(), 0), COLLAPSING_HEIGHT);
    const a = collapse(from);
    const b = collapse(from + 1);
    return { transform: [{ translateY: -(a + (b - a) * (position - from)) }] };
  });
  return (
    <Animated.View style={[styles.top, style]}>{children}</Animated.View>
  );
}

/** The room a list leaves under [`CollapsingCatalogTop`], as its first item. */
export function TopInset({ height }: { height: number }) {
  return <View style={{ height }} />;
}

/** The handler of a list's `onScroll`: it keeps the list's offset in `offset`, on the UI thread. */
export function useOffsetScrollHandler(offset: SharedValue<number>) {
  return useAnimatedScrollHandler((event) => {
    offset.set(event.contentOffset.y);
  });
}

const styles = StyleSheet.create({
  top: {
    backgroundColor: colors.background,
    height: CATALOG_TOP,
    left: 0,
    position: "absolute",
    right: 0,
    top: 0,
  },
});
