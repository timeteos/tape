import SwiftUI
import WidgetKit

@main
struct TapeWidgetsBundle: WidgetBundle {
  var body: some Widget {
    TapePlayerWidget()
    TapeDownloadsWidget()
  }
}
