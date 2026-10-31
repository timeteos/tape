use crate::modes::setup::SetupState;
use crate::{AppError, CreateLibraryInput, Library, StatusViewModel, TapeApp};

pub(crate) async fn handle(
    app: &TapeApp,
    state: &SetupState,
    name: String,
) -> Result<(), AppError> {
    let name = name.trim().to_owned();
    if name.is_empty() {
        state.publish_status(StatusViewModel {
            last_error: Some("library name cannot be empty".to_owned()),
            ..StatusViewModel::default()
        });
        return Ok(());
    }

    eprintln!("[tape-app] setup create library requested name={name}");
    let info = app
        .inner
        .config_store
        .create(CreateLibraryInput {
            name,
            db_path: Some(app.inner.config_store.default_library_db_path()),
            files_path: Some(app.config().files_path.clone()),
        })
        .await?;
    let library = Library::create(
        info,
        app.config().device_id.clone(),
        app.config().device_name.clone(),
        app.inner.services.library_storage.clone(),
    )
    .await?;
    if let Err(error) = app.enter_app_async(library).await {
        app.show_error(error.message);
    }
    Ok(())
}
