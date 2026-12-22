use super::*;
use crate::{AppCommand, ExportScope, ShareCommand, ShareView};

fn open(dir: &Path, name: &str) -> TapeApp {
    open_networked_app(
        dir,
        name,
        None,
        TapeAppServices {
            importer: Some(Arc::new(tape_import_export::FileImporter)),
            ..storage_services(dir, None)
        },
    )
}

fn share(view: &AppCommandView, command: ShareCommand) {
    view.commands.dispatch(AppCommand::Share(command)).unwrap();
}

fn wait(view: &AppCommandView, wanted: impl Fn(&ShareView) -> bool) -> ShareView {
    let status = wait_for(view.views.status.updates.clone(), |s| {
        s.share
            .as_ref()
            .is_some_and(|v| matches!(v, ShareView::Failed(_)) || wanted(v))
    });
    let view = status.share.unwrap();
    assert!(wanted(&view), "{view:?}");
    view
}

fn start(source: &TapeApp, from: &AppCommandView, to: &AppCommandView) {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../media/import-export/tests/fixtures/sine.flac");
    import(from, &fixture, |i| i.imported == 1);
    let ids = source
        .inner
        .runtime
        .block_on(library_catalog(source).track_ids(tape_core::TrackQuery::new()))
        .unwrap();
    share(from, ShareCommand::Send(ExportScope::Tracks(ids)));
    let ShareView::Inviting {
        code,
        qr,
        offer,
        missing: 0,
        ..
    } = wait(from, |v| matches!(v, ShareView::Inviting { .. }))
    else {
        unreachable!()
    };
    assert_eq!(offer.tracks, 1);
    assert!(offer.bytes > 0);
    assert_eq!(code.len(), 14);
    assert!(qr.len() >= 21 && qr.iter().all(|row| row.len() == qr.len()));
    share(to, ShareCommand::Receive(code));
}

