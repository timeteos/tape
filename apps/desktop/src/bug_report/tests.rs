use super::*;

fn parsed(report: BugReport) -> serde_json::Value {
    serde_json::from_slice(&report.body().unwrap()).unwrap()
}

#[test]
fn blank_contact_and_log_are_left_out() {
    let body = parsed(BugReport::new(
        " Crash ",
        "  It crashed.\n",
        "   ",
        Some(" \n".to_owned()),
    ));
    assert_eq!(body["title"], "Crash");
    assert_eq!(body["message"], "It crashed.");
    assert_eq!(body["platform"], std::env::consts::OS);
    assert!(body.get("contact").is_none());
    assert!(body.get("log").is_none());
}

#[test]
fn a_long_log_loses_its_oldest_lines() {
    // Multi-byte characters, so a cut in bytes can fall inside one.
    let log: String = (0..4000)
        .map(|line| format!("INFO tape: ligne {line} — été\n"))
        .collect();
    let body = BugReport::new("Crash", "It crashed.", "me@example.org", Some(log))
        .body()
        .unwrap();
    assert!(body.len() <= MAX_BODY_BYTES);
    let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let log = body["log"].as_str().unwrap();
    assert!(log.ends_with("ligne 3999 — été\n"));
    assert!(!log.contains("ligne 0 "));
    assert!(log.starts_with("INFO tape: ligne "));
}

#[test]
fn a_message_too_long_without_a_log_is_refused() {
    let message = "\u{1F3B5}".repeat(MAX_MESSAGE_CHARS);
    assert!(BugReport::new("Crash", &message, "", None).body().is_err());
}
