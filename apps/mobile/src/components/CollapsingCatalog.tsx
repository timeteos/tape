import type { ReactNode } from "react";
import { View, type LayoutChangeEvent } from "react-native";
import Animated, {
  useAnimatedScrollHandler,
  useAnimatedStyle,
  useDerivedValue,
  type SharedValue,
} from "react-native-reanimated";
import { makeStyles } from "./theme";

/** The heading sits over the list's top inset and moves up with its rows. */
export function CollapsingCatalogTop({
  offset, height, onHeight, children,
}: {
  offset: SharedValue<number>;
  height: number;
  onHeight: (height: number) => void;
  children: ReactNode;
}) {
  const styles = useStyles();
  const hiddenHeight = useDerivedValue(() => Math.min(Math.max(offset.get(), 0), height));
  const style = useAnimatedStyle(() => ({
    transform: [{ translateY: -hiddenHeight.get() }],
  }));
  const measure = (event: LayoutChangeEvent) => onHeight(Math.ceil(event.nativeEvent.layout.height));
  return (
    <Animated.View pointerEvents="box-none" style={[styles.top, style]} onLayout={measure}>
      {children}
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

const useStyles = makeStyles((colors) => ({
  top: {
    backgroundColor: colors.background,
    left: 0,
    position: "absolute",
    right: 0,
    top: 0,
  },
}));
