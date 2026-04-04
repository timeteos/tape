use tape_app::AppShell;

pub fn boot_message(app: &AppShell) -> String {
    format!("tape: {}", app.summary())
}
