//! Each rule of ADR 0001, as a scenario between
//! devices. The comments name the rule being checked.

mod common;

use common::*;
use tape_catalog_model::Replica;
use tape_core::ops::{
    BlobId, DeviceId, DeviceKey, DiscoverySecret, OperationKind, TagValue, TrackValue,
};

#[test]
fn a_removal_keeps_an_addition_its_author_had_not_seen() {
    // ADR 0001, RemoveTagFromTrack; the example of the commit
    // that flattened untags.
    let mut phone = Replica::new(PHONE);
    let mut laptop = Replica::new(LAPTOP);
    let track = register_track(&mut phone, 1_000, "Song", 1);
    let tag = register_tag(&mut phone, 1_001, "jazz");
    write(
        &mut phone,
        1_002,
        OperationKind::AddTagToTrack {
            tag,
            entries: vec![(track, tape_core::ops::Position::first())],
        },
    );
    sync(&phone, &mut laptop);

    // The laptop untags (it saw the first addition); the phone, offline,
    // tags the track again.
    write(
        &mut laptop,
        2_000,
        OperationKind::RemoveTagFromTrack {
            tag,
            tracks: vec![track],
        },
    );
    write(
        &mut phone,
        2_001,
        OperationKind::RemoveTagFromTrack {
            tag,
            tracks: vec![track],
        },
    );
    write(
        &mut phone,
        2_002,
        OperationKind::AddTagToTrack {
            tag,
            entries: vec![(track, tape_core::ops::Position::first())],
        },
    );

    // Arrival order differs on each side.
    let mut laptop_first = laptop.clone();
    let mut phone_first = phone.clone();
    sync(&phone, &mut laptop_first);
    sync(&laptop, &mut phone_first);

    for replica in [&laptop_first, &phone_first] {
        let snapshot = replica.snapshot();
        assert!(snapshot.tracks[&track].tags.contains(&tag));
    }
    assert_eq!(laptop_first.snapshot(), phone_first.snapshot());
}

#[test]
fn a_removal_cancels_every_addition_its_author_had_seen() {
    let mut phone = Replica::new(PHONE);
    let mut laptop = Replica::new(LAPTOP);
    let track = register_track(&mut phone, 1_000, "Song", 1);
    let tag = register_tag(&mut phone, 1_001, "jazz");
    write(
        &mut phone,
        1_002,
        OperationKind::AddTagToTrack {
            tag,
            entries: vec![(track, tape_core::ops::Position::first())],
        },
    );
    sync(&phone, &mut laptop);
    write(
        &mut laptop,
        1_003,
        OperationKind::AddTagToTrack {
            tag,
            entries: vec![(track, tape_core::ops::Position::first())],
        },
    );
    sync(&laptop, &mut phone);

    write(
        &mut phone,
        2_000,
        OperationKind::RemoveTagFromTrack {
            tag,
            tracks: vec![track],
        },
    );
    sync_both(&mut phone, &mut laptop);

    assert!(laptop.snapshot().tracks[&track].tags.is_empty());
    assert_eq!(laptop.snapshot(), phone.snapshot());
}

#[test]
fn concurrent_renames_are_won_by_the_latest_timestamp() {
    // ADR 0001: last writer wins per field, version = (timestamp, device).
    let mut phone = Replica::new(PHONE);
    let mut laptop = Replica::new(LAPTOP);
    let tag = register_tag(&mut laptop, 1_000, "jazz");
    let track = register_track(&mut laptop, 1_001, "Song", 1);
    sync(&laptop, &mut phone);

    // The laptop has seen more, but the phone edits later in time.
    for i in 0..20 {
        write(
            &mut laptop,
            1_100 + i,
            OperationKind::RecordPlay { track, seconds: 0 },
        );
    }
    write(
        &mut laptop,
        2_000,
        OperationKind::SetTagField {
            tag,
            value: TagValue::Name("Jazz".into()),
        },
    );
    write(
        &mut phone,
        5_000,
        OperationKind::SetTagField {
            tag,
            value: TagValue::Name("Smooth jazz".into()),
        },
    );
    sync_both(&mut laptop, &mut phone);

    assert_eq!(laptop.snapshot().tags[&tag].name, "Smooth jazz");
    assert_eq!(laptop.snapshot(), phone.snapshot());
}

