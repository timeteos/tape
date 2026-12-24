import type { ImperativeRouter } from "expo-router";
import { Alert, AppState, PermissionsAndroid, Platform } from "react-native";
import type { Radio, ShareSourceDto } from "tape-mobile-bridge";

import { tapeMobileClient } from "./client";
import { isShareCodeFromApple } from "./shareCode";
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
 * The attempt to start sharing under way: what it asks the user can last. A
 * newer one, or leaving the screen, supersedes it, and it stops there.
 */
let attempt = 0;

/** The receive screen goes away: a code asked for there starts nothing any more. */
export function cancelReceive() {
  attempt += 1;
}

/**
 * Asks once for what Android wants before a direct connection, and says
 * whether one is possible. Sharing on a common network works without it.
 */
async function askForDirectWifi(): Promise<boolean> {
  if (Platform.OS !== "android" || Platform.Version < 29) return false;
  const { NEARBY_WIFI_DEVICES, ACCESS_COARSE_LOCATION, ACCESS_FINE_LOCATION } = PermissionsAndroid.PERMISSIONS;
  if (Platform.Version >= 33) {
    return await PermissionsAndroid.request(NEARBY_WIFI_DEVICES) === PermissionsAndroid.RESULTS.GRANTED;
  }
  // Android 12 can ignore a request for fine location alone. Approximate
  // access by itself still doesn't allow Wi-Fi Direct.
  const answers = await PermissionsAndroid.requestMultiple([ACCESS_COARSE_LOCATION, ACCESS_FINE_LOCATION]);
  return answers[ACCESS_FINE_LOCATION] === PermissionsAndroid.RESULTS.GRANTED;
}

/**
 * Shows the system's screen that turns `radio` on, until the user is back.
 * Beside Tape (split screen) it only takes the focus. An event from before
 * Tape was left is not the return.
 */
function visitRadioScreen(radio: Radio): Promise<void> {
  return new Promise((resolve, reject) => {
    let left = false;
    const leave = () => { left = true; };
    const back = () => {
      if (!left) return;
      stop();
      resolve();
    };
    const subscriptions = [
      AppState.addEventListener("change", (next) => (next === "active" ? back() : leave())),
      AppState.addEventListener("blur", leave),
      AppState.addEventListener("focus", back),
    ];
    const stop = () => subscriptions.forEach((subscription) => subscription.remove());
    try {
      tapeMobileClient.showRadioScreen(radio);
    } catch (error) {
      stop();
      reject(error);
    }
  });
}

/** Whether it is on, once it is done turning on. One the device does not have is not waited for: the core says what fails. */
async function isOn(radio: Radio): Promise<boolean> {
  for (let tries = 0; tries < 50 && tapeMobileClient.radioState(radio) === "turningOn"; tries++) {
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
  return tapeMobileClient.radioState(radio) !== "off";
}

/** Whether `radio` is on in the end: off, the user is asked to turn it on, after `why` where the system's screen does not tell. */
async function turnOn(radio: Radio, mine: number, why?: { title: string; text: string }): Promise<boolean> {
  if (await isOn(radio)) return true;
  if (mine !== attempt) return false;
  if (why != null) {
    const agreed = await new Promise<boolean>((resolve) => {
      Alert.alert(why.title, why.text, [
        { text: "Cancel", style: "cancel", onPress: () => resolve(false) },
        { text: "Turn on", onPress: () => resolve(true) },
      ], { cancelable: true, onDismiss: () => resolve(false) });
    });
    if (!agreed || mine !== attempt) return false;
  }
  await visitRadioScreen(radio);
  return isOn(radio);
}

/** Android: sharing needs Wi-Fi on, connected or not. iOS asks for it itself. */
async function wifiOn(mine: number): Promise<boolean> {
  return Platform.OS !== "android" || turnOn("wifi", mine, {
    title: "Turn on Wi-Fi?",
    text: "Tape uses it to reach the other device. You don't need to be connected to a network.",
  });
}

/** Invites another device to receive this music, on the share screen. */
export async function sendMusic(router: ImperativeRouter, source: ShareSourceDto, id: string) {
  const mine = ++attempt;
  if (!(await sharing())) {
    if (!(await wifiOn(mine)) || mine !== attempt) return;
    await askForDirectWifi();
    if (mine !== attempt) return;
    await tapeMobileClient.dispatchLibrary({ kind: "shareSend", source, id });
  }
  router.push({ pathname: "/share", params: { mode: "send" } });
}

/** Opens the share screen to scan or type a sender's code. */
export async function receiveMusic(router: ImperativeRouter) {
  const mine = ++attempt;
  if (!(await sharing()) && !(await wifiOn(mine))) return;
  if (mine !== attempt) return;
  router.push({ pathname: "/share", params: { mode: "receive" } });
}

/** Connects to the sender whose code this is. Throws what to turn on, if the user did not. */
export async function receiveFrom(code: string) {
  const mine = ++attempt;
  if (!(await wifiOn(mine))) throw new Error("Turn on Wi-Fi to receive music.");
  if (mine !== attempt) return;
  const direct = await askForDirectWifi();
  if (mine !== attempt) return;
  if (direct && isShareCodeFromApple(code)) await bluetoothOn(mine);
  if (mine !== attempt) return;
  await tapeMobileClient.dispatchLibrary({ kind: "shareReceive", code });
}

/**
 * For a direct connection, to tell an iPhone or iPad that this device's Wi-Fi
 * network is open. Without the permission, only a common network remains.
 */
async function bluetoothOn(mine: number) {
  const android = Number(Platform.Version);
  if (android >= 31) {
    const { BLUETOOTH_SCAN, BLUETOOTH_CONNECT } = PermissionsAndroid.PERMISSIONS;
    const answers = await PermissionsAndroid.requestMultiple([BLUETOOTH_SCAN, BLUETOOTH_CONNECT]);
    if (Object.values(answers).some((answer) => answer !== PermissionsAndroid.RESULTS.GRANTED)) return;
    if (mine !== attempt) return;
  }
  if (!(await turnOn("bluetooth", mine))) throw new Error("Turn on Bluetooth to receive from an iPhone or iPad.");
  // Before Android 12, a Bluetooth search finds nothing without it, and does not say so.
  if (android < 31 && mine === attempt && !(await turnOn("location", mine, {
    title: "Turn on Location?",
    text: "This version of Android needs it to find an iPhone or iPad over Bluetooth.",
  }))) {
    throw new Error("Turn on Location to receive from an iPhone or iPad.");
  }
}

/** Ends the sharing as it stands now, as the user leaves its screen. */
export async function endShare() {
  const asked = currentApp()?.status.share?.kind === "preview";
  await tapeMobileClient.dispatchLibrary({ kind: asked ? "shareDecline" : "shareClose" });
}
