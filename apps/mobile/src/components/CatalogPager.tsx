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
      onMomentumScrollEnd={(event) => {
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
