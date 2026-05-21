use crate::AppError;
use crate::app::AppState;

pub(crate) fn set_query(state: &AppState, query: String) -> Result<(), AppError> {
    state.set_search_query(query);
    Ok(())
}
