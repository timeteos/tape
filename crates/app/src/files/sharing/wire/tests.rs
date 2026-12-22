use std::cell::RefCell;
use std::fs;

use tape_network::sim::{SimConfig, SimNetwork, SimNode};
use tape_rendezvous::{Operation, testing};
use tempfile::tempdir;

use super::*;

const LARGE: usize = 2 * BLOCK_BYTES + 7;

/// Three tracks; the second one cannot be exported if `broken`.
fn export(broken: bool, tag: Option<Tag>) -> (Export, PathBuf) {
    let folder = tempdir().unwrap();
    let path = folder.path().to_owned();
    let make = move |index: usize, folder: &Path| {
        // Never more than the copy being sent and the next one.
        assert!(fs::read_dir(folder).unwrap().count() <= 1);
        let (extension, bytes) = match index {
            0 => ("mp3", b"first".to_vec()),
            1 if broken => return Err("damaged".to_owned()),
            1 => ("flac", large()),
            _ => ("m4a", Vec::new()),
        };
        let path = folder.join(format!("{index}.{extension}"));
        fs::write(&path, bytes).unwrap();
        Ok(path)
    };
    let sizes = [5, LARGE as u64, 0];
    let export = Export::new(&about(None), &sizes, tag, folder, Arc::new(make)).unwrap();
    (export, path)
}

fn about(cover: Option<Vec<u8>>) -> About {
    About::new("Alice", "Summer", Some("Various"), cover)
}

fn large() -> Vec<u8> {
    (0..LARGE).map(|i| (i % 251) as u8).collect()
}

/// An import that keeps what it takes, one file at a time.
type Taken = Vec<(String, Vec<u8>)>;

async fn take(mut files: mpsc::Receiver<ReceivedFile>) -> Taken {
    let mut taken = Vec::new();
    let mut keep = |path: PathBuf| {
        let name = path.file_name().unwrap().to_str().unwrap().to_owned();
        taken.push((name, fs::read(&path).unwrap()));
        fs::remove_file(path).unwrap();
    };
    while let Some(file) = files.recv().await {
        match file {
            ReceivedFile::Track(path) => keep(path),
            ReceivedFile::Tag { image, .. } => image.into_iter().for_each(&mut keep),
        }
    }
    taken
}

/// `download` to its end, and what the import took.
async fn receive<N: Network>(
    download: Download<N>,
    root: &Path,
    progress: impl Fn(u64),
) -> (Result<usize, String>, Taken) {
    let (send, files) = mpsc::channel(1);
    tokio::join!(download.receive(root, send, progress), take(files))
}

fn album() -> Taken {
    vec![
        ("00001.mp3".into(), b"first".to_vec()),
        ("00002.flac".into(), large()),
        ("00003.m4a".into(), Vec::new()),
    ]
}

/// The recipient, the sender's id, and the sender's requests.
fn connect() -> (SimNode, PeerId, mpsc::Receiver<Incoming>) {
    let network = SimNetwork::new(0, SimConfig::RELIABLE);
    let sender = network.add_node("sender");
    let requests = sender.listen(PROTOCOL);
    (network.add_node("recipient"), "sender".into(), requests)
}

/// A sender that gives these answers, whatever the requests.
async fn respond(mut requests: mpsc::Receiver<Incoming>, answers: Vec<Vec<u8>>) {
    for answer in answers {
        requests.recv().await.unwrap().respond(answer);
    }
}

fn summary(tracks: usize, bytes: u64) -> Vec<u8> {
    encode(&Summary {
        sender: "Mallory".into(),
        title: "Summer".into(),
        subtitle: None,
        cover: false,
        tracks,
        bytes,
        largest: bytes,
    })
}

fn track(extension: &str, bytes: u64) -> Vec<u8> {
    encode(&Item::Track {
        extension: extension.into(),
        bytes,
    })
}

fn tag(name: &str, image: Option<u64>) -> Vec<u8> {
    encode(&Item::Tag {
        name: name.into(),
        description: None,
        image,
    })
}

/// Receive from a sender that gives these answers.
async fn receive_from(answers: Vec<Vec<u8>>, root: &Path) -> (Result<usize, String>, Taken) {
    let (network, peer, requests) = connect();
    let (result, ()) = tokio::join!(
        async {
            let download = Download::open(network, peer).await.unwrap();
            receive(download, root, |_| {}).await
        },
        respond(requests, answers),
    );
    result
}

