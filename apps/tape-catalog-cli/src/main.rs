use std::collections::BTreeMap;
use std::error::Error;
use std::io;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use clap::{Parser, Subcommand};
use tape_catalog::{ApplyOutcome, CatalogEngine};
use tape_core::{NodeId, OperationKind, TagId, TrackId};
use tape_replication::{Replicator, TcpJsonTransport};
use tape_store::{CatalogStore, LibsqlStore, LibsqlStoreConfig};
use tokio::net::TcpListener;
use tokio::time::{sleep, Duration};

#[derive(Debug, Parser)]
#[command(name = "tape-catalog-cli")]
#[command(about = "Test and admin CLI for the local Tape catalog")]
struct Cli {
    #[arg(long, default_value = ".tape/catalog-cli.db")]
    db: PathBuf,

    #[arg(long)]
    blob_dir: Option<PathBuf>,

    #[arg(long, default_value = "catalog-cli")]
    device_id: String,

    #[arg(long, default_value = "catalog-cli-node")]
    node_id: String,

    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    Import {
        path: PathBuf,
    },
    Search {
        query: String,
    },
    Show {
        #[command(subcommand)]
        command: ShowCommand,
    },
    Tag {
        #[command(subcommand)]
        command: TagCommand,
    },
    Download {
        #[command(subcommand)]
        command: DownloadCommand,
    },
    Sync {
        #[command(subcommand)]
        command: SyncCommand,
    },
}

#[derive(Debug, Subcommand)]
enum ShowCommand {
    Track {
        track_id: String,
    },
    Ops,
}

#[derive(Debug, Subcommand)]
enum TagCommand {
    Add {
        track_id: String,
        tag_id: String,
        #[arg(long)]
        name: Option<String>,
    },
    Remove {
        track_id: String,
        tag_id: String,
    },
    Rename {
        tag_id: String,
        new_name: String,
    },
}

#[derive(Debug, Subcommand)]
enum DownloadCommand {
    Tagged {
        #[arg(long)]
        peer: String,
        #[arg(long)]
        tag: String,
    },
}

#[derive(Debug, Subcommand)]
enum SyncCommand {
    Status,
    Run {
        #[arg(long)]
        peer: String,
    },
    Serve {
        #[arg(long, default_value = "127.0.0.1:4100")]
        listen: String,
    },
    Watch {
        #[arg(long)]
        peer: String,
        #[arg(long, default_value_t = 5)]
        interval_secs: u64,
    },
}

#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<(), Box<dyn Error>> {
    let cli = Cli::parse();
    let db_path = cli.db;
    let blob_dir = cli
        .blob_dir
        .unwrap_or_else(|| default_blob_dir(&db_path));
    let store = LibsqlStore::open(LibsqlStoreConfig::Local { path: db_path }).await?;
    let catalog = CatalogEngine::new(cli.device_id, store);
    let node_id = NodeId::from(cli.node_id);

    match cli.command {
        Command::Import { path } => import_command(&catalog, path).await?,
        Command::Search { query } => search_command(&catalog, &query).await?,
        Command::Show { command } => show_command(&catalog, command).await?,
        Command::Tag { command } => tag_command(&catalog, command).await?,
        Command::Download { command } => download_command(&catalog, node_id, blob_dir, command).await?,
        Command::Sync { command } => sync_command(catalog, node_id, command).await?,
    }

    Ok(())
}

async fn import_command(
    catalog: &CatalogEngine<LibsqlStore>,
    path: PathBuf,
) -> Result<(), Box<dyn Error>> {
    let summary = tape_import::import_path(catalog, path).await?;

    println!("scanned files: {}", summary.scanned_files);
    println!("audio files: {}", summary.audio_files);
    println!("imported tracks: {}", summary.imported_tracks);
    println!("refreshed local paths: {}", summary.refreshed_local_paths);
    println!("duplicate paths: {}", summary.duplicate_paths);
    println!("ignored files: {}", summary.ignored.len());
    println!("failures: {}", summary.failures.len());

    for outcome in summary.outcomes {
        println!(
            "{} [{}] {} -> {}",
            outcome.track_id.0,
            outcome.blob_id.0,
            outcome.path.display(),
            import_outcome_label(&outcome.kind)
        );
    }

    for ignored in summary.ignored {
        println!("ignored {} ({})", ignored.path.display(), ignore_reason_label(&ignored.reason));
    }

    for failure in summary.failures {
        println!("failed {} ({})", failure.path.display(), failure.message);
    }

    Ok(())
}

