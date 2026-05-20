use crate::app::AppState;
use crate::commands::AppCommand;
use crate::{AppError, ReplicationViewModel, StatusViewModel};

pub(crate) fn handle(state: AppState, command: AppCommand) -> Result<(), AppError> {
    match command {
        AppCommand::SetSearchQuery(query) => {
            state.set_search_query(query);
            Ok(())
        }
        AppCommand::RefreshLibrary => {
            state.publish_status(StatusViewModel::default());
            Ok(())
        }
        AppCommand::StartPairingServer => {
            state.publish_replication(ReplicationViewModel {
                pairing_code: Some("000000".to_owned()),
                ..ReplicationViewModel::default()
            });
            Ok(())
        }
        AppCommand::CancelPairingServer => {
            state.publish_replication(ReplicationViewModel::default());
            Ok(())
        }
        _ => {
            state.publish_status(StatusViewModel {
                last_error: Some("this app command is not implemented in the sample controller".to_owned()),
            });
            Ok(())
        }
    }
}
