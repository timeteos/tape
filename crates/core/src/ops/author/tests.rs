use super::*;
use crate::ops::{BlobId, Cover};

const LAPTOP: DeviceId = DeviceId(1);
const PHONE: DeviceId = DeviceId(2);

fn tag(name: &str) -> OperationKind {
    OperationKind::RegisterTag {
        name: name.into(),
        image: Cover {
            blob: BlobId([5; 32]),
            size: 77,
        },
    }
}

#[test]
fn timestamps_follow_the_wall_clock_and_never_go_back() {
    let mut author = Author::new(LAPTOP);
    let first = author.write(Timestamp(1000), tag("a")).unwrap();
    assert_eq!(first[0].timestamp, Timestamp(1000));
    // The wall clock went back: the timestamp still increases.
    let second = author.write(Timestamp(900), tag("b")).unwrap();
    assert_eq!(second[0].timestamp, Timestamp(1001));
    assert_eq!(second[0].id, OpId::new(LAPTOP, 2));
}

#[test]
fn an_edit_after_a_sync_is_preceded_by_observed() {
    let mut phone = Author::new(PHONE);
    let from_phone = phone.write(Timestamp(5000), tag("p")).unwrap();

    let mut laptop = Author::new(LAPTOP);
    laptop.write(Timestamp(1000), tag("a")).unwrap();
    laptop.observe(&from_phone[0]);
    let written = laptop.write(Timestamp(2000), tag("b")).unwrap();
    assert_eq!(written.len(), 2);
    let expected: Clock = [(PHONE, 1)].into_iter().collect();
    assert_eq!(written[0].kind, OperationKind::Observed { clock: expected });
    // Above the phone's timestamp, though the laptop's clock is behind.
    assert_eq!(written[0].timestamp, Timestamp(5001));
    assert_eq!(written[1].timestamp, Timestamp(5002));
    // Nothing new learned: no second Observed.
    assert_eq!(laptop.write(Timestamp(6000), tag("c")).unwrap().len(), 1);
}

#[test]
fn a_restored_author_continues_where_it_stopped() {
    let mut phone = Author::new(PHONE);
    let from_phone = phone.write(Timestamp(5000), tag("p")).unwrap();
    let mut laptop = Author::new(LAPTOP);
    laptop.observe(&from_phone[0]);
    let written = laptop.write(Timestamp(6000), tag("a")).unwrap();
    let OperationKind::Observed { clock } = &written[0].kind else {
        panic!("expected an Observed first");
    };

    let mut restored = Author::restore(
        LAPTOP,
        laptop.applied().clone(),
        Some((clock.clone(), written[0].id.sequence)),
        written[1].timestamp,
    );
    // Replaying an older own operation does not move anything back.
    restored.observe(&written[0]);
    let next = restored.write(Timestamp(1000), tag("b")).unwrap();
    assert_eq!(next.len(), 1, "no new Observed: nothing new was learned");
    assert_eq!(next[0].id, OpId::new(LAPTOP, 3));
    assert!(next[0].timestamp > written[1].timestamp);
}

#[test]
fn a_device_refuses_to_write_when_its_clock_is_a_day_behind() {
    let mut phone = Author::new(PHONE);
    let future = phone
        .write(Timestamp(10 * MAX_CLOCK_LEAD_MS), tag("2030"))
        .unwrap();
    let mut laptop = Author::new(LAPTOP);
    laptop.observe(&future[0]);
    assert!(matches!(
        laptop.write(Timestamp(1000), tag("a")),
        Err(WriteError::ClockBehind { .. })
    ));
    // Nothing was written.
    assert_eq!(laptop.applied().get(LAPTOP), 0);
}
