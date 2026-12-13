//! Tracks of one album that are the same audio file, or likely the same
//! recording. The same song on another album (a compilation, a live album)
//! is not a duplicate.
use super::text::{fold, name_key};
use super::{Finding, FindingKind, Track};
use std::collections::BTreeMap;

pub(super) fn check(tracks: &[Track], findings: &mut Vec<Finding>) {
    let mut blobs = BTreeMap::<_, Vec<&Track>>::new();
    let mut likely: BTreeMap<(String, String, String), Vec<&Track>> = BTreeMap::new();
    for t in tracks {
        let album = t.album.as_deref().map(name_key).unwrap_or_default();
        blobs.entry((t.blob_id, album.clone())).or_default().push(t);
        likely
            .entry((fold(&t.artists.display()), fold(&t.title), album))
            .or_default()
            .push(t);
    }
    for ((blob, album), ts) in blobs {
        if ts.len() > 1 {
            findings.push(Finding {
                key: format!("exact:{blob}:{album}"),
                kind: FindingKind::Duplicates,
                tracks: ts.iter().map(|t| t.id.clone()).collect(),
                subject: format!("{} · {}", ts[0].title, ts[0].artists),
                reason: "Same normalized audio file, possibly with different metadata".into(),
                fix: None,
                exact: true,
            });
        }
    }
    for (_, mut ts) in likely {
        ts.sort_by_key(|t| (t.duration_seconds, t.id.clone()));
        // Duration windows are anchored, not transitively chained: 100/102/104
        // must not become one group whose endpoints differ by four seconds.
        let mut start = 0;
        while start < ts.len() {
            let mut end = start + 1;
            while end < ts.len()
                && ts[start]
                    .duration_seconds
                    .abs_diff(ts[end].duration_seconds)
                    <= 2
            {
                end += 1;
            }
            let group = &ts[start..end];
            // A group of one file is already an exact finding above.
            if group.len() > 1 && !group.iter().all(|t| t.blob_id == group[0].blob_id) {
                findings.push(Finding {
                    key: format!("duplicates:{}", group[0].id.0),
                    kind: FindingKind::Duplicates,
                    tracks: group.iter().map(|t| t.id.clone()).collect(),
                    subject: format!("{} · {}", group[0].title, group[0].artists),
                    reason: "Same album, similar title, artist and duration; compare versions \
                             before deciding"
                        .into(),
                    fix: None,
                    exact: false,
                });
            }
            start = end;
        }
    }
}