#[test]
fn an_edit_wins_over_what_its_author_had_seen_even_with_a_late_clock() {
    // ADR 0001, the timestamp: causality holds with wrong clocks.
    let mut phone = Replica::new(PHONE);
    let mut laptop = Replica::new(LAPTOP);
    let track = register_track(&mut phone, 9_000, "Song", 1);
    write(
        &mut phone,
        9_001,
        OperationKind::SetTrackField {
            track,
            value: TrackValue::Title("Phone title".into()),
        },
    );
    sync(&phone, &mut laptop);
    // The laptop's clock is behind the phone's, but it saw the phone's edit.
    write(
        &mut laptop,
        1_000,
        OperationKind::SetTrackField {
            track,
            value: TrackValue::Title("Laptop title".into()),
        },
    );
    sync_both(&mut laptop, &mut phone);
    assert_eq!(phone.snapshot().tracks[&track].title, "Laptop title");
}

#[test]
fn fields_have_independent_versions() {
    let mut phone = Replica::new(PHONE);
    let mut laptop = Replica::new(LAPTOP);
    let track = register_track(&mut phone, 1_000, "Song", 1);
    sync(&phone, &mut laptop);
    write(
        &mut phone,
        2_000,
        OperationKind::SetTrackField {
            track,
            value: TrackValue::Title("New title".into()),
        },
    );
    // Later, but on another field: must not hide the title change.
    write(
        &mut laptop,
        3_000,
        OperationKind::SetTrackField {
            track,
            value: TrackValue::Year(Some(1999)),
        },
    );
    sync_both(&mut phone, &mut laptop);
    let view = &phone.snapshot().tracks[&track];
    assert_eq!(view.title, "New title");
    assert_eq!(view.year, Some(1999));
    assert_eq!(phone.snapshot(), laptop.snapshot());
}

#[test]
fn an_empty_value_clears_a_field_and_beats_an_older_set() {
    let mut phone = Replica::new(PHONE);
    let mut laptop = Replica::new(LAPTOP);
    let track = register_track(&mut phone, 1_000, "Song", 1);
    sync(&phone, &mut laptop);

    // Phone sets Album at 2_000; laptop clears it at 3_000.
    write(
        &mut phone,
        2_000,
        OperationKind::SetTrackField {
            track,
            value: TrackValue::Album(Some("Older".into())),
        },
    );
    write(
        &mut laptop,
        3_000,
        OperationKind::SetTrackField {
            track,
            value: TrackValue::Album(None),
        },
    );
    // Arrival order differs: laptop receives the older set after its own empty value.
    sync(&phone, &mut laptop);
    sync(&laptop, &mut phone);
    assert_eq!(laptop.snapshot().tracks[&track].album, None);
    assert_eq!(phone.snapshot().tracks[&track].album, None);
    assert_eq!(laptop.snapshot(), phone.snapshot());
}

#[test]
fn deleting_a_tag_wins_over_its_concurrent_uses() {
    // ADR 0001: delete wins for tags.
    let mut phone = Replica::new(PHONE);
    let mut laptop = Replica::new(LAPTOP);
    let track = register_track(&mut laptop, 1_000, "Song", 1);
    let tag = register_tag(&mut laptop, 1_001, "jazz");
    sync(&laptop, &mut phone);

    write(&mut laptop, 2_000, OperationKind::DeleteTag { tag });
    // Later in time, but concurrent: still loses.
    write(
        &mut phone,
        3_000,
        OperationKind::AddTagToTrack {
            tag,
            entries: vec![(track, tape_core::ops::Position::first())],
        },
    );
    write(
        &mut phone,
        3_001,
        OperationKind::SetTagField {
            tag,
            value: TagValue::Name("Jazz".into()),
        },
    );
    write(&mut phone, 3_002, OperationKind::DeleteTag { tag });
    write(
        &mut phone,
        3_003,
        OperationKind::RemoveTagFromTrack {
            tag,
            tracks: vec![track],
        },
    );
    sync_both(&mut laptop, &mut phone);

    for replica in [&laptop, &phone] {
        let snapshot = replica.snapshot();
        assert!(!snapshot.tags.contains_key(&tag));
        assert!(snapshot.tracks[&track].tags.is_empty());
    }
    assert_eq!(laptop.snapshot(), phone.snapshot());
}