#[tokio::test]
async fn sends_one_file_at_a_time_and_reports_progress() {
    let target = tempdir().unwrap();
    let picture = target.path().join("picture");
    fs::write(&picture, b"image").unwrap();
    let shared = Tag {
        name: "Été".into(),
        description: None,
        image: Some(picture.clone()),
    };
    let (export, folder) = export(false, Some(shared));
    let total = export.bytes();
    assert_eq!(total, LARGE as u64 + 5 + 5);
    let (network, peer, requests) = connect();
    let (sent, received) = (RefCell::new(vec![]), RefCell::new(vec![]));
    let root = tempdir().unwrap();
    let (served, (skipped, taken)) = tokio::join!(
        export.answer(requests, |bytes| sent.borrow_mut().push(bytes)),
        async {
            let download = Download::open(network, peer).await.unwrap();
            assert_eq!(download.about.sender, "Alice");
            assert_eq!((download.tracks, download.bytes), (3, total));
            let progress = |bytes| received.borrow_mut().push(bytes);
            receive(download, root.path(), progress).await
        }
    );
    assert_eq!(served, Ok(Served::Sent { skipped: 0 }));
    assert_eq!(skipped, Ok(0));
    let mut expected = album();
    expected.push(("tag-image".into(), b"image".to_vec()));
    assert!(taken == expected);
    let block = BLOCK_BYTES as u64;
    let steps = [5, 5 + block, 5 + 2 * block, total - 5, total];
    assert_eq!(*received.borrow(), steps);
    assert_eq!(sent, received);
    // The copies are gone, the library's picture is not.
    assert!(!folder.exists() && picture.exists());
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 0);
}

#[tokio::test]
async fn a_tag_can_have_the_largest_picture() {
    let root = tempdir().unwrap();
    let picture = root.path().join("picture");
    fs::File::create(&picture)
        .unwrap()
        .set_len(MAX_IMAGE)
        .unwrap();
    let tag = Tag {
        name: "Tag".into(),
        description: None,
        image: Some(picture),
    };
    let (network, peer, requests) = connect();
    let (served, (skipped, taken)) =
        tokio::join!(export(false, Some(tag)).0.answer(requests, |_| {}), async {
            let download = Download::open(network, peer).await.unwrap();
            receive(download, root.path(), |_| {}).await
        });
    assert_eq!(served, Ok(Served::Sent { skipped: 0 }));
    assert_eq!(skipped, Ok(0));
    assert_eq!(taken.last().unwrap().1.len() as u64, MAX_IMAGE);
}

#[tokio::test]
async fn a_track_that_cannot_be_exported_is_skipped() {
    let (network, peer, requests) = connect();
    let root = tempdir().unwrap();
    let (served, (skipped, taken)) =
        tokio::join!(export(true, None).0.answer(requests, |_| {}), async {
            let download = Download::open(network, peer).await.unwrap();
            receive(download, root.path(), |_| {}).await
        });
    assert_eq!(served, Ok(Served::Sent { skipped: 1 }));
    assert_eq!(skipped, Ok(1));
    let names: Vec<_> = taken.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["00001.mp3", "00002.m4a"]);
}

#[tokio::test]
async fn declining_sends_and_exports_nothing() {
    let make = |_: usize, _: &Path| panic!("exported a track");
    let export = Export::new(&about(None), &[5], None, tempdir().unwrap(), Arc::new(make)).unwrap();
    let (network, peer, requests) = connect();
    let (served, declined) =
        tokio::join!(export.answer(requests, |_| panic!("sent a block")), async {
            Download::open(network, peer).await.unwrap().decline().await
        });
    assert_eq!((served, declined), (Ok(Served::Declined), Ok(())));
}

#[tokio::test]
async fn nothing_is_sent_out_of_order() {
    for requested in [
        vec![Request::Preview, Request::Block],
        vec![Request::Preview, Request::Cover],
        vec![Request::Preview, Request::Item, Request::Item],
    ] {
        let (network, peer, requests) = connect();
        let (served, ()) = tokio::join!(export(false, None).0.answer(requests, |_| {}), async {
            let mut last = Ok(vec![]);
            for request in requested {
                last = ask(&network, &peer, request).await;
            }
            assert!(last.is_err());
        });
        assert!(served.unwrap_err().contains("unexpected"));
    }
}

#[tokio::test]
async fn refuses_what_was_not_announced() {
    let end = || encode(&Item::End);
    for items in [
        vec![end()],
        vec![tag("Early", None)],
        vec![track("mp3", 0), track("mp3", 0)],
        vec![track("mp3", 0), tag("One", None), tag("Two", None)],
        vec![track("mp3", 0), tag("\u{202e} ", None)],
        vec![track("mp3", 0), tag("Huge", Some(MAX_IMAGE + 1))],
        vec![track("mp3", 100 << 20)],
        vec![track("mp3", u64::MAX)],
        vec![track("mp3/../../x.mp3", 5)],
        vec![track("mp3:stream", 5)],
    ] {
        let root = tempdir().unwrap();
        let answers = [vec![summary(1, 10)], items].concat();
        assert!(receive_from(answers, root.path()).await.0.is_err());
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 0);
    }
}

