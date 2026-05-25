use crate::commands::SetupCommand;
use crate::setup::SetupState;
use crate::{
    AppError, CreateLibraryInput, Library, LibraryInfo, ReplicationViewModel, StatusViewModel,
    TapeApp,
};

pub(crate) fn handle(
    app: &TapeApp,
    state: SetupState,
    command: SetupCommand,
) -> Result<(), AppError> {
    match command {
        SetupCommand::CreateLibrary { name } => {
            let name = name.trim().to_owned();
            if name.is_empty() {
                state.publish_status(StatusViewModel {
                    last_error: Some("library name cannot be empty".to_owned()),
                    ..StatusViewModel::default()
                });
                return Ok(());
            }

            eprintln!("[tape-app] setup create library requested name={name}");
            let library =
                app.inner
                    ._runtime
                    .block_on(app.inner.config_store.create(CreateLibraryInput {
                        name,
                        db_path: Some(default_library_db_path(app)),
                        files_path: Some(app.config().files_path.clone()),
                    }))?;
            let library = open_library(app, library)?;
            app.enter_app(library.clone());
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
                ..StatusViewModel::default()
            });
            Ok(())
        }
    }
}

fn open_library(app: &TapeApp, info: LibraryInfo) -> Result<Library, AppError> {
    app.inner._runtime.block_on(app.inner.config_store.load_db(
        info,
        app.config().device_id.clone(),
        app.config().device_name.clone(),
        app.inner.services.library_storage.clone(),
    ))
}

fn default_library_db_path(app: &TapeApp) -> std::path::PathBuf {
    app.config()
        .db_path
        .parent()
        .map(|parent| parent.join("libraries").join("default").join("catalog.db"))
        .unwrap_or_else(|| std::path::PathBuf::from("libraries/default/catalog.db"))
}
