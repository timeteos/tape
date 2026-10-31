use crate::AppError;
use crate::modes::app::AppState;

pub(crate) async fn set_query(state: &AppState, query: String) -> Result<(), AppError> {
    state.set_search_query(query);
    Ok(())
}
