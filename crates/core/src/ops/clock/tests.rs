use super::*;

const A: DeviceId = DeviceId(1);
const B: DeviceId = DeviceId(2);

#[test]
fn versions_compare_timestamps_then_devices() {
    let early = Version {
        timestamp: Timestamp(10),
        device: B,
    };
    let late = Version {
        timestamp: Timestamp(11),
        device: A,
    };
    let tie = Version {
        timestamp: Timestamp(10),
        device: A,
    };
    assert!(late > early);
    assert!(early > tie);
}

#[test]
fn clocks_cover_and_merge() {
    let small: Clock = [(A, 2)].into_iter().collect();
    let big: Clock = [(A, 3), (B, 1)].into_iter().collect();
    assert!(big.covers(&small));
    assert!(!small.covers(&big));
    let mut merged = small.clone();
    merged.merge(&big);
    assert_eq!(merged, big);
    assert!(big.contains(OpId::new(B, 1)));
    assert!(!big.contains(OpId::new(B, 2)));
    assert_eq!(big.total(), 4);
}