#[test]
fn deleting_a_track_wins_over_its_concurrent_uses() {
    // ADR 0001: delete wins for tracks.
    let mut phone = Replica::new(PHONE);
    let mut laptop = Replica::new(LAPTOP);
    let track = register_track(&mut laptop, 1_000, "Song", 1);
    let tag = register_tag(&mut laptop, 1_001, "jazz");
    sync(&laptop, &mut phone);

    write(
        &mut laptop,
        2_000,
        OperationKind::DeleteTrack {
            tracks: vec![track],
        },
    );
    write(
        &mut phone,
        3_000,
        OperationKind::AddTagToTrack {
            tag,
            entries: vec![(track, tape_core::ops::Position::first())],
        },
    );
    write(
        &mut phone,
        3_001,
        OperationKind::RecordPlay { track, seconds: 0 },
    );
    write(
        &mut phone,
        3_002,
        OperationKind::SetTrackField {
            track,
            value: TrackValue::Title("Renamed".into()),
        },
    );
    sync_both(&mut laptop, &mut phone);

    assert!(laptop.snapshot().tracks.is_empty());
    assert_eq!(laptop.snapshot(), phone.snapshot());
}

#[test]
fn importing_a_deleted_file_again_creates_a_new_untagged_track() {
    // ADR 0001: re-import gives a new track, no tags, no listens.
    let mut laptop = Replica::new(LAPTOP);
    let old = register_track(&mut laptop, 1_000, "Song", 1);
    let tag = register_tag(&mut laptop, 1_001, "jazz");
    write(
        &mut laptop,
        1_002,
        OperationKind::AddTagToTrack {
            tag,
            entries: vec![(old, tape_core::ops::Position::first())],
        },
    );
    write(
        &mut laptop,
        1_003,
        OperationKind::RecordPlay {
            track: old,
            seconds: 180,
        },
    );
    write(
        &mut laptop,
        1_004,
        OperationKind::DeleteTrack { tracks: vec![old] },
    );

    let new = register_track(&mut laptop, 2_000, "Song", 1);
    assert_ne!(old, new);
    let view = &laptop.snapshot().tracks[&new];
    assert!(view.tags.is_empty());
    assert!(laptop.snapshot().plays.is_empty());
    assert_eq!(laptop.snapshot().tracks.len(), 1);
}

#[test]
fn the_same_file_imported_on_two_devices_gives_two_tracks() {
    let mut phone = Replica::new(PHONE);
    let mut laptop = Replica::new(LAPTOP);
    let a = register_track(&mut phone, 1_000, "Song", 1);
    let b = register_track(&mut laptop, 1_000, "Song", 1);
    sync_both(&mut phone, &mut laptop);
    let snapshot = phone.snapshot();
    assert_eq!(snapshot.tracks.len(), 2);
    assert_eq!(snapshot.tracks[&a].blob, snapshot.tracks[&b].blob);
    assert_eq!(snapshot, laptop.snapshot());
}

#[test]
fn tags_with_the_same_name_are_both_kept_and_the_later_one_is_numbered() {
    // ADR 0001: "jazz - 1" for the tag with the higher version.
    let mut phone = Replica::new(PHONE);
    let mut laptop = Replica::new(LAPTOP);
    let mut tablet = Replica::new(TABLET);
    let first = register_tag(&mut laptop, 1_000, "jazz");
    let second = register_tag(&mut phone, 2_000, "jazz");
    let third = register_tag(&mut tablet, 3_000, "jazz");
    sync_both(&mut phone, &mut laptop);
    sync_both(&mut tablet, &mut laptop);
    sync_both(&mut phone, &mut laptop);

    let tags = laptop.snapshot().tags;
    assert_eq!(tags[&first].display_name, "jazz");
    assert_eq!(tags[&second].display_name, "jazz - 1");
    assert_eq!(tags[&third].display_name, "jazz - 2");
    assert_eq!(laptop.snapshot(), phone.snapshot());
    assert_eq!(laptop.snapshot(), tablet.snapshot());

    // Renaming the first frees the name.
    write(
        &mut laptop,
        4_000,
        OperationKind::SetTagField {
            tag: first,
            value: TagValue::Name("bebop".into()),
        },
    );
    let tags = laptop.snapshot().tags;
    assert_eq!(tags[&second].display_name, "jazz");
    assert_eq!(tags[&third].display_name, "jazz - 1");
}

