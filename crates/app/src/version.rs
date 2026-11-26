//! Opaque, type-tagged state version tokens (ADR 0015).
//!
//! Each stateful command domain (`Catalog`, `Tracklist`, `Player`) publishes a
//! [`Version<S>`] in its view model. Commands whose meaning depends on that
//! state require the matching `Version<S>`, preventing stale-view mutations
//! without forcing frontends to reconstruct core state.

use std::fmt;
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Deserializer, Serialize, Serializer};

static NEXT_VERSION: AtomicU64 = AtomicU64::new(1);

/// Marker for the catalog view state (listing, filter, sort, or open detail page).
pub enum Catalog {}

/// Marker for the tracklist structure (tape entries, head, and added queue).
pub enum Tracklist {}

/// Marker for the currently loaded track occurrence in the player.
pub enum Player {}

pub type CatalogVersion = Version<Catalog>;
pub type TracklistVersion = Version<Tracklist>;
pub type PlayerVersion = Version<Player>;

/// An opaque, process-wide monotonic token identifying one version of state `S`.
///
/// Only `tape-app` can mint live tokens via [`Version::next`]. [`Default`]
/// returns the sentinel `0`, which is never minted and therefore never matches
/// any live state.
///
/// Serializes as a decimal string so JavaScript frontends never lose precision
/// on 64-bit integers.
pub struct Version<S> {
    raw: u64,
    _state: PhantomData<fn() -> S>,
}

impl<S> Version<S> {
    pub(crate) fn next() -> Self {
        let raw = NEXT_VERSION.fetch_add(1, Ordering::Relaxed);
        debug_assert_ne!(raw, 0, "state version counter wrapped");
        Self {
            raw,
            _state: PhantomData,
        }
    }
}

impl<S> Clone for Version<S> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<S> Copy for Version<S> {}

impl<S> PartialEq for Version<S> {
    fn eq(&self, other: &Self) -> bool {
        self.raw == other.raw
    }
}

impl<S> Eq for Version<S> {}

impl<S> Hash for Version<S> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.raw.hash(state);
    }
}

impl<S> Default for Version<S> {
    fn default() -> Self {
        Self {
            raw: 0,
            _state: PhantomData,
        }
    }
}

impl<S> fmt::Debug for Version<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Version({})", self.raw)
    }
}

impl<S> fmt::Display for Version<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.raw)
    }
}

impl<S> Serialize for Version<S> {
    fn serialize<Ser: Serializer>(&self, serializer: Ser) -> Result<Ser::Ok, Ser::Error> {
        serializer.serialize_str(&self.raw.to_string())
    }
}

impl<'de, S> Deserialize<'de> for Version<S> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        let raw = text.parse::<u64>().map_err(serde::de::Error::custom)?;
        Ok(Self {
            raw,
            _state: PhantomData,
        })
    }
}

struct MappedVersion<S> {
    raw: u64,
    version: Version<S>,
}

/// Bridges an internal `tape-player` `u64` identifier (tracklist version or
/// current occurrence id) to a process-wide [`Version<S>`].
pub(crate) struct VersionMap<S> {
    inner: Arc<Mutex<Option<MappedVersion<S>>>>,
}

impl<S> Clone for VersionMap<S> {
    fn clone(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
        }
    }
}

impl<S> Default for VersionMap<S> {
    fn default() -> Self {
        Self {
            inner: Arc::new(Mutex::new(None)),
        }
    }
}

impl<S> VersionMap<S> {
    /// For a strictly monotonic raw counter (such as `Tracklist::version()`):
    /// returns the existing token if `raw` matches, mints a new token if `raw`
    /// advanced, or returns `None` if `raw` is older than what was already seen.
    pub(crate) fn version_for_monotonic(&self, raw: u64) -> Option<Version<S>> {
        let mut slot = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        match &*slot {
            Some(entry) if raw == entry.raw => Some(entry.version),
            Some(entry) if raw < entry.raw => None,
            _ => {
                let version = Version::next();
                *slot = Some(MappedVersion { raw, version });
                Some(version)
            }
        }
    }

    /// For an optional identifier that may revisit an earlier value (such as
    /// `PlaybackState::current_occurrence` when jumping back in history): clears
    /// on `None`, keeps the token while the value is unchanged, and mints a
    /// fresh token whenever the value changes.
    pub(crate) fn sync_optional(&self, raw: Option<u64>) -> Option<Version<S>> {
        let mut slot = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        match (raw, &*slot) {
            (None, _) => {
                *slot = None;
                None
            }
            (Some(raw), Some(entry)) if raw == entry.raw => Some(entry.version),
            (Some(raw), _) => {
                let version = Version::next();
                *slot = Some(MappedVersion { raw, version });
                Some(version)
            }
        }
    }

    /// Resolves `version` to its underlying raw id if it still matches the
    /// latest published token.
    pub(crate) fn raw_for(&self, version: Version<S>) -> Option<u64> {
        let slot = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        match &*slot {
            Some(entry) if entry.version == version => Some(entry.raw),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_version_never_matches_minted_tokens() {
        let sentinel = CatalogVersion::default();
        let live = CatalogVersion::next();
        assert_ne!(sentinel, live);
        assert_ne!(live, CatalogVersion::next());
    }

    #[test]
    fn version_serializes_as_decimal_string_and_round_trips() {
        let v = TracklistVersion::next();
        let json = serde_json::to_string(&v).unwrap();
        assert!(json.starts_with('"') && json.ends_with('"'));
        let decoded: TracklistVersion = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, v);
        assert!(serde_json::from_str::<TracklistVersion>("\"not-a-number\"").is_err());
    }

    #[test]
    fn monotonic_map_mints_on_advance_and_rejects_older_raw_values() {
        let map = VersionMap::<Tracklist>::default();
        let v0 = map.version_for_monotonic(0).unwrap();
        assert_eq!(map.version_for_monotonic(0), Some(v0));
        assert_eq!(map.raw_for(v0), Some(0));
        assert_eq!(map.raw_for(TracklistVersion::default()), None);

        let v1 = map.version_for_monotonic(1).unwrap();
        assert_ne!(v0, v1);
        assert_eq!(map.raw_for(v0), None);
        assert_eq!(map.raw_for(v1), Some(1));
        assert_eq!(map.version_for_monotonic(0), None);
    }

    #[test]
    fn optional_map_mints_fresh_token_when_revisiting_an_occurrence() {
        let map = VersionMap::<Player>::default();
        let first = map.sync_optional(Some(10)).unwrap();
        assert_eq!(map.sync_optional(Some(10)), Some(first));
        let second = map.sync_optional(Some(20)).unwrap();
        assert_ne!(first, second);
        let revisited = map.sync_optional(Some(10)).unwrap();
        assert_ne!(first, revisited);
        assert_eq!(map.raw_for(first), None);
        assert_eq!(map.raw_for(revisited), Some(10));

        assert_eq!(map.sync_optional(None), None);
        assert_eq!(map.raw_for(revisited), None);
    }
}