#[tokio::test]
async fn refuses_blocks_of_the_wrong_length() {
    for length in [0, 4, 6, BLOCK_BYTES + 1] {
        let root = tempdir().unwrap();
        let answers = vec![summary(1, 5), track("mp3", 5), vec![0; length]];
        let (result, taken) = receive_from(answers, root.path()).await;
        assert!(result.is_err() && taken.is_empty());
    }
}

#[tokio::test]
async fn a_lost_connection_keeps_the_tracks_received() {
    let root = tempdir().unwrap();
    let answers = vec![
        summary(2, 10),
        track("mp3", 5),
        b"first".to_vec(),
        track("mp3", 5),
    ];
    let (result, taken) = receive_from(answers, root.path()).await;
    assert!(result.is_err());
    assert_eq!(taken.len(), 1);
}

#[tokio::test]
async fn stops_when_the_import_does() {
    let (network, peer, requests) = connect();
    let (send, files) = mpsc::channel(1);
    drop(files);
    let root = tempdir().unwrap();
    let (result, ()) = tokio::join!(
        async {
            let download = Download::open(network, peer).await.unwrap();
            download.receive(root.path(), send, |_| {}).await
        },
        respond(requests, vec![summary(1, 5)]),
    );
    assert!(result.unwrap_err().contains("stopped"));
}

#[tokio::test]
async fn never_overwrites_nor_follows_links() {
    let answers = || vec![summary(1, 5), track("mp3", 5)];
    let root = tempdir().unwrap();
    let path = root.path().join("00001.mp3");
    fs::write(&path, b"mine").unwrap();
    assert!(receive_from(answers(), root.path()).await.0.is_err());
    assert_eq!(fs::read(&path).unwrap(), b"mine");

    #[cfg(unix)]
    {
        let outside = root.path().join("outside");
        fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink(&outside, &path).unwrap();
        assert!(receive_from(answers(), root.path()).await.0.is_err());
        assert!(!outside.exists());
    }
}

#[tokio::test]
async fn previews_are_checked_and_texts_cleaned() {
    for tracks in [0, MAX_TRACKS + 1] {
        let (network, peer, requests) = connect();
        let (preview, ()) = tokio::join!(
            Download::open(network, peer),
            respond(requests, vec![summary(tracks, 5)])
        );
        assert!(preview.is_err());
    }
    let long = "x".repeat(1000);
    let about = About::new(&long, " Zoé\n\u{202e}B\u{2066} ", Some("\n"), None);
    assert_eq!(about.sender.len(), MAX_SENDER_CHARS);
    assert_eq!((about.title.as_str(), about.subtitle), ("ZoéB", None));
    assert_eq!(About::new("", "", None, None).title, "Untitled");
}

/// A JPEG of this size.
fn jpeg(side: u32) -> Vec<u8> {
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::RgbImage::new(side, 4)
        .write_to(&mut bytes, image::ImageFormat::Jpeg)
        .unwrap();
    bytes.into_inner()
}

#[tokio::test]
async fn a_cover_comes_before_the_answer_unless_it_cannot_be_shown() {
    for (cover, shown) in [
        (jpeg(1024), true),
        (jpeg(10_001), false),
        (b"\xff\xd8\xff no picture".to_vec(), false),
    ] {
        let make = |_: usize, _: &Path| panic!("exported a track");
        let sent = about(Some(cover.clone()));
        let folder = tempdir().unwrap();
        let export = Export::new(&sent, &[5], None, folder, Arc::new(make)).unwrap();
        let (network, peer, requests) = connect();
        let (served, about) = tokio::join!(export.answer(requests, |_| {}), async {
            let download = Download::open(network, peer).await.unwrap();
            let about = download.about.clone();
            download.decline().await.unwrap();
            about
        });
        assert_eq!(served, Ok(Served::Declined));
        assert_eq!(about.cover, shown.then_some(cover));
        assert_eq!((about.title, about.subtitle), (sent.title, sent.subtitle));
    }
}

#[tokio::test]
async fn shares_over_a_real_session_and_notices_a_disconnection() {
    for disconnect in [false, true] {
        let root = tempdir().unwrap();
        let (sender, receiver) = testing::sessions(Operation(true)).await;
        let requests = sender.network.listen(PROTOCOL);
        let (served, ()) = tokio::join!(
            export(false, None).0.serve(sender, requests, |_| {}),
            async {
                let download = Download::preview(receiver).await.unwrap();
                if !disconnect {
                    let (skipped, taken) = receive(download, root.path(), |_| {}).await;
                    assert_eq!(skipped, Ok(0));
                    assert!(taken == album());
                }
            }
        );
        if disconnect {
            assert!(served.unwrap_err().contains("disconnected"));
        } else {
            assert_eq!(served, Ok(Served::Sent { skipped: 0 }));
        }
    }
}
