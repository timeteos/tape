import {
  Children,
  useEffect,
  useRef,
  useState,
  type ComponentRef,
  type ReactNode,
} from "react";
import { StyleSheet, View, type ScrollView } from "react-native";
import Animated, {
  useAnimatedScrollHandler,
  type SharedValue,
} from "react-native-reanimated";

/** Horizontal catalog navigation; vertical list scrolling and the player stay independent. */
export default function CatalogPager({
  index,
  animated = true,
  onChange,
  page,
  scrollEnabled,
  children,
}: {
  index: number;
  /** Whether a change of `index` scrolls to its page; else the pager is there at once. */
  animated?: boolean;
  onChange: (index: number) => void;
  /** Receives where the pager is, in pages: 1.5 is halfway from the second to the third. */
  page: SharedValue<number>;
  /** Off while something else on a page is being dragged. */
  scrollEnabled: boolean;
  children: ReactNode;
}) {
  const [width, setWidth] = useState(0);
  const scroll = useRef<ComponentRef<typeof ScrollView>>(null);
  // Only a swipe is the user's choice: the scrolls made for `index` also end
  // in a momentum event, which must not choose a page in return.
  const dragged = useRef(false);
  // Whether the scroll of a new `index` is animated: not a reason to scroll when it changes alone.
  const animate = useRef(animated);
  useEffect(() => {
    animate.current = animated;
  }, [animated]);
  useEffect(() => {
    scroll.current?.scrollTo({ x: index * width, animated: animate.current });
  }, [index, width]);
  const onScroll = useAnimatedScrollHandler((event) => {
    if (width > 0) page.set(event.contentOffset.x / width);
  });
  return (
    <Animated.ScrollView
      ref={scroll}
      onScroll={onScroll}
      scrollEnabled={scrollEnabled}
      horizontal
      pagingEnabled
      showsHorizontalScrollIndicator={false}
      style={styles.pager}
      onLayout={(event) => setWidth(event.nativeEvent.layout.width)}
      onScrollBeginDrag={() => {
        dragged.current = true;
      }}
      onMomentumScrollEnd={(event) => {
        if (!dragged.current) return;
        dragged.current = false;
        const page = Math.round(event.nativeEvent.contentOffset.x / width);
        if (page !== index) onChange(page);
      }}
    >
      {Children.map(children, (child) => (
        <View style={{ width }}>{child}</View>
      ))}
    </Animated.ScrollView>
  );
}
const styles = StyleSheet.create({
  pager: { flex: 1 },
});
