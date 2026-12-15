//! Whether this build sends the telemetry ping (`crate::telemetry`):
//! `TAPE_SEND_TELEMETRY` set and not empty when it is compiled gives the
//! `tape_send_telemetry` cfg. CI sets it for the builds it publishes.

fn main() {
    println!("cargo:rerun-if-env-changed=TAPE_SEND_TELEMETRY");
    println!("cargo:rustc-check-cfg=cfg(tape_send_telemetry)");
    if std::env::var("TAPE_SEND_TELEMETRY").is_ok_and(|value| !value.trim().is_empty()) {
        println!("cargo:rustc-cfg=tape_send_telemetry");
    }
}