#[test]
fn albums_are_computed_from_track_fields() {
    // ADR 0001: albums are not replicated; editing one is one edit per track.
    let mut phone = Replica::new(PHONE);
    let mut laptop = Replica::new(LAPTOP);
    let one = register_track(&mut laptop, 1_000, "One", 1);
    let two = register_track(&mut laptop, 1_001, "Two", 2);
    sync(&laptop, &mut phone);
    assert_eq!(laptop.snapshot().albums.len(), 1);

    for track in [one, two] {
        write(
            &mut laptop,
            2_000,
            OperationKind::SetTrackField {
                track,
                value: TrackValue::Album(Some("Renamed".into())),
            },
        );
    }
    // Imported concurrently with the old album name: stays in the old one.
    register_track(&mut phone, 2_500, "Three", 3);
    sync_both(&mut laptop, &mut phone);

    let titles: Vec<_> = laptop
        .snapshot()
        .albums
        .iter()
        .map(|album| (album.title.clone(), album.tracks))
        .collect();
    assert_eq!(titles, vec![("Album".into(), 1), ("Renamed".into(), 2)]);
    assert_eq!(laptop.snapshot(), phone.snapshot());
}

#[test]
fn listens_add_up_across_devices() {
    let mut phone = Replica::new(PHONE);
    let mut laptop = Replica::new(LAPTOP);
    let track = register_track(&mut laptop, 1_000, "Song", 1);
    sync(&laptop, &mut phone);
    write(
        &mut laptop,
        2_000,
        OperationKind::RecordPlay {
            track,
            seconds: 120,
        },
    );
    write(
        &mut phone,
        2_000,
        OperationKind::RecordPlay { track, seconds: 60 },
    );
    write(
        &mut phone,
        2_001,
        OperationKind::RecordPlay { track, seconds: 0 },
    );
    sync_both(&mut laptop, &mut phone);
    let snapshot = laptop.snapshot();
    assert_eq!(snapshot.plays.len(), 3);
    assert_eq!(snapshot.tracks[&track].listen_count, 3);
    assert_eq!(
        snapshot
            .plays
            .values()
            .map(|play| play.seconds)
            .sum::<u32>(),
        180
    );
    assert!(snapshot.plays.values().all(|play| play.track == track));
    assert_eq!(snapshot, phone.snapshot());

    // Listens recorded on another device are removed with the track, in any order.
    write(
        &mut laptop,
        3_000,
        OperationKind::DeleteTrack {
            tracks: vec![track],
        },
    );
    write(
        &mut phone,
        3_000,
        OperationKind::RecordPlay { track, seconds: 90 },
    );
    sync_both(&mut laptop, &mut phone);
    assert!(laptop.snapshot().plays.is_empty());
    assert_eq!(laptop.snapshot(), phone.snapshot());
}

fn key(n: u8) -> DeviceKey {
    let mut key = [n; 33];
    key[0] = 0x03;
    DeviceKey(key)
}

const TABLET: DeviceId = DeviceId(0x7ab);

fn add_device(replica: &mut Replica, at: u64, device: DeviceId, key: DeviceKey, name: &str) {
    write(
        replica,
        at,
        OperationKind::AddDevice {
            device,
            key,
            name: name.into(),
        },
    );
}

#[test]
fn a_membership_added_on_two_devices_is_one_member_named_by_the_latest() {
    // ADR 0001, AddDevice: the joiner and the member that paired
    // it both write it; the name is last-writer-wins.
    let mut phone = Replica::new(PHONE);
    let mut laptop = Replica::new(LAPTOP);
    add_device(&mut phone, 1_000, TABLET, key(9), "Tablet");
    add_device(&mut laptop, 1_001, TABLET, key(9), "My tablet");
    sync_both(&mut phone, &mut laptop);

    let devices = phone.snapshot().devices;
    assert_eq!(devices.len(), 1);
    assert_eq!(devices[&TABLET].name, "My tablet");
    assert_eq!(devices[&TABLET].key, key(9));
    assert_eq!(phone.snapshot(), laptop.snapshot());
}

