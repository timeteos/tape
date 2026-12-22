import type { ImperativeRouter } from "expo-router";
import { PermissionsAndroid, Platform } from "react-native";
import type { ShareSourceDto } from "tape-mobile-bridge";

import { tapeMobileClient } from "./client";
import type { ShareDto } from "./types";
import { currentApp } from "./useAppSnapshot";

/** Sharing is over: its outcome is shown until dismissed. */
export function shareEnded(share: ShareDto): boolean {
  switch (share.kind) {
    case "sent":
    case "received":
    case "declined":
    case "sameLibrary":
    case "failed":
      return true;
    default:
      return false;
  }
}

/** Whether music is being shared now; an outcome left from before is dismissed. */
async function sharing(): Promise<boolean> {
  const share = currentApp()?.status.share;
  if (share == null) return false;
  if (!shareEnded(share)) return true;
  await tapeMobileClient.dispatchLibrary({ kind: "shareClose" });
  return false;
}

// The router is the caller's (`useRouter`): the global one throws once Android
// has recreated the activity, unbound by the old root after the new one mounts.

/**
 * Asks once for what Android wants before a direct connection. Sharing on a
 * common network works without it.
 */
async function askForDirectWifi() {
  if (Platform.OS !== "android" || Platform.Version < 29) return;
  await PermissionsAndroid.request(Platform.Version >= 33
    ? PermissionsAndroid.PERMISSIONS.NEARBY_WIFI_DEVICES
    : PermissionsAndroid.PERMISSIONS.ACCESS_FINE_LOCATION);
}

/** Invites another device to receive this music, on the share screen. */
export async function sendMusic(router: ImperativeRouter, source: ShareSourceDto, id: string) {
  if (!(await sharing())) {
    await askForDirectWifi();
    await tapeMobileClient.dispatchLibrary({ kind: "shareSend", source, id });
  }
  router.push({ pathname: "/share", params: { mode: "send" } });
}

/** Opens the share screen to scan or type a sender's code. */
export async function receiveMusic(router: ImperativeRouter) {
  await sharing();
  router.push({ pathname: "/share", params: { mode: "receive" } });
}

/** Connects to the sender whose code this is. */
export async function receiveFrom(code: string) {
  await askForDirectWifi();
  // To tell an iPhone or iPad that this device's Wi-Fi network is open.
  if (Platform.OS === "android" && Platform.Version >= 31) {
    const { BLUETOOTH_SCAN, BLUETOOTH_CONNECT } = PermissionsAndroid.PERMISSIONS;
    await PermissionsAndroid.requestMultiple([BLUETOOTH_SCAN, BLUETOOTH_CONNECT]);
  }
  await tapeMobileClient.dispatchLibrary({ kind: "shareReceive", code });
}

/** Ends the sharing as it stands now, as the user leaves its screen. */
export async function endShare() {
  const asked = currentApp()?.status.share?.kind === "preview";
  await tapeMobileClient.dispatchLibrary({ kind: asked ? "shareDecline" : "shareClose" });
}
