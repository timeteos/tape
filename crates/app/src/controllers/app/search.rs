use crate::AppError;
use crate::modes::app::AppState;

use super::catalog;

/// Filter the library listing by free text (title, artist or album).
pub(crate) async fn set_query(state: &AppState, query: String) -> Result<(), AppError> {
    state.update_catalog_state(|catalog| catalog.set_search(query));
    catalog::reload(state).await
}

/// Show only what is on this device, over the same listings as the search.
pub(crate) async fn set_local_only(state: &AppState, local_only: bool) -> Result<(), AppError> {
    state.update_catalog_state(|catalog| catalog.set_local_only(local_only));
    catalog::reload(state).await
}