#[test]
fn a_description_sets_name_and_platform_and_an_add_never_overrides_it() {
    use tape_core::ops::DevicePlatform;
    // The phone joins and describes itself; the laptop paired it under
    // another name, with an earlier or a later version, delivered before or
    // after the description.
    for add_at in [1_000, 3_000] {
        for add_first in [true, false] {
            let mut phone = Replica::new(PHONE);
            let mut laptop = Replica::new(LAPTOP);
            add_device(&mut phone, 1_000, PHONE, key(9), "Joined name");
            add_device(&mut laptop, add_at, PHONE, key(9), "Paired name");
            write(
                &mut phone,
                2_000,
                OperationKind::DescribeDevice {
                    device: PHONE,
                    name: "Pixel".into(),
                    platform: DevicePlatform::Android,
                },
            );
            if add_first {
                sync(&laptop, &mut phone);
                sync(&phone, &mut laptop);
            } else {
                sync(&phone, &mut laptop);
                sync(&laptop, &mut phone);
            }
            for replica in [&phone, &laptop] {
                let device = &replica.snapshot().devices[&PHONE];
                assert_eq!(device.name, "Pixel");
                assert_eq!(device.platform, Some(DevicePlatform::Android));
            }
            assert_eq!(phone.snapshot(), laptop.snapshot());
        }
    }
}

#[test]
fn removing_a_device_wins_over_its_concurrent_rename_and_is_permanent() {
    // ADR 0001, RemoveDevice.
    let mut phone = Replica::new(PHONE);
    let mut laptop = Replica::new(LAPTOP);
    add_device(&mut phone, 1_000, PHONE, key(9), "Tablet");
    sync(&phone, &mut laptop);
    let tablet = PHONE;

    write(
        &mut laptop,
        2_000,
        OperationKind::RemoveDevice { device: tablet },
    );
    write(
        &mut phone,
        2_001,
        OperationKind::DescribeDevice {
            device: tablet,
            name: "Old tablet".into(),
            platform: tape_core::ops::DevicePlatform::Android,
        },
    );
    sync_both(&mut phone, &mut laptop);
    assert!(phone.snapshot().devices.is_empty());
    assert_eq!(phone.snapshot(), laptop.snapshot());

    // Adding the same membership again, even later and knowingly, changes
    // nothing.
    add_device(&mut phone, 3_000, tablet, key(9), "Tablet");
    sync_both(&mut phone, &mut laptop);
    assert!(laptop.snapshot().devices.is_empty());
}

#[test]
fn a_removed_device_paired_again_is_a_member_under_a_new_id() {
    // ADR 0001, RemoveDevice: it removes a membership, not a key.
    let mut phone = Replica::new(PHONE);
    let mut laptop = Replica::new(LAPTOP);
    add_device(&mut phone, 1_000, TABLET, key(9), "Tablet");
    sync(&phone, &mut laptop);
    write(
        &mut laptop,
        2_000,
        OperationKind::RemoveDevice { device: TABLET },
    );
    sync_both(&mut phone, &mut laptop);

    let again = DeviceId(0x7ac);
    add_device(&mut phone, 3_000, again, key(9), "Tablet");
    sync_both(&mut phone, &mut laptop);
    let devices = laptop.snapshot().devices;
    assert_eq!(devices.len(), 1);
    assert_eq!(devices[&again].key, key(9));
    assert_eq!(phone.snapshot(), laptop.snapshot());
}

#[test]
fn operations_of_a_removed_device_relayed_later_are_applied() {
    // ADR 0001, RemoveDevice: removal stops syncing with the key,
    // it does not filter operations. The laptop removes the tablet; the
    // phone, which had not heard of it, still syncs with the tablet and
    // relays its tag.
    let mut laptop = Replica::new(LAPTOP);
    let mut phone = Replica::new(PHONE);
    let mut tablet = Replica::new(TABLET);
    add_device(&mut laptop, 1_000, TABLET, key(9), "Tablet");
    sync(&laptop, &mut phone);
    sync(&laptop, &mut tablet);
    write(
        &mut laptop,
        2_000,
        OperationKind::RemoveDevice { device: TABLET },
    );
    write(
        &mut tablet,
        2_001,
        OperationKind::RegisterTag {
            name: "written after".into(),
            image: tape_core::ops::Cover {
                blob: tape_core::BlobId([5; 32]),
                size: 77,
            },
        },
    );
    sync(&tablet, &mut phone);
    sync_both(&mut phone, &mut laptop);
    let names: Vec<String> = laptop
        .snapshot()
        .tags
        .values()
        .map(|tag| tag.name.clone())
        .collect();
    assert_eq!(names, vec!["written after".to_owned()]);
    assert!(laptop.snapshot().devices.is_empty());
    assert_eq!(phone.snapshot(), laptop.snapshot());
}

