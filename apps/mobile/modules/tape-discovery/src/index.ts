import { requireNativeModule } from "expo";
import type { EventSubscription } from "expo-modules-core";

const TapeDiscoveryModule = requireNativeModule("TapeDiscovery");

export interface DiscoveredPeer {
  nodeId: string;
  deviceName: string;
  address: string;
  port: number;
}

type TapeDiscoveryEvents = {
  onPeerFound: (peer: DiscoveredPeer) => void;
  onPeerLost: (event: { nodeId: string }) => void;
};

type TapeDiscoveryEmitter = {
  addListener<EventName extends keyof TapeDiscoveryEvents>(
    eventName: EventName,
    listener: TapeDiscoveryEvents[EventName],
  ): EventSubscription;
};

const emitter = TapeDiscoveryModule as TapeDiscoveryEmitter;

export function startDiscovery(): void {
  TapeDiscoveryModule.startDiscovery();
}

export function stopDiscovery(): void {
  TapeDiscoveryModule.stopDiscovery();
}

export function addPeerFoundListener(
  listener: (peer: DiscoveredPeer) => void
): EventSubscription {
  return emitter.addListener("onPeerFound", listener);
}

export function addPeerLostListener(
  listener: (event: { nodeId: string }) => void
): EventSubscription {
  return emitter.addListener("onPeerLost", listener);
}
