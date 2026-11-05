import Network
import ExpoModulesCore

public class TapeDiscoveryModule: Module {
    private var browser: NWBrowser? = nil

    public func definition() -> ModuleDefinition {
        Name("TapeDiscovery")

        Events("onPeerFound", "onPeerLost")

        Function("startDiscovery") {
            // TODO: implement with Network.framework NWBrowser
        }

        Function("stopDiscovery") {
            // TODO: implement
        }
    }
}
