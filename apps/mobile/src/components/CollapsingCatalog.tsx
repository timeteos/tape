import type { ReactNode } from "react";
import { StyleSheet, View, type LayoutChangeEvent } from "react-native";
import Animated, {
  useAnimatedScrollHandler,
  useAnimatedStyle,
  type SharedValue,
} from "react-native-reanimated";
import { colors } from "./theme";

/** The height of the Library's tab row. */
export const TAB_BAR_HEIGHT = 44;

/**
 * The top of the Library: the heading (`collapsing`) and the tab row (`tabs`),
 * over its lists. The heading's height depends on what it shows: it is
 * measured, reported to `onHeight`, and given back as `height`: for each
 * `headingKey`, it is measured again whatever its height, since a heading that
 * is as high as the one before reports nothing. Each list
 * leaves `height + TAB_BAR_HEIGHT` free at its top (`TopInset`), and the
 * offset of the list on screen moves this up with its first rows: the heading
 * scrolls away, the tab row stays under the screen's header. `offsets` are
 * those of the lists, one per page of the pager, and `page` is where the
 * pager is (1.5: halfway from the second page to the third): swiping between
 * two lists moves this from the collapse of one to the collapse of the other,
 * at the pace of the swipe. Place it after the lists, in a view that clips.
 */
export function CollapsingCatalogTop({
  offsets,
  page,
  height,
  headingKey,
  onHeight,
  collapsing,
  tabs,
}: {
  offsets: SharedValue<number>[];
  page: SharedValue<number>;
  /** The heading's height, as `onHeight` last gave it. */
  height: number;
  /** What the heading is of: it is measured again when this changes. */
  headingKey: string;
  onHeight: (height: number) => void;
  collapsing: ReactNode;
  tabs: ReactNode;
}) {
  const style = useAnimatedStyle(() => {
    const position = Math.min(Math.max(page.get(), 0), offsets.length - 1);
    const from = Math.min(Math.floor(position), offsets.length - 2);
    const collapse = (list: number) =>
      Math.min(Math.max(offsets[list].get(), 0), height);
    const a = collapse(from);
    const b = collapse(from + 1);
    return { transform: [{ translateY: -(a + (b - a) * (position - from)) }] };
  });
  const measure = (event: LayoutChangeEvent) =>
    onHeight(Math.ceil(event.nativeEvent.layout.height));
  return (
    <Animated.View style={[styles.top, style]}>
      <View key={headingKey} onLayout={measure}>
        {collapsing}
      </View>
      {tabs}
    </Animated.View>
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
    left: 0,
    position: "absolute",
    right: 0,
    top: 0,
  },
});
