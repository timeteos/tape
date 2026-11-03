use crate::modes::setup::SetupState;
use crate::{AppError, CreateLibraryInput, Library, StatusViewModel, TapeApp};

pub(crate) async fn handle(
    app: &TapeApp,
    state: &SetupState,
    name: String,
) -> Result<(), AppError> {
    let name = name.trim().to_owned();
    if name.is_empty() {
        return Err(AppError::new("library name cannot be empty"));
    }
    state.publish_status(StatusViewModel::default());

    eprintln!("[tape-app] setup create library requested name={name}");
    let info = app
        .inner
        .config_store
        .create(CreateLibraryInput {
            name,
            db_path: Some(app.inner.config_store.default_library_db_path()),
            files_path: Some(app.config().files_path.clone()),
            library_id: None,
        })
        .await?;
    let identity = &app.inner.network.identity;
    let device_name = app.config().device_name.clone();
    let library = Library::create(
        info,
        identity.device_id(),
        device_name.clone(),
        app.inner.services.library_storage.clone(),
    )
    .await?;
    // The creator is the library's first member (docs/operations.md,
    // AddDevice), and draws the secret members find each other with.
    library
        .catalog
        .add_device(identity.key(), device_name)
        .await
        .map_err(|error| AppError::new(format!("catalog error: {error:?}")))?;
    library
        .catalog
        .set_discovery_secret(crate::sync::new_discovery_secret())
        .await
        .map_err(|error| AppError::new(format!("catalog error: {error:?}")))?;
    if let Err(error) = app.enter_app_async(library).await {
        app.show_error(error.message);
    }
    Ok(())
}
