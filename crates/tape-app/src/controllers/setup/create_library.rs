use crate::modes::setup::SetupState;
use crate::{AppError, CreateLibraryInput, Library, LibraryInfo, StatusViewModel, TapeApp};

pub(crate) fn handle(app: &TapeApp, state: &SetupState, name: String) -> Result<(), AppError> {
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
                db_path: Some(app.inner.config_store.default_library_db_path()),
                files_path: Some(app.config().files_path.clone()),
            }))?;
    let library = open_library(app, library)?;
    app.enter_app(library);
    Ok(())
}

fn open_library(app: &TapeApp, info: LibraryInfo) -> Result<Library, AppError> {
    app.inner._runtime.block_on(app.inner.config_store.load_db(
        info,
        app.config().device_id.clone(),
        app.config().device_name.clone(),
        app.inner.services.library_storage.clone(),
    ))
}