#[test]
fn removing_an_old_membership_concurrently_with_a_new_one_keeps_the_new_one() {
    // The phone pairs the tablet again (new id) while the laptop, unaware,
    // removes the tablet's old id.
    let mut phone = Replica::new(PHONE);
    let mut laptop = Replica::new(LAPTOP);
    add_device(&mut phone, 1_000, TABLET, key(9), "Tablet");
    sync(&phone, &mut laptop);

    let again = DeviceId(0x7ac);
    write(
        &mut phone,
        2_000,
        OperationKind::RemoveDevice { device: TABLET },
    );
    add_device(&mut phone, 2_001, again, key(9), "Tablet");
    write(
        &mut laptop,
        2_002,
        OperationKind::RemoveDevice { device: TABLET },
    );
    sync_both(&mut phone, &mut laptop);
    let devices = laptop.snapshot().devices;
    assert_eq!(devices.keys().copied().collect::<Vec<_>>(), vec![again]);
    assert_eq!(phone.snapshot(), laptop.snapshot());
}

#[test]
fn the_first_discovery_secret_wins() {
    // ADR 0001, InitializeDiscoverySecret.
    let mut phone = Replica::new(PHONE);
    let mut laptop = Replica::new(LAPTOP);
    assert_eq!(phone.snapshot().discovery_secret, None);
    write(
        &mut laptop,
        1_000,
        OperationKind::InitializeDiscoverySecret {
            secret: DiscoverySecret([1; 32]),
        },
    );
    sync(&laptop, &mut phone);
    // Conflicting later initializations cannot replace the creation secret.
    write(
        &mut phone,
        2_001,
        OperationKind::InitializeDiscoverySecret {
            secret: DiscoverySecret([3; 32]),
        },
    );
    write(
        &mut laptop,
        2_000,
        OperationKind::InitializeDiscoverySecret {
            secret: DiscoverySecret([2; 32]),
        },
    );
    sync_both(&mut phone, &mut laptop);
    assert_eq!(
        laptop.snapshot().discovery_secret,
        Some(DiscoverySecret([1; 32]))
    );
    assert_eq!(phone.snapshot(), laptop.snapshot());
}

const SONG: u8 = 7;

fn blob(n: u8) -> BlobId {
    BlobId([n; 32])
}

#[test]
fn acquiring_then_releasing_a_file_adds_then_removes_the_device() {
    // ADR 0001, AcquiredFiles and ReleasedFiles.
    let mut laptop = Replica::new(LAPTOP);
    let track = register_track(&mut laptop, 1_000, "Song", SONG);
    assert_eq!(laptop.library().is_local(track, LAPTOP), Some(false));

    write(
        &mut laptop,
        1_001,
        OperationKind::AcquiredFiles {
            blobs: vec![blob(SONG)],
        },
    );
    assert_eq!(laptop.library().holders(blob(SONG)), [LAPTOP].into());
    assert_eq!(laptop.library().is_local(track, LAPTOP), Some(true));
    assert_eq!(laptop.library().is_local(track, PHONE), Some(false));

    write(
        &mut laptop,
        1_002,
        OperationKind::ReleasedFiles {
            blobs: vec![blob(SONG)],
        },
    );
    assert!(laptop.library().holders(blob(SONG)).is_empty());
    assert_eq!(laptop.library().is_local(track, LAPTOP), Some(false));
}

#[test]
fn each_device_keeps_its_own_row_and_a_release_removes_only_the_authors() {
    let mut laptop = Replica::new(LAPTOP);
    let mut phone = Replica::new(PHONE);
    write(
        &mut laptop,
        1_000,
        OperationKind::AcquiredFiles {
            blobs: vec![blob(SONG)],
        },
    );
    write(
        &mut phone,
        1_001,
        OperationKind::AcquiredFiles {
            blobs: vec![blob(SONG)],
        },
    );
    sync_both(&mut phone, &mut laptop);
    assert_eq!(laptop.library().holders(blob(SONG)), [LAPTOP, PHONE].into());
    assert_eq!(
        laptop.library().remote_storage(),
        phone.library().remote_storage()
    );

    write(
        &mut phone,
        2_000,
        OperationKind::ReleasedFiles {
            blobs: vec![blob(SONG)],
        },
    );
    sync_both(&mut phone, &mut laptop);
    assert_eq!(laptop.library().holders(blob(SONG)), [LAPTOP].into());
    assert_eq!(phone.library().holders(blob(SONG)), [LAPTOP].into());
}