async fn search_command(
    catalog: &CatalogEngine<LibsqlStore>,
    query: &str,
) -> Result<(), Box<dyn Error>> {
    let tag_names_by_id = catalog
        .list_tags()
        .await
        .map_err(catalog_error)?
        .into_iter()
        .map(|tag| (tag.id, tag.name))
        .collect::<BTreeMap<_, _>>();
    let mut tracks = catalog
        .search_tracks(query)
        .await
        .map_err(catalog_error)?;
    tracks.sort_by(|left, right| {
        left.artist_name
            .cmp(&right.artist_name)
            .then_with(|| left.album_title.cmp(&right.album_title))
            .then_with(|| left.track_number.cmp(&right.track_number))
            .then_with(|| left.title.cmp(&right.title))
    });

    if tracks.is_empty() {
        println!("no tracks found");
        return Ok(());
    }

    for track in tracks {
        println!(
            "{} | {} | {} | {} | {}",
            track.id.0,
            track.artist_name,
            track.title,
            track.album_title.unwrap_or_else(|| "-".to_owned()),
            format_tag_labels(&track.tags, &tag_names_by_id)
        );
    }

    Ok(())
}

async fn show_command(
    catalog: &CatalogEngine<LibsqlStore>,
    command: ShowCommand,
) -> Result<(), Box<dyn Error>> {
    match command {
        ShowCommand::Track { track_id } => {
            let track_id = TrackId::from(track_id);
            let Some(track) = catalog.track(&track_id).await.map_err(catalog_error)? else {
                return Err(io::Error::other(format!("unknown track {}", track_id.0)).into());
            };
            let tag_names_by_id = catalog
                .list_tags()
                .await
                .map_err(catalog_error)?
                .into_iter()
                .map(|tag| (tag.id, tag.name))
                .collect::<BTreeMap<_, _>>();

            println!("id: {}", track.id.0);
            println!("blob: {}", track.blob_id.0);
            println!("title: {}", track.title);
            println!("artist: {}", track.artist_name);
            println!(
                "album: {}",
                track.album_title.unwrap_or_else(|| "-".to_owned())
            );
            println!(
                "track number: {}",
                track.track_number.map_or_else(|| "-".to_owned(), |value| value.to_string())
            );
            println!(
                "disc number: {}",
                track.disc_number.map_or_else(|| "-".to_owned(), |value| value.to_string())
            );
            println!(
                "year: {}",
                track.release_year.map_or_else(|| "-".to_owned(), |value| value.to_string())
            );
            println!(
                "duration seconds: {}",
                track.duration_seconds.map_or_else(|| "-".to_owned(), |value| value.to_string())
            );
            println!("tags: {}", format_tag_labels(&track.tags, &tag_names_by_id));
            println!("source: {}", source_label(&track.source));
            println!("listen count: {}", track.listen_count);
            println!("listening seconds: {}", track.listening_seconds);
        }
        ShowCommand::Ops => {
            let operations = catalog.store().all_operations().await?;
            if operations.is_empty() {
                println!("no operations recorded");
                return Ok(());
            }

            for operation in operations {
                println!(
                    "{}:{} | basis {} | {}",
                    operation.id.device_id.0,
                    operation.id.sequence,
                    format_version_vector(&operation.basis),
                    operation_summary(&operation.kind)
                );
            }
        }
    }

    Ok(())
}

async fn tag_command(
    catalog: &CatalogEngine<LibsqlStore>,
    command: TagCommand,
) -> Result<(), Box<dyn Error>> {
    match command {
        TagCommand::Add {
            track_id,
            tag_id,
            name,
        } => {
            let tag_id_value = TagId::from(tag_id);
            if catalog
                .tag(&tag_id_value)
                .await
                .map_err(catalog_error)?
                .is_none()
            {
                let Some(name) = name else {
                    return Err(io::Error::other(
                        "tag does not exist locally; pass --name to create it first",
                    )
                    .into());
                };
                catalog
                    .register_tag(tag_id_value.clone(), name)
                    .await
                    .map_err(catalog_error)?;
            }

            let outcome = catalog
                .add_tag_to_track(track_id, tag_id_value)
                .await
                .map_err(catalog_error)?;
            println!("{}", apply_outcome_label(outcome, "tag added", "tag already present"));
        }
        TagCommand::Remove { track_id, tag_id } => {
            let outcome = catalog
                .remove_tag_from_track(track_id, tag_id)
                .await
                .map_err(catalog_error)?;
            println!(
                "{}",
                apply_outcome_label(outcome, "tag removed", "tag already absent")
            );
        }
        TagCommand::Rename { tag_id, new_name } => {
            let outcome = catalog
                .rename_tag(tag_id, new_name)
                .await
                .map_err(catalog_error)?;
            println!(
                "{}",
                apply_outcome_label(outcome, "tag renamed", "tag rename deduplicated")
            );
        }
    }

    Ok(())
}

