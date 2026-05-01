use tape_app::{AppShell, AppShellConfig, LibraryGroupBy};

use crate::{MobileBridgeResult, dto::AppDto};

pub struct MobileBridge {
    shell: AppShell,
}

impl MobileBridge {
    pub fn new(shell: AppShell) -> Self {
        Self { shell }
    }

    pub fn open(config: AppShellConfig) -> MobileBridgeResult<Self> {
        Ok(Self::new(AppShell::open(config)?))
    }

    pub fn snapshot(&self) -> MobileBridgeResult<AppDto> {
        AppDto::try_from(self.shell.view())
    }

    pub fn set_search_query(&self, query: impl Into<String>) -> MobileBridgeResult<()> {
        Ok(self.shell.set_search_query(query.into())?)
    }

    pub fn set_library_group_by(&self, group_by: LibraryGroupBy) -> MobileBridgeResult<()> {
        Ok(self.shell.set_group_by(group_by)?)
    }

    pub fn set_library_track_visible_range(&self, start: u32, end: u32) -> MobileBridgeResult<()> {
        Ok(self
            .shell
            .set_library_track_visible_range(start as usize, end as usize)?)
    }

    pub fn select_track(&self, track_id: impl Into<String>) -> MobileBridgeResult<()> {
        Ok(self.shell.select_track(track_id.into())?)
    }

    pub fn play_track(&self, track_id: impl Into<String>) -> MobileBridgeResult<()> {
        Ok(self.shell.play_track(track_id.into())?)
    }

    pub fn toggle_playback(&self) -> MobileBridgeResult<()> {
        Ok(self.shell.toggle_playback()?)
    }

    pub fn seek_playback(&self, position_ms: u64) -> MobileBridgeResult<()> {
        Ok(self.shell.seek_playback(position_ms)?)
    }

    pub fn download_track_from_main_node(
        &self,
        track_id: impl Into<String>,
    ) -> MobileBridgeResult<()> {
        Ok(self.shell.download_track_from_main_node(track_id.into())?)
    }

    pub fn start_library_discovery(&self) -> MobileBridgeResult<()> {
        Ok(self.shell.start_library_discovery()?)
    }

    pub fn submit_pairing_code(&self, code: impl Into<String>) -> MobileBridgeResult<()> {
        Ok(self.shell.submit_pairing_code(code.into())?)
    }
}
