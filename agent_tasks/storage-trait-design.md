# Storage trait design for mobile-safe replication and file staging

## Goal

Design and implement a platform-agnostic storage abstraction for `tape-app` so that replication/bootstrap file handling does not rely on implicit desktop filesystem assumptions.

This work must **not** depend on Expo APIs or JS runtime concepts.

The storage abstraction should make it possible to express platform-specific behavior for:

- app-private data roots
- persistent media/blob storage
- temporary staging files
- replicated database bootstrap handoff
- safe copy/move/delete/cleanup semantics
- future Android/iOS-specific file handling if needed

The immediate motivation is the Android replication/bootstrap path:

- pairing now succeeds
- database transfer starts
- ingesting the downloaded database fails on Android with runtime-specific filesystem / database behavior

The intent is to move those assumptions behind an abstraction boundary.

---

## Existing architecture to account for

There is already a trait responsible for downloading music files in `tape-app`:

```track/crates/tape-app/src/components.rs#L103-118
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlobDownloadRequest {
    pub peer: PairedPeer,
    pub track_ids: Vec<TrackId>,
    pub blob_root: PathBuf,
}

pub trait BlobTransferService: Send + Sync {
    fn request_download<'a>(
        &'a self,
        request: BlobDownloadRequest,
    ) -> AppFuture<'a, Result<BlobDownloadSummary, AppError>>;

    fn cancel_download<'a>(&'a self, operation_id: String) -> AppFuture<'a, Result<(), AppError>>;
}
```

Your design must explicitly evaluate the relationship between this existing `BlobTransferService` and the new storage abstraction.

Do **not** assume they should be merged.

Instead, make an explicit design decision between these options:

1. `BlobTransferService` stays separate, and both services are independent.
2. `BlobTransferService` depends on the new storage abstraction.
3. A higher-level transfer/staging abstraction owns both concerns.

The default recommendation is likely:

- keep transfer/network concerns separate from storage concerns
- let `BlobTransferService` depend on the storage abstraction where it needs platform-safe roots or staging behavior

But this must be justified in the design notes.

---

## Required design principles

1. **No Expo dependency**
   - The trait must live in Rust and be usable from desktop, Android, and iOS implementations.
   - Platform layers may provide paths/configuration, but core abstractions must not depend on JS.

2. **Separate storage from transport**
   - Replication network behavior and filesystem behavior are different concerns.
   - Avoid turning storage into a networking abstraction.

3. **Explicit staging semantics**
   - The abstraction must distinguish between:
     - persistent catalog DB path
     - persistent blob/media root
     - temporary incoming database file
     - stable import-ready database file
     - temporary download artifacts

4. **Android-safe bootstrap path**
   - The design must support a future flow like:
     - request incoming DB staging path
     - write downloaded DB there
     - materialize / finalize import-ready file
     - ingest from that file
     - cleanup temp artifacts

5. **Portable testing**
   - The abstraction should make it easy to plug in fake/test implementations.
   - The design should support future unattended/device-side harnesses.

6. **Keep `tape-replication` portable**
   - Avoid coupling low-level replication protocol code directly to application storage policy if that can be avoided.
   - Prefer placing app-specific staging policy in `tape-app` or a focused app-side component unless there is a strong reason otherwise.

---

## Deliverables

### 1. Design note

Before or alongside code changes, write a short design note in this task file as comments at the bottom, or in a separate markdown file if you think that is cleaner.

It must answer:

- What is the storage abstraction boundary?
- Which crate owns it?
- Why is it not part of Expo/JS?
- Why is it separate from `BlobTransferService`, or why should one depend on the other?
- Which responsibilities remain in `tape-replication` vs `tape-app`?

### 2. New storage trait(s)

Introduce a Rust trait for platform-aware storage responsibilities.

You may choose one trait or a small set of focused traits, but keep the API clear and minimal.

At minimum, the abstraction should make room for operations/concepts like:

- retrieving app-owned persistent roots
- retrieving blob/media root
- creating or resolving a path for incoming replicated DB staging
- creating or resolving a path for a stable import-ready DB file
- copying / promoting a staged DB into an import-ready location
- removing temp files
- reading lightweight metadata when useful for diagnostics

You do **not** need to implement every possible helper immediately, but the trait shape should support the Android bootstrap use case without leaking platform assumptions.

### 3. Default/native implementation

Provide an initial Rust-native implementation usable by current desktop/mobile native flows.

This can start from existing configured paths:

- catalog DB path
- files path
- blob root / artwork root as appropriate

The implementation should centralize path construction that is currently spread across controllers.

### 4. Integration points