async fn download_command(
    catalog: &CatalogEngine<LibsqlStore>,
    node_id: NodeId,
    blob_dir: PathBuf,
    command: DownloadCommand,
) -> Result<(), Box<dyn Error>> {
    match command {
        DownloadCommand::Tagged { peer, tag } => {
            let transport = TcpJsonTransport::connect(peer.as_str()).await?;
            let mut replicator = Replicator::new(node_id, transport);
            let summary = replicator
                .download_tracks_with_tag(catalog, &TagId::from(tag), &blob_dir)
                .await?;
            println!("tag: {}", summary.tag_id.0);
            println!("downloaded tracks: {}", summary.downloaded_tracks);
            println!("already present tracks: {}", summary.already_present_tracks);
            println!("missing remote blobs: {}", summary.missing_remote_blobs);
            println!("blob dir: {}", blob_dir.display());
        }
    }

    Ok(())
}

async fn sync_command(
    catalog: CatalogEngine<LibsqlStore>,
    node_id: NodeId,
    command: SyncCommand,
) -> Result<(), Box<dyn Error>> {
    match command {
        SyncCommand::Status => {
            let states = catalog.store().list_replication_states().await?;
            if states.is_empty() {
                println!("no peer replication state recorded");
                return Ok(());
            }

            for state in states {
                println!("peer: {}", state.peer_node_id.0);
                println!(
                    "  remote clock: {}",
                    format_version_vector(&state.last_known_remote_clock)
                );
                println!("  last sent: {}", format_version_vector(&state.last_sent_clock));
                println!(
                    "  last sync started: {}",
                    option_i64_label(state.last_sync_started_at_unix_ms)
                );
                println!(
                    "  last sync finished: {}",
                    option_i64_label(state.last_sync_finished_at_unix_ms)
                );
                println!(
                    "  last error: {}",
                    state.last_error.unwrap_or_else(|| "-".to_owned())
                );
            }
        }
        SyncCommand::Run { peer } => {
            let transport = TcpJsonTransport::connect(peer.as_str()).await?;
            let mut replicator = Replicator::new(node_id, transport);
            let summary = replicator.sync_once(&catalog).await?;
            println!("peer node: {}", summary.peer_node_id.0);
            println!("peer device: {}", summary.peer_device_id.0);
            println!("pushed operations: {}", summary.pushed_operations);
            println!("accepted operations: {}", summary.accepted_operations);
            println!("pulled operations: {}", summary.pulled_operations);
            println!("remote clock: {}", format_version_vector(&summary.remote_clock));
        }
        SyncCommand::Serve { listen } => {
            let listener = TcpListener::bind(&listen).await?;
            let bound = listener.local_addr()?;
            println!("replication server listening on {}", bound);
            let catalog = Arc::new(catalog);
            tape_replication::serve_tcp_listener(listener, catalog, node_id).await?;
        }
        SyncCommand::Watch {
            peer,
            interval_secs,
        } => {
            let interval = Duration::from_secs(interval_secs.max(1));
            loop {
                match TcpJsonTransport::connect(peer.as_str()).await {
                    Ok(transport) => {
                        let mut replicator = Replicator::new(node_id.clone(), transport);
                        match replicator.sync_once(&catalog).await {
                            Ok(summary) => {
                                println!(
                                    "synced with {}: pushed {}, pulled {}",
                                    summary.peer_node_id.0,
                                    summary.pushed_operations,
                                    summary.pulled_operations
                                );
                            }
                            Err(error) => {
                                eprintln!("sync failed: {error}");
                            }
                        }
                    }
                    Err(error) => eprintln!("connection failed: {error}"),
                }
                sleep(interval).await;
            }
        }
    }

    Ok(())
}

