#[derive(Debug, Default)]
pub struct AppShell;

impl AppShell {
    pub fn new() -> Self {
        Self
    }

    pub fn summary(&self) -> &'static str {
        "single-process shell embedding UI, player, catalog node and replication"
    }
}