#[test]
fn deleting_a_track_leaves_the_reported_files() {
    let mut laptop = Replica::new(LAPTOP);
    let track = register_track(&mut laptop, 1_000, "Song", SONG);
    write(
        &mut laptop,
        1_001,
        OperationKind::AcquiredFiles {
            blobs: vec![blob(SONG)],
        },
    );
    write(
        &mut laptop,
        1_002,
        OperationKind::DeleteTrack {
            tracks: vec![track],
        },
    );
    assert_eq!(laptop.library().holders(blob(SONG)), [LAPTOP].into());
    assert_eq!(laptop.library().is_local(track, LAPTOP), None);
}

#[test]
fn a_release_without_a_report_changes_nothing() {
    let mut laptop = Replica::new(LAPTOP);
    write(
        &mut laptop,
        1_000,
        OperationKind::ReleasedFiles {
            blobs: vec![blob(SONG)],
        },
    );
    assert!(laptop.library().remote_storage().is_empty());
}

#[test]
fn the_rows_of_a_removed_device_stay() {
    let mut laptop = Replica::new(LAPTOP);
    let mut phone = Replica::new(PHONE);
    add_device(&mut laptop, 1_000, PHONE, key(2), "Phone");
    sync(&laptop, &mut phone);
    write(
        &mut phone,
        2_000,
        OperationKind::AcquiredFiles {
            blobs: vec![blob(SONG)],
        },
    );
    write(
        &mut laptop,
        2_001,
        OperationKind::RemoveDevice { device: PHONE },
    );
    sync_both(&mut phone, &mut laptop);
    assert!(laptop.snapshot().devices.is_empty());
    assert_eq!(laptop.library().holders(blob(SONG)), [PHONE].into());
    assert_eq!(
        laptop.library().remote_storage(),
        phone.library().remote_storage()
    );
}
#[test]
fn positions_survive_untag_and_concurrent_moves_but_not_deletions() {
    use tape_core::ops::Position;
    let mut phone = Replica::new(PHONE);
    let mut laptop = Replica::new(LAPTOP);
    let track = register_track(&mut phone, 1000, "Song", 1);
    let tag = register_tag(&mut phone, 1001, "playlist");
    write(
        &mut phone,
        1002,
        OperationKind::AddTagToTrack {
            tag,
            entries: vec![(track, Position::first())],
        },
    );
    sync(&phone, &mut laptop);
    let later = Position::first().after().unwrap();
    write(
        &mut phone,
        2000,
        OperationKind::RemoveTagFromTrack {
            tag,
            tracks: vec![track],
        },
    );
    write(
        &mut laptop,
        2001,
        OperationKind::MoveTrackInTag {
            track,
            tag,
            position: later.clone(),
        },
    );
    sync_both(&mut phone, &mut laptop);
    assert_eq!(phone.snapshot(), laptop.snapshot());
    assert!(phone.snapshot().tracks[&track].tags.is_empty());
    assert_eq!(phone.snapshot().positions[&(tag, track)].0, later);
    let last = later.after().unwrap();
    write(
        &mut phone,
        3000,
        OperationKind::MoveTrackInTag {
            track,
            tag,
            position: last.clone(),
        },
    );
    assert_eq!(phone.snapshot().positions[&(tag, track)].0, last);
    sync(&phone, &mut laptop);
    for delete_track in [true, false] {
        let mut deleting = phone.clone();
        let mut moving = laptop.clone();
        let kind = if delete_track {
            OperationKind::DeleteTrack {
                tracks: vec![track],
            }
        } else {
            OperationKind::DeleteTag { tag }
        };
        write(&mut deleting, 4000, kind);
        write(
            &mut moving,
            4001,
            OperationKind::MoveTrackInTag {
                track,
                tag,
                position: last.after().unwrap(),
            },
        );
        sync_both(&mut deleting, &mut moving);
        assert_eq!(deleting.snapshot(), moving.snapshot());
        assert!(deleting.snapshot().positions.is_empty());
    }
}
