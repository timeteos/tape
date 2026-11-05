# JNA reflects native interfaces, structures and callbacks.
-keep class com.sun.jna.** { *; }
# JNA's desktop-only AWT helpers are unreachable on Android.
-dontwarn java.awt.**
-keep class uniffi.tapedownloader.** { *; }
-keep class expo.modules.tapedownloader.DownloadWorker { *; }