fn operation_summary(kind: &OperationKind) -> String {
    match kind {
        OperationKind::RegisterTag { tag } => format!("register_tag {}", tag.id.0),
        OperationKind::RegisterTrack { track } => {
            format!("register_track {} ({})", track.track_id.0, track.title)
        }
        OperationKind::AddTagToTrack { track_id, tag_id } => {
            format!("add_tag {} -> {}", tag_id.0, track_id.0)
        }
        OperationKind::RemoveTagFromTrack { track_id, tag_id, .. } => {
            format!("remove_tag {} -> {}", tag_id.0, track_id.0)
        }
        OperationKind::RenameTag { tag_id, new_name } => {
            format!("rename_tag {} -> {}", tag_id.0, new_name)
        }
        OperationKind::MergeTags {
            source_tag_id,
            target_tag_id,
        } => format!("merge_tags {} -> {}", source_tag_id.0, target_tag_id.0),
        OperationKind::RecordListen { track_id, count } => {
            format!("record_listen {} (+{})", track_id.0, count)
        }
        OperationKind::RecordListeningTime { track_id, seconds } => {
            format!("record_listening_time {} (+{}s)", track_id.0, seconds)
        }
        OperationKind::UpdateTrackMetadata { track_id, title } => format!(
            "update_track_metadata {} title={}",
            track_id.0,
            title.as_deref().unwrap_or("-")
        ),
        OperationKind::SetCoverArt { track_id, blob_id } => {
            format!("set_cover_art {} -> {}", track_id.0, blob_id.0)
        }
    }
}

fn format_version_vector(clock: &tape_core::VersionVector) -> String {
    if clock.by_device.is_empty() {
        return "{}".to_owned();
    }

    let parts = clock
        .by_device
        .iter()
        .map(|(device_id, sequence)| format!("{}:{}", device_id.0, sequence))
        .collect::<Vec<_>>();
    format!("{{{}}}", parts.join(", "))
}

fn format_tag_labels(tags: &[TagId], tag_names_by_id: &BTreeMap<TagId, String>) -> String {
    if tags.is_empty() {
        return "-".to_owned();
    }

    tags.iter()
        .map(|tag_id| {
            tag_names_by_id
                .get(tag_id)
                .cloned()
                .unwrap_or_else(|| tag_id.0.clone())
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn option_i64_label(value: Option<i64>) -> String {
    value.map_or_else(|| "-".to_owned(), |value| value.to_string())
}

fn source_label(source: &tape_core::TrackSource) -> String {
    match source {
        tape_core::TrackSource::LocalFile { path } => format!("local-file {}", path.display()),
        tape_core::TrackSource::CachedBlob { blob_id } => format!("cached-blob {}", blob_id.0),
        tape_core::TrackSource::RemoteBlob { blob_id, node } => {
            format!("remote-blob {} from {}", blob_id.0, node.0)
        }
        tape_core::TrackSource::Missing => "missing".to_owned(),
    }
}

fn ignore_reason_label(reason: &tape_import::IgnoreReason) -> &'static str {
    match reason {
        tape_import::IgnoreReason::NonAudioExtension => "non-audio extension",
    }
}

fn import_outcome_label(kind: &tape_import::ImportOutcomeKind) -> &'static str {
    match kind {
        tape_import::ImportOutcomeKind::ImportedTrack => "imported",
        tape_import::ImportOutcomeKind::AlreadyKnown => "already-known",
        tape_import::ImportOutcomeKind::RefreshedLocalPath => "refreshed-local-path",
        tape_import::ImportOutcomeKind::DuplicatePath => "duplicate-path",
    }
}

fn apply_outcome_label(applied: ApplyOutcome, success: &'static str, duplicate: &'static str) -> &'static str {
    match applied {
        ApplyOutcome::Applied => success,
        ApplyOutcome::Duplicate => duplicate,
    }
}

fn catalog_error(error: tape_catalog::CatalogError) -> io::Error {
    io::Error::other(format!("catalog error: {error:?}"))
}

fn default_blob_dir(db_path: &PathBuf) -> PathBuf {
    let stem = db_path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .filter(|stem| !stem.is_empty())
        .unwrap_or("catalog");
    db_path
        .parent()
        .unwrap_or_else(|| std::path::Path::new("."))
        .join(format!("{stem}.blobs"))
}
