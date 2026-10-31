use crate::AppError;
use crate::modes::app::AppState;

use super::catalog;

/// Filter the library listing by free text (title, artist or album).
pub(crate) async fn set_query(state: &AppState, query: String) -> Result<(), AppError> {
    state.update_catalog_state(|catalog| catalog.set_search(query));
    catalog::reload(state).await
}
