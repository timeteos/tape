use crate::state::onboarding::OnboardingState;
use crate::{AppError, CreateLibraryInput, Library, StatusViewModel, TapeApp};

pub(crate) async fn handle(
    app: &TapeApp,
    state: &OnboardingState,
    name: String,
) -> Result<(), AppError> {
    let name = name.trim().to_owned();
    if name.is_empty() {
        return Err(AppError::Invalid("library name cannot be empty".to_owned()));
    }
    state.publish_status(StatusViewModel::default());

    log::debug!("onboarding create library requested name={name}");
    let library_id = tape_core::LibraryId(uuid::Uuid::new_v4().to_string());
    let this_device = &state.device;
    let device = crate::devices::sync::new_device_id();
    let info = this_device
        .store
        .create(CreateLibraryInput {
            name,
            db_path: this_device.store.library_db_path(&library_id, device)?,
            library_id,
        })
        .await?;
    this_device.store.set_active_library(info.id).await?;
    // The creator is the library's first member (its catalog starts with
    // its `AddDevice`, ADR 0001), and draws the secret members
    // find each other with.
    let library = Library::create(
        info,
        device,
        this_device.identity.key(),
        this_device.name.current(),
        crate::devices::sync::new_discovery_secret(),
        app.inner.services.library_storage.clone(),
        this_device.store.files.clone(),
    )
    .await?;

    if let Err(error) = app.enter_app_async(this_device.clone(), library).await {
        app.show_error(error.to_string());
    }
    Ok(())
}