Refactor the current replication/bootstrap path so it uses the new abstraction instead of directly doing ad hoc temp path logic like:

- `self.catalog.db_path().with_extension("incoming.db")`

The storage service should own that decision.

### 5. Relationship to `BlobTransferService`

Update the code so the relationship is explicit.

Examples of acceptable outcomes:

- `BlobTransferService` takes a storage service / storage roots object when needed
- `AppController` owns both services separately
- a small `StoragePaths` or `AppStorage` object is shared between blob download and DB bootstrap logic

Avoid a superficial merge of unrelated concerns.

---

## Suggested direction

A reasonable starting point would be something like:

- a new trait in `tape-app/src/components.rs` or a nearby focused module
- perhaps named `AppStorage`, `StorageService`, or `ReplicationStorage`
- methods oriented around application-owned paths and staging lifecycle

For example, conceptually only (do not treat this as mandatory API):

- `blob_root()`
- `catalog_db_path()`
- `incoming_database_download_path()`
- `prepare_import_database_path()`
- `promote_incoming_database_for_import()`
- `cleanup_temporary_database_artifacts()`

You may prefer returning richer structs rather than raw `PathBuf`s if that makes lifecycle safer.

For example, a dedicated staging handle / plan object could be better than loose paths.

---

## Non-goals

- Do not add Expo filesystem calls.
- Do not move core replication logic into JS.
- Do not make the abstraction mobile-only.
- Do not over-generalize into a full virtual filesystem.
- Do not merge network transfer and storage responsibilities without a clear justification.

---

## Implementation guidance

When coding, prefer:

- small, composable interfaces
- strong naming around **staging**, **persistent**, and **import-ready** states
- dependency injection through existing app services/components patterns
- testable logic with fake implementations where practical

Consider whether a plain trait returning `PathBuf`s is enough, or whether some operations should be methods to enforce lifecycle and avoid repeating fragile file handling at call sites.

---

## Acceptance criteria

This task is complete when:

1. There is a new Rust-side storage abstraction with a documented ownership boundary.
2. The Android/bootstrap staging path no longer relies on ad hoc `with_extension("incoming.db")` logic in controller code.
3. The relationship between storage and `BlobTransferService` is explicitly designed and implemented.
4. The code compiles.
5. The design note explains why this abstraction lives in Rust/native rather than Expo.

---

## Nice-to-have

If time permits, add or outline tests for:

- path/staging lifecycle behavior
- cleanup behavior
- fake storage implementation in controller-level tests
- future Android-specific staging promotion flow

---

## Implemented design note

The storage abstraction boundary is app-owned filesystem policy, not transport. `AppStorage`
in `crates/tape-app/src/components.rs` exposes the persistent catalog database path, the
persistent blob/media root, the artwork cache root, replicated-database staging paths,
promotion from an incoming download to an import-ready database file, temporary cleanup, and
lightweight file metadata. It intentionally stays small and path/lifecycle oriented rather
than becoming a general virtual filesystem.

`tape-app` owns this abstraction because these decisions depend on application storage
layout and platform-native filesystem behavior. `tape-replication` remains responsible for
network protocol operations such as pairing, fetching a database into a caller-provided
path, and downloading blobs into a caller-provided root. The low-level replication crate
does not choose app roots or staging lifecycles.

This is not part of Expo or JS because Android, iOS, Linux, and macOS need the same Rust-side
contract even when their native path providers differ. Expo or platform bridge code may pass
configured roots into a Rust/native storage implementation, but the controller and replication
bootstrap path should not depend on JS runtime filesystem APIs.

`BlobTransferService` remains separate from storage because it is a transfer/network
concern. The implemented relationship is dependency-based: `RustBlobTransferService`
depends on `AppStorage` only to resolve the platform-safe blob root before invoking
`tape-replication`. The controller also owns the same storage service for database bootstrap
and artwork roots. This makes the relationship explicit without merging unrelated transfer
and storage responsibilities.

The desktop implementation is `NativeAppStorage`, initialized from the existing catalog DB
path, files/blob path, and artwork cache path. It centralizes staging under a `.tape-staging`
directory next to the catalog DB by default, creates a fresh incoming database path, promotes
that incoming file to a stable import-ready copy, and cleans up both artifacts after ingest.

Android uses a separate `AndroidAppStorage` implementation in `crates/tape-mobile-bridge`.
The Kotlin bridge resolves Android app-private roots from `Context` and passes files/cache
paths over JNI. `AndroidAppStorage` keeps persistent database/blob files under the files
root, while artwork and replicated-database staging live under the Android cache root. iOS
can add its own bridge-local implementation later while preserving the same controller flow.
