import type { ColorValue } from "react-native";
import { SvgXml } from "react-native-svg";

// Both platforms render these files. Do not copy paths into JSX.
const icons = {
  warning: require("../../../../assets/icons/warning.svg") as string,
  chevron: require("../../../../assets/icons/chevron_right.svg") as string,
  tag: require("../../../../assets/icons/tag.svg") as string,
  play: require("../../../../assets/icons/player_play.svg") as string,
  pause: require("../../../../assets/icons/player_pause.svg") as string,
  next: require("../../../../assets/icons/player_next.svg") as string,
  previous: require("../../../../assets/icons/player_previous.svg") as string,
  shuffle: require("../../../../assets/icons/shuffle.svg") as string,
  download: require("../../../../assets/icons/arrow_down.svg") as string,
  sort: require("../../../../assets/icons/arrow_up_down.svg") as string,
  check: require("../../../../assets/icons/check.svg") as string,
  plus: require("../../../../assets/icons/plus.svg") as string,
  close: require("../../../../assets/icons/close.svg") as string,
  person: require("../../../../assets/icons/person.svg") as string,
  library: require("../../../../assets/icons/book_copy.svg") as string,
  music: require("../../../../assets/icons/list_music.svg") as string,
  search: require("../../../../assets/icons/magnifying_glass.svg") as string,
  settings: require("../../../../assets/icons/settings.svg") as string,
} as const;

export type SharedIconName = keyof typeof icons;

export default function SharedIcon({
  name,
  size = 20,
  color = "#F4F7F5",
}: {
  name: SharedIconName;
  size?: number;
  color?: ColorValue;
}) {
  return <SvgXml xml={icons[name]} width={size} height={size} color={color} />;
}
