package expo.modules.taperendezvous;

import android.Manifest;
import android.annotation.SuppressLint;
import android.content.Context;
import android.content.pm.PackageManager;
import android.location.LocationManager;
import android.net.wifi.p2p.WifiP2pConfig;
import android.net.wifi.p2p.WifiP2pManager;
import android.os.Build;
import android.os.Handler;
import android.os.Looper;
import android.util.Log;
import java.net.Inet4Address;
import java.util.function.Consumer;

/**
 * Opens or joins the temporary network of the hotspot transport (ADR 0019).
 * One temporary Wi-Fi group per share. The owner is a WPA2 access point that
 * also accepts ordinary Wi-Fi clients. Android guests join as group clients.
 * All callbacks, including cancellation during creation, run on the main looper.
 */
@SuppressLint("MissingPermission") // Requested by the foreground share screen.
final class DirectWifi {
    interface FailureLog {
        void record(boolean host, boolean fast, int reason);
    }

    private final FailureLog log;

    DirectWifi(FailureLog log) {
        this.log = log;
    }

    /** How every name Rust gives starts. */
    private static final String TAPE = "DIRECT-TA-Tape-";
    private static final String START_FAILED = "Cannot start direct Wi-Fi. Check Wi-Fi and Tape's permissions.";
    private final Handler main = new Handler(Looper.getMainLooper());
    private Session current;

    void start(Context context, long id, String ssid, String password, boolean host,
                      Consumer<String> ready, Consumer<String> failed) {
        main.post(() -> {
            if (Build.VERSION.SDK_INT < 29 || context == null) {
                failed.accept("Direct sharing requires Android 10 or later.");
                return;
            }
            // The common network works without these permissions. Check only
            // when opening a direct link, before Android returns a generic ERROR.
            boolean nearby = Build.VERSION.SDK_INT >= 33;
            String permission = nearby ? Manifest.permission.NEARBY_WIFI_DEVICES : Manifest.permission.ACCESS_FINE_LOCATION;
            if (context.checkSelfPermission(permission) != PackageManager.PERMISSION_GRANTED) {
                failed.accept(nearby
                    ? "Allow Tape to access nearby devices for direct Wi-Fi."
                    : "Allow Tape to use precise location for direct Wi-Fi.");
                return;
            }
            WifiP2pManager wifi = context.getSystemService(WifiP2pManager.class);
            if (wifi == null) {
                failed.accept("This device cannot start direct Wi-Fi.");
                return;
            }
            if (current != null) current.fail("Direct Wi-Fi was replaced by a new one.");
            current = new Session(wifi, id, ssid, host, ready, failed);
            current.begin(context, password);
        });
    }

    /** Stops this attempt, if another has not replaced it. */
    void stop(long id) {
        main.post(() -> {
            if (current != null && current.id == id) current.fail("Direct Wi-Fi cancelled.");
        });
    }

    private final class Session {
        final WifiP2pManager wifi;
        final long id;
        final String ssid;
        String password;
        LocationManager location;
        final boolean host;
        final Consumer<String> ready, failed;
        final Runnable timeout = () -> fail("Direct Wi-Fi timed out. Check that Wi-Fi is on and try again.");
        WifiP2pManager.Channel channel;
        final Runnable slower = this::useAnyBand;
        /** Left to itself, Android often picks the slow 2.4 GHz band. */
        boolean fast;
        boolean requested, connected;

        Session(WifiP2pManager wifi, long id, String ssid, boolean host, Consumer<String> ready, Consumer<String> failed) {
            this.wifi = wifi;
            this.id = id;
            this.ssid = ssid;
            this.host = host;
            fast = host;
            this.ready = ready;
            this.failed = failed;
        }

        void begin(Context context, String password) {
            main.postDelayed(timeout, 45000);
            try {
                channel = wifi.initialize(context, main.getLooper(), () -> fail("Wi-Fi disconnected."));
                if (channel == null) {
                    fail("Cannot open direct Wi-Fi.");
                    return;
                }
                this.password = password;
                if (Build.VERSION.SDK_INT < 33) location = context.getSystemService(LocationManager.class);
            } catch (RuntimeException error) {
                fail(START_FAILED);
                return;
            }
            requestOnceEnabled(15);
        }