#[test]
fn same_library_stops_before_preview_or_import_on_both_sides() {
    if tape_network::pairing::private_addresses().is_empty() {
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let a = open(&root.path().join("a"), "Laptop");
    let b = open(&root.path().join("b"), "Phone");
    let (from, to) = create_and_join(&a, &b);
    start(&a, &from, &to);
    for v in [&from, &to] {
        wait(v, |s| matches!(s, ShareView::SameLibrary));
    }
    assert!(to.views.status.updates.borrow().import.is_none());
}

#[test]
fn independent_libraries_with_the_same_name_transfer_only_after_acceptance() {
    if tape_network::pairing::private_addresses().is_empty() {
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let a = open(&root.path().join("a"), "Laptop");
    let b = open(&root.path().join("b"), "Phone");
    let from = app_with_library(&a);
    let to = app_with_library(&b);
    start(&a, &from, &to);
    wait(
        &to,
        |v| matches!(v,ShareView::Preview { sender, offer } if sender == "Laptop" && offer.tracks == 1),
    );
    assert!(to.views.status.updates.borrow().import.is_none());
    share(&to, ShareCommand::Accept);
    wait(&from, |s| matches!(s, ShareView::Sent { skipped: 0 }));
    wait(&to, |s| matches!(s, ShareView::Received { skipped: 0 }));
    wait_for(to.views.status.updates.clone(), |s| {
        s.import
            .as_ref()
            .is_some_and(|i| i.imported == 1 && i.phase == crate::ImportProgressPhase::Finished)
    });
    let blobs = |app: &TapeApp| {
        app.inner
            .runtime
            .block_on(library_catalog(app).tracks(tape_core::TrackQuery::new()))
            .unwrap()
            .into_iter()
            .map(|t| t.blob_id)
            .collect::<Vec<_>>()
    };
    assert_eq!(blobs(&a), blobs(&b));
}

#[test]
fn sharing_a_tag_restores_its_order_description_and_picture() {
    use tape_core::{
        TagQuery, TrackFilter, TrackQuery, TrackSort,
        ops::{Cover, TagValue},
    };
    if tape_network::pairing::private_addresses().is_empty() {
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let a = open(&root.path().join("a"), "Laptop");
    let b = open(&root.path().join("b"), "Phone");
    let from = app_with_library(&a);
    let to = app_with_library(&b);
    let audio = music(root.path(), &["sine.flac", "sine.mp3"]);
    import(&from, &audio, |i| i.imported == 2);
    let artwork = root.path().join("art.jpg");
    image::RgbImage::new(7, 5).save(&artwork).unwrap();
    let (tag, picture, expected) = a.inner.runtime.block_on(async {
        let catalog = library_catalog(&a);
        let (blob, size) = a.prepare_image(artwork).await.unwrap();
        let tag = catalog
            .create_tag("Été 🌿", Cover { blob, size })
            .await
            .unwrap();
        catalog
            .edit_tag_field(&tag, TagValue::Description(Some("Summer mix".into())))
            .await
            .unwrap();
        let mut ids = catalog.track_ids(TrackQuery::new()).await.unwrap();
        ids.reverse();
        catalog.add_tag_to_tracks(&tag, &ids).await.unwrap();
        let query = TrackQuery::new()
            .filter(TrackFilter::has_tag(tag.clone()))
            .sort([TrackSort::TagOrder]);
        let tracks = catalog.tracks(query).await.unwrap();
        (
            tag,
            (blob, size),
            tracks.into_iter().map(|t| t.blob_id).collect::<Vec<_>>(),
        )
    });
    share(&from, ShareCommand::Send(ExportScope::Tag(tag)));
    let ShareView::Inviting {
        code, offer: sent, ..
    } = wait(&from, |v| matches!(v, ShareView::Inviting { .. }))
    else {
        unreachable!()
    };
    assert_eq!((sent.title.as_str(), sent.tracks), ("Été 🌿", 2));
    share(&to, ShareCommand::Receive(code));
    let ShareView::Preview { offer, .. } = wait(&to, |v| matches!(v, ShareView::Preview { .. }))
    else {
        unreachable!()
    };
    assert_eq!((&offer.title, offer.bytes), (&sent.title, sent.bytes));
    let picture_of = |offer: &crate::ShareOffer| std::fs::read(offer.cover.as_ref().unwrap());
    assert_eq!(picture_of(&offer).unwrap(), picture_of(&sent).unwrap());
    share(&to, ShareCommand::Accept);
    wait(&from, |v| matches!(v, ShareView::Sent { skipped: 0 }));
    wait(&to, |v| matches!(v, ShareView::Received { skipped: 0 }));
    let status = wait_for(to.views.status.updates.clone(), |s| {
        s.import
            .as_ref()
            .is_some_and(|i| i.phase == crate::ImportProgressPhase::Finished)
    });
    let progress = status.import.unwrap();
    assert_eq!(
        (
            progress.imported,
            progress.tag_images_imported,
            progress.failed
        ),
        (2, 1, 0)
    );
    b.inner.runtime.block_on(async {
        let catalog = library_catalog(&b);
        let tags = catalog.tags(TagQuery::new()).await.unwrap();
        assert_eq!(tags.len(), 1);
        assert_eq!(tags[0].name, "Été 🌿");
        assert_eq!(tags[0].description.as_deref(), Some("Summer mix"));
        assert_eq!(tags[0].image, picture);
        let query = TrackQuery::new()
            .filter(TrackFilter::has_tag(tags[0].id.clone()))
            .sort([TrackSort::TagOrder]);
        let tracks = catalog.tracks(query).await.unwrap();
        assert_eq!(
            tracks.into_iter().map(|t| t.blob_id).collect::<Vec<_>>(),
            expected
        );
    });
}

/// What a lost connection leaves: the tracks received before it.
#[test]
fn a_received_import_waits_for_its_turn_and_keeps_what_arrived() {
    use crate::files::imports::{ReceivedFile, cancel, receive};
    let root = tempfile::tempdir().unwrap();
    let app = open(&root.path().join("a"), "Phone");
    let view = app_with_library(&app);
    wait_for(view.views.status.updates.clone(), |s| s.can_import);
    let state = app.app_state().unwrap();
    let folder = tempfile::tempdir_in(root.path()).unwrap();
    let kept = folder.path().to_owned();
    let path = kept.join("00001.flac");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../media/import-export/tests/fixtures/sine.flac");
    std::fs::copy(fixture, &path).unwrap();
    let first = receive(&state, folder, 2).unwrap();
    let mut second = receive(&state, tempfile::tempdir_in(root.path()).unwrap(), 1).unwrap();
    app.inner.runtime.block_on(async {
        first.started.await.unwrap();
        first.files.send(ReceivedFile::Track(path)).await.unwrap();
        assert!(second.started.try_recv().is_err());
        drop(first.files);
        let ended = first.ended.await.unwrap();
        assert_eq!((ended.kept, ended.failed), (1, 0));
        second.started.await.unwrap();
        assert!(!kept.exists());
        cancel(&state);
        assert!(second.ended.await.is_err());
        let query = tape_core::TrackQuery::new();
        let tracks = library_catalog(&app).track_ids(query).await.unwrap();
        assert_eq!(tracks.len(), 1);
    });
}
