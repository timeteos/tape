import ExpoModulesCore

public class TapeMobileBridgeModule: Module {
  public func definition() -> ModuleDefinition {
    Name("TapeMobileBridge")

    AsyncFunction("getSnapshot") { () throws -> String in
      throw Exception(name: "Unavailable", description: "TapeMobileBridge is not implemented on iOS yet")
    }
  }
}