        /** Wi-Fi Direct comes a moment after Wi-Fi, which the user may just have turned on. */
        void requestOnceEnabled(int tries) {
            if (current != this) return;
            try {
                wifi.requestP2pState(channel, state -> {
                    if (current != this) return;
                    if (state != WifiP2pManager.WIFI_P2P_STATE_ENABLED && tries > 0) {
                        main.postDelayed(() -> requestOnceEnabled(tries - 1), 300);
                        return;
                    }
                    if (fast) main.postDelayed(slower, 8000);
                    try {
                        request();
                    } catch (RuntimeException error) {
                        fail(START_FAILED);
                    }
                });
            } catch (RuntimeException error) {
                fail(START_FAILED);
            }
        }

        /** The 5 GHz band is refused, or gave no network in time. */
        void useAnyBand() {
            if (current != this || connected || !fast) return;
            fast = false;
            main.removeCallbacks(slower);
            // Finds and removes a group still being made.
            request();
        }

        void request() {
            WifiP2pConfig config = new WifiP2pConfig.Builder().setNetworkName(ssid)
                .setPassphrase(password).enablePersistentMode(false)
                .setGroupOperatingBand(fast ? WifiP2pConfig.GROUP_OWNER_BAND_5GHZ : WifiP2pConfig.GROUP_OWNER_BAND_AUTO)
                .build();
            boolean asked = fast;
            WifiP2pManager.ActionListener action = new WifiP2pManager.ActionListener() {
                public void onSuccess() {
                    requested = true;
                    if (current == Session.this && asked == fast) checkGroup();
                }
                public void onFailure(int reason) {
                    log.record(host, asked, reason);
                    if (asked) {
                        useAnyBand();
                        return;
                    }
                    if (reason == WifiP2pManager.P2P_UNSUPPORTED) {
                        fail("This device does not support Wi-Fi Direct. Connect both devices to the same Wi-Fi network.");
                    } else if (location != null && !location.isLocationEnabled()) {
                        fail("Cannot start direct Wi-Fi. Turn on Location and try again.");
                    } else {
                        fail("Cannot start direct Wi-Fi. Turn off personal hotspots, leave Wi-Fi on and try again.");
                    }
                }
            };
            wifi.requestGroupInfo(channel, existing -> {
                if (current != this || asked != fast) return;
                try {
                    if (existing == null) {
                        if (host) wifi.createGroup(channel, config, action);
                        else wifi.connect(channel, config, action);
                    } else if (existing.getNetworkName() != null && existing.getNetworkName().startsWith(TAPE)) {
                        // An earlier share's, still closing or left by a crash.
                        wifi.removeGroup(channel, null);
                        main.postDelayed(() -> { if (current == this && asked == fast) request(); }, 300);
                    } else {
                        fail("Another Wi-Fi Direct connection is active. Try again when it ends.");
                    }
                } catch (RuntimeException error) {
                    fail(START_FAILED);
                }
            });
        }

        void checkGroup() {
            if (current != this || connected) return;
            wifi.requestGroupInfo(channel, group -> {
                if (current != this || connected) return;
                if (group == null || !ssid.equals(group.getNetworkName()) || group.isGroupOwner() != host) {
                    main.postDelayed(this::checkGroup, 300);
                    return;
                }
                wifi.requestConnectionInfo(channel, info -> {
                    if (current != this || connected) return;
                    if (!info.groupFormed || !(info.groupOwnerAddress instanceof Inet4Address)) {
                        main.postDelayed(this::checkGroup, 300);
                        return;
                    }
                    main.removeCallbacks(timeout);
                    main.removeCallbacks(slower);
                    connected = true;
                    if (host) Log.i("tape", "access point open at " + group.getFrequency() + " MHz");
                    ready.accept(info.groupOwnerAddress.getHostAddress());
                });
            });
        }

        void fail(String reason) {
            if (current != this) return;
            close();
            if (!connected) failed.accept(reason);
        }

        void close() {
            current = null;
            main.removeCallbacks(timeout);
            main.removeCallbacks(slower);
            if (channel != null) {
                // Remove only this app's group. Closing the channel also
                // cancels framework work still pending when the screen closes.
                if (!requested) {
                    channel.close();
                    return;
                }
                if (!host && !connected) wifi.cancelConnect(channel, null);
                wifi.requestGroupInfo(channel, group -> {
                    if (group != null && ssid.equals(group.getNetworkName())) {
                        wifi.removeGroup(channel, null);
                    }
                    channel.close();
                });
            }
        }
    }
}
