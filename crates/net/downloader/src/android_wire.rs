//! JSON shared with TapeDownloaderHost.kt. Blob ids include their algorithm.
use crate::Job;
use tape_core::ops::BlobId;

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
