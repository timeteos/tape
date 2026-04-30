import { requireNativeModule, EventEmitter, type EventSubscription } from "expo";

const TapeDiscoveryModule = requireNativeModule("TapeDiscovery");
const emitter = new EventEmitter(TapeDiscoveryModule);

export interface DiscoveredPeer {
  nodeId: string;
  deviceName: string;
  address: string;
  port: number;
}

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
