//! JSON shared with TapeDownloaderHost.kt. Blob ids include their algorithm.
use crate::{Event, Job};
use tape_core::ops::BlobId;

/// The reason of the `Failed` event synthesized for a cancelled job.
pub(crate) const CANCELLED: &str = "cancelled";

pub(crate) fn jobs(jobs: &[Job]) -> String {
    serde_json::Value::Array(
        jobs.iter()
            .map(|job| {
                serde_json::json!({
                    "id": job.id.to_text(), "url": job.url,
                    "destination": job.destination, "size": job.size,
                })
            })
            .collect(),
    )
    .to_string()
}
pub(crate) fn ids(ids: &[BlobId]) -> String {
    serde_json::json!(ids.iter().map(|id| id.to_text()).collect::<Vec<_>>()).to_string()
}
pub(crate) fn parse_ids(data: &str) -> Result<Vec<BlobId>, String> {
    let ids: Vec<String> = serde_json::from_str(data).map_err(|error| error.to_string())?;
    ids.iter()
        .map(|id| BlobId::parse_text(id).map_err(|error| error.to_string()))
        .collect()
}

/// The per-job enqueue failures a submit reply carries: `[{"id", "reason"}]`
/// for each job WorkManager did not record (accepted jobs are absent).
pub(crate) fn parse_failures(data: &str) -> Result<Vec<Event>, String> {
    let values: Vec<serde_json::Value> =
        serde_json::from_str(data).map_err(|error| error.to_string())?;
    values
        .iter()
        .map(|value| {
            let id = value["id"]
                .as_str()
                .ok_or_else(|| "submit failure without an id".to_owned())?;
            let id = BlobId::parse_text(id).map_err(|error| error.to_string())?;
            let reason = value["reason"].as_str().unwrap_or("could not enqueue download");
            Ok(Event::Failed {
                id,
                reason: reason.to_owned(),
            })
        })
        .collect()
}

/// Every job failed with `reason`: a submit that never reached WorkManager.
pub(crate) fn all_failed(jobs: &[Job], reason: &str) -> Vec<Event> {
    jobs.iter()
        .map(|job| Event::Failed {
            id: job.id,
            reason: reason.to_owned(),
        })
        .collect()
}

/// Every id failed as cancelled: a cancel that never reached WorkManager.
/// A duplicate of a `Failed` Kotlin did send is harmless: transfer settles
/// by the file and ignores an event for a blob it no longer tracks.
pub(crate) fn all_cancelled(ids: &[BlobId]) -> Vec<Event> {
    ids.iter()
        .map(|id| Event::Failed {
            id: *id,
            reason: CANCELLED.to_owned(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ids_round_trip_with_algorithm_and_reject_invalid_ids() {
        let id = BlobId([7; 32]);
        assert_eq!(parse_ids(&ids(&[id])).unwrap(), vec![id]);
        assert!(parse_ids(r#"["bad"]"#).is_err());
        assert!(parse_ids("{}").is_err());
    }
    #[test]
    fn submit_failures_become_failed_events() {
        let (one, two) = (BlobId([1; 32]), BlobId([2; 32]));
        let data = serde_json::json!([
            {"id": one.to_text(), "reason": "no space"},
            {"id": two.to_text()},
        ])
        .to_string();
        assert_eq!(
            parse_failures(&data).unwrap(),
            vec![
                Event::Failed {
                    id: one,
                    reason: "no space".into(),
                },
                Event::Failed {
                    id: two,
                    reason: "could not enqueue download".into(),
                },
            ]
        );
        assert_eq!(parse_failures("[]").unwrap(), vec![]);
        assert!(parse_failures(r#"[{"id":"bad","reason":"x"}]"#).is_err());
        assert!(parse_failures("{}").is_err());
    }
    #[test]
    fn wholesale_failures_cover_every_job_and_id() {
        let jobs = vec![
            Job {
                id: BlobId([1; 32]),
                url: "https://[::1]/t/a/b".into(),
                destination: "/data/a".into(),
                size: 1,
            },
            Job {
                id: BlobId([2; 32]),
                url: "https://[::1]/t/a/c".into(),
                destination: "/data/b".into(),
                size: 2,
            },
        ];
        assert_eq!(
            all_failed(&jobs, "host missing"),
            jobs.iter()
                .map(|job| Event::Failed {
                    id: job.id,
                    reason: "host missing".into(),
                })
                .collect::<Vec<_>>()
        );
        assert_eq!(
            all_cancelled(&[jobs[0].id]),
            vec![Event::Failed {
                id: jobs[0].id,
                reason: CANCELLED.into(),
            }]
        );
    }
    #[test]
    fn job_preserves_paths_urls_and_large_sizes() {
        let job = Job {
            id: BlobId([3; 32]),
            url: "https://[::1]:4400/t/ticket/blob".into(),
            destination: "/data/files/a \"song\".flac".into(),
            size: 1_u64 << 40,
        };
        let value: serde_json::Value =
            serde_json::from_str(&jobs(std::slice::from_ref(&job))).unwrap();
        assert_eq!(value[0]["id"], job.id.to_text());
        assert_eq!(value[0]["destination"], job.destination.to_str().unwrap());
        assert_eq!(value[0]["size"], job.size);
        assert_eq!(value[0]["url"], job.url);
    }
}
