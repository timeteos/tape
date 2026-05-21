use crate::commands::SetupCommand;
use crate::setup::SetupState;
use crate::{AppError, Library, LibraryInfo, ReplicationViewModel, StatusViewModel, TapeApp};

pub(crate) fn handle(
    app: &TapeApp,
    state: SetupState,
    command: SetupCommand,
) -> Result<(), AppError> {
    match command {
        SetupCommand::ImportPath(path) => {
            let library = LibraryInfo {
                id: 1,
                name: app.config().library_name.clone(),
                created_at: std::time::SystemTime::now(),
                db_path: path,
                last_synced: None,
            };
            let library = open_library(app, library)?;
            app.enter_app(library);
            Ok(())
        }
        SetupCommand::StartLibraryDiscovery => {
            state.publish_replication(ReplicationViewModel {
                is_discovering: true,
                ..ReplicationViewModel::default()
            });
            Ok(())
        }
        SetupCommand::StopLibraryDiscovery => {
            state.publish_replication(ReplicationViewModel::default());
            Ok(())
        }
        SetupCommand::SubmitPairingCode(code) => {
            state.publish_status(StatusViewModel {
                last_error: Some(format!("pairing is not implemented for code {code}")),
            });
            Ok(())
        }
    }
}

fn open_library(app: &TapeApp, info: LibraryInfo) -> Result<Library, AppError> {
    app.inner
        ._runtime
        .block_on(Library::open(info))
        .map_err(|error| AppError::new(format!("failed to open library: {error}")))
}
