# JNA reflects native interfaces, structures and callbacks.
-keep class com.sun.jna.** { *; }
# JNA's desktop-only AWT helpers are unreachable on Android.
-dontwarn java.awt.**
-keep class uniffi.tapemobile.** { *; }
# JNA also reflects notification structures and callbacks in this module.
-keep class uniffi.tapenotifications.** { *; }
