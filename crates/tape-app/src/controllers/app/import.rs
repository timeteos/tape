use std::path::PathBuf;
use std::thread;

use crate::controllers::app::catalog;
use crate::modes::app::AppState;
use crate::{AppError, ImportProgressPhase, ImportProgressViewModel, StatusViewModel};

pub(crate) async fn import_path(state: &AppState, path: PathBuf) -> Result<(), AppError> {
    start_import(state.clone(), path);
    Ok(())
}

pub(crate) fn start_import(state: AppState, path: PathBuf) {
    eprintln!("[tape-app] import command received path={}", path.display());
    state.publish_status(StatusViewModel {
        last_error: None,
        import: Some(import_progress(
            path.clone(),
            ImportProgressPhase::Scanning,
            0,
            None,
        )),
    });

    thread::spawn(move || {
        let library = state.library.clone();
        let progress_state = state.clone();
        let progress_path = path.clone();

        let plan = match library.prepare_import_with_progress(path.clone(), move |progress| {
            progress_state.publish_status(StatusViewModel {
                last_error: None,
                import: Some(ImportProgressViewModel {
                    path: progress_path.clone(),
                    phase: ImportProgressPhase::Scanning,
                    completed: progress.processed_files,
                    total: Some(progress.total_files),
                    imported_tracks: progress.candidates,
                    duplicate_paths: 0,
                    ignored_paths: progress.ignored,
                    failed_paths: progress.failures,
                }),
            });
        }) {
            Ok(plan) => plan,
            Err(error) => {
                state.publish_status(StatusViewModel {
                    last_error: Some(error.message),
                    import: None,
                });
                return;
            }
        };

        state.publish_status(StatusViewModel {
            last_error: None,
            import: Some(import_progress(
                path.clone(),
                ImportProgressPhase::Committing,
                plan.tracks.len(),
                Some(plan.tracks.len()),
            )),
        });

        let runtime = match tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            Ok(runtime) => runtime,
            Err(error) => {
                state.publish_status(StatusViewModel {
                    last_error: Some(format!("failed to start import runtime: {error}")),
                    import: None,
                });
                return;
            }
        };

        match runtime.block_on(library.commit_import(plan)) {
            Ok(summary) => {
                state.publish_status(StatusViewModel {
                    last_error: None,
                    import: Some(ImportProgressViewModel {
                        path,
                        phase: ImportProgressPhase::Finished,
                        completed: summary.imported_tracks + summary.already_known,
                        total: None,
                        imported_tracks: summary.imported_tracks,
                        duplicate_paths: summary.duplicate_paths,
                        ignored_paths: summary.ignored_paths,
                        failed_paths: summary.failed_paths,
                    }),
                });
                // Reload with the user's current query instead of resetting the
                // catalog to the default view.
                if let Err(error) = runtime.block_on(catalog::reload(&state)) {
                    state.publish_status(StatusViewModel {
                        last_error: Some(error.message),
                        import: None,
                    });
                }
            }
            Err(error) => {
                state.publish_status(StatusViewModel {
                    last_error: Some(error.message),
                    import: None,
                });
            }
        }
    });
}

fn import_progress(
    path: PathBuf,
    phase: ImportProgressPhase,
    completed: usize,
    total: Option<usize>,
) -> ImportProgressViewModel {
    ImportProgressViewModel {
        path,
        phase,
        completed,
        total,
        imported_tracks: 0,
        duplicate_paths: 0,
        ignored_paths: 0,
        failed_paths: 0,
    }
}
