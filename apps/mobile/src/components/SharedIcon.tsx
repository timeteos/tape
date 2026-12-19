import React from "react";
import type { ColorValue } from "react-native";
import { parse, SvgAst } from "react-native-svg";
import { useColors } from "./theme";

// Both platforms render these files. Do not copy paths into JSX.
const icons = {
  warning: require("../../../../assets/icons/warning.svg") as string,
  circleAlert: require("../../../../assets/icons/circle_alert.svg") as string,
  info: require("../../../../assets/icons/circle_info.svg") as string,
  chevron: require("../../../../assets/icons/chevron_right.svg") as string,
  chevronLeft: require("../../../../assets/icons/chevron_left.svg") as string,
  chevronDown: require("../../../../assets/icons/chevron_down.svg") as string,
  playing: require("../../../../assets/icons/audio_on.svg") as string,
  tag: require("../../../../assets/icons/hash.svg") as string,
  play: require("../../../../assets/icons/player_play.svg") as string,
  pause: require("../../../../assets/icons/player_pause.svg") as string,
  next: require("../../../../assets/icons/player_next.svg") as string,
  previous: require("../../../../assets/icons/player_previous.svg") as string,
  repeat: require("../../../../assets/icons/repeat.svg") as string,
  repeatOne: require("../../../../assets/icons/repeat_one.svg") as string,
  shuffle: require("../../../../assets/icons/shuffle.svg") as string,
  download: require("../../../../assets/icons/arrow_down.svg") as string,
  folderOpen: require("../../../../assets/icons/folder_open.svg") as string,
  sliders:require("../../../../assets/icons/sliders.svg") as string,
  check: require("../../../../assets/icons/check.svg") as string,
  plus: require("../../../../assets/icons/plus.svg") as string,
  pencil: require("../../../../assets/icons/pencil.svg") as string,
  close: require("../../../../assets/icons/close.svg") as string,
  person: require("../../../../assets/icons/person.svg") as string,
  library: require("../../../../assets/icons/record_stack.svg") as string,
  queue: require("../../../../assets/icons/list_play.svg") as string,
  queueLast: require("../../../../assets/icons/list_play_end.svg") as string,
  speaker: require("../../../../assets/icons/speaker.svg") as string,
  broadcast: require("../../../../assets/icons/broadcast.svg") as string,
  waveform: require("../../../../assets/icons/waveform.svg") as string,
  search: require("../../../../assets/icons/magnifying_glass.svg") as string,
  settings: require("../../../../assets/icons/settings.svg") as string,
  back: require("../../../../assets/icons/chevron_left.svg") as string,
  leave: require("../../../../assets/icons/log_out.svg") as string,
  devices: require("../../../../assets/icons/monitor_smartphone.svg") as string,
  monitor: require("../../../../assets/icons/monitor.svg") as string,
  monitorHalf: require("../../../../assets/icons/monitor_half.svg") as string,
  storage: require("../../../../assets/icons/tray_down.svg") as string,
  listening: require("../../../../assets/icons/chart_bar.svg") as string,
  ranking: require("../../../../assets/icons/trophy.svg") as string,
  appearance: require("../../../../assets/icons/contrast.svg") as string,
  notifications: require("../../../../assets/icons/message_lines.svg") as string,
  osApple: require("../../../../assets/icons/os_apple.svg") as string,
  osLinux: require("../../../../assets/icons/os_linux.svg") as string,
  osWindows: require("../../../../assets/icons/os_windows.svg") as string,
  osAndroid: require("../../../../assets/icons/os_android.svg") as string,
} as const;

export type SharedIconName = keyof typeof icons;

const parsedIcons = new Map<SharedIconName, ReturnType<typeof parse>>();

function getIconAst(name: SharedIconName) {
  let ast = parsedIcons.get(name);
  if (ast === undefined) {
    ast = parse(icons[name]);
    parsedIcons.set(name, ast);
  }
  return ast;
}

const SharedIcon = React.memo(function SharedIcon({
  name,
  size = 20,
  color,
}: {
  name: SharedIconName;
  size?: number;
  color?: ColorValue;
}) {
  const colors = useColors();
  const ast = getIconAst(name);
  return <SvgAst ast={ast} override={{ width: size, height: size, color: color ?? colors.text }} />;
});

export default SharedIcon;
