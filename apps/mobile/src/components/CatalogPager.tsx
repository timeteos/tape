import {
  Children,
  useEffect,
  useRef,
  useState,
  type ComponentRef,
  type ReactNode,
} from "react";
import { ScrollView, StyleSheet, View } from "react-native";

/** Horizontal catalog navigation; vertical list scrolling and the player stay independent. */
export default function CatalogPager({
  index,
  onChange,
  children,
}: {
  index: number;
  onChange: (index: number) => void;
  children: ReactNode;
}) {
  const [width, setWidth] = useState(0);
  const scroll = useRef<ComponentRef<typeof ScrollView>>(null);
  // Only a swipe is the user's choice: the scrolls made for `index` also end
  // in a momentum event, which must not choose a page in return.
  const dragged = useRef(false);
  useEffect(() => {
    scroll.current?.scrollTo({ x: index * width, animated: true });
  }, [index, width]);
  return (
    <ScrollView
      ref={scroll}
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
    </ScrollView>
  );
}
const styles = StyleSheet.create({
  pager: { flex: 1 },
});
