use crate::commands::SetupCommand;
use crate::setup::SetupState;
use crate::{AppError, Library, ReplicationViewModel, StatusViewModel, TapeApp};

pub(crate) fn handle(
    app: &TapeApp,
    state: SetupState,
    command: SetupCommand,
) -> Result<(), AppError> {
    match command {
        SetupCommand::ImportPath(path) => {
            let library = Library {
                id: 1,
                name: app.config().library_name.clone(),
                created_at: std::time::SystemTime::now(),
                db_path: path,
                last_synced: None,
            };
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
