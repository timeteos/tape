//! The file sharing protocol (ADR 0019), over a rendezvous session.
//!
//! The recipient drives: it asks for a summary and the cover, shows them to the
//! user, then declines or asks for the first item. An item is a track, or at the end the
//! tag they all have. [`Request::Block`] returns the next block of its file.
//! The sender answers nothing out of this order.
//!
//! Both devices work on one file at a time: the sender makes a tagged copy
//! when its turn comes (and the next one meanwhile), and the recipient hands
//! each file to the import before it asks for another. Neither needs the
//! space for a second copy of the whole selection.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tape_network::{Incoming, Network, NetworkError, PeerId, Protocol};
use tape_rendezvous::{Session, SessionNetwork};
use tokio::fs::{File, OpenOptions};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::timeout;

use crate::files::images;
use crate::files::imports::ReceivedFile;

/// Register before answering the library check so the first preview request
/// always has a listener.
pub(super) const PROTOCOL: Protocol = Protocol("tape.sharing/0");

const EXTENSIONS: &[&str] = &["flac", "m4a", "m4b", "mp3", "mp4", "wav"];
const MAX_TRACKS: usize = 10_000;
const MAX_SENDER_CHARS: usize = 100;
const MAX_TITLE_CHARS: usize = 200;
/// The largest picture the import takes.
const MAX_IMAGE: u64 = 32 << 20;
pub(super) const BLOCK_BYTES: usize = 1 << 20;
/// How long the recipient has to accept or decline, and to end the imports
/// already running.
const APPROVAL_TIMEOUT: Duration = Duration::from_secs(10 * 60);
/// Between two other requests. Longer than a request may take on the
/// recipient's side, so that the recipient is the first to give up.
const IDLE_TIMEOUT: Duration = Duration::from_secs(2 * 60);

#[derive(Debug, Serialize, Deserialize)]
enum Request {
    Preview,
    /// Only if the summary has one.
    Cover,
    Decline,
    /// The first one accepts the files.
    Item,
    Block,
}

/// The sizes are those of the stored files: the copies sent are close to it.
#[derive(Clone, Serialize, Deserialize)]
struct Summary {
    sender: String,
    title: String,
    subtitle: Option<String>,
    cover: bool,
    tracks: usize,
    bytes: u64,
    largest: u64,
}

/// The answer to [`Request::Item`]. The blocks of its file follow, if it has
/// one.
#[derive(Serialize, Deserialize)]
enum Item {
    Track {
        extension: String,
        bytes: u64,
    },
    /// A track that could not be exported.
    Skipped,
    Tag {
        name: String,
        description: Option<String>,
        /// The size of its picture.
        image: Option<u64>,
    },
    End,
}

/// What the recipient sees before it accepts. Fit for display.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct About {
    /// Empty if the sender gave no name.
    pub(super) sender: String,
    pub(super) title: String,
    pub(super) subtitle: Option<String>,
    /// A picture file, as the sender has it.
    pub(super) cover: Option<Vec<u8>>,
}

impl About {
    /// The texts without what could disguise the question they are shown in.
    pub(super) fn new(
        sender: &str,
        title: &str,
        subtitle: Option<&str>,
        cover: Option<Vec<u8>>,
    ) -> Self {
        let clean = |text| Some(clean_text(text, MAX_TITLE_CHARS)).filter(|text| !text.is_empty());
        Self {
            sender: clean_text(sender, MAX_SENDER_CHARS),
            title: clean(title).unwrap_or_else(|| "Untitled".into()),
            subtitle: subtitle.and_then(clean),
            cover: cover.filter(|jpeg| jpeg.len() <= BLOCK_BYTES),
        }
    }
}

pub(super) struct Tag {
    pub(super) name: String,
    pub(super) description: Option<String>,
    pub(super) image: Option<PathBuf>,
}

/// Writes the copy of a track, by its index, into the folder. Blocking.
type MakeTrack = dyn Fn(usize, &Path) -> Result<PathBuf, String> + Send + Sync;

/// What to send.
pub(super) struct Export {
    summary: Summary,
    cover: Option<Vec<u8>>,
    tag: Option<Tag>,
    folder: Arc<tempfile::TempDir>,
    make: Arc<MakeTrack>,
}

/// How a share ended for the sender.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Served {
    Declined,
    Sent { skipped: usize },
}

impl Export {
    /// `sizes`: those of the stored files of each track, its cover included.
    /// `make` writes the copies into `folder`, each deleted once sent.
    pub(super) fn new(
        about: &About,
        sizes: &[u64],
        tag: Option<Tag>,
        folder: tempfile::TempDir,
        make: Arc<MakeTrack>,
    ) -> Result<Self, String> {
        check_track_count(sizes.len())?;
        let size = |path: &PathBuf| std::fs::metadata(path).map_or(0, |meta| meta.len());
        let image = tag.as_ref().and_then(|tag| tag.image.as_ref());
        Ok(Self {
            summary: Summary {
                sender: about.sender.clone(),
                title: about.title.clone(),
                subtitle: about.subtitle.clone(),
                cover: about.cover.is_some(),
                tracks: sizes.len(),
                bytes: sizes.iter().sum::<u64>() + image.map_or(0, size),
                largest: sizes.iter().copied().max().unwrap_or(0),
            },
            cover: about.cover.clone(),
            tag,
            folder: Arc::new(folder),
            make,
        })
    }

    pub(super) fn tracks(&self) -> u32 {
        self.summary.tracks as u32
    }

    pub(super) fn bytes(&self) -> u64 {
        self.summary.bytes
    }

    /// Send the files, reporting the bytes sent so far.
    pub(super) async fn serve(
        self,
        session: Session,
        requests: mpsc::Receiver<Incoming>,
        progress: impl Fn(u64),
    ) -> Result<Served, String> {
        let result = self.answer(requests, progress).await;
        // Answers already given still go through.
        drop(session);
        result
    }

    async fn answer(
        mut self,
        mut requests: mpsc::Receiver<Incoming>,
        progress: impl Fn(u64),
    ) -> Result<Served, String> {
        let mut cover = self.cover.take();
        let incoming = match next(&mut requests, IDLE_TIMEOUT).await? {
            (Request::Preview, incoming) => incoming,
            (request, _) => return Err(unexpected(&request)),
        };
        incoming.respond(encode(&self.summary));

        let mut asked = loop {
            match next(&mut requests, APPROVAL_TIMEOUT).await? {
                (Request::Item, incoming) => break incoming,
                (Request::Decline, incoming) => {
                    incoming.respond(Vec::new());
                    return Ok(Served::Declined);
                }
                (Request::Cover, incoming) if cover.is_some() => {
                    incoming.respond(cover.take().unwrap_or_default());
                }
                (request, _) => return Err(unexpected(&request)),
            }
        };

        let tracks = self.summary.tracks;
        let mut sent = 0;
        let mut skipped = 0;
        let mut ahead = Some(self.make(0));
        for index in 0..tracks {
            let made = ahead.take().expect("one copy ahead");
            let made = made.await.map_err(|error| error.to_string())?;
            ahead = (index + 1 < tracks).then(|| self.make(index + 1));
            match made {
                Ok(path) => {
                    let extension = path.extension().and_then(|text| text.to_str());
                    let extension = extension.unwrap_or_default().to_owned();
                    let (file, bytes) = open(&path).await?;
                    asked.respond(encode(&Item::Track { extension, bytes }));
                    send(&mut requests, file, bytes, &mut sent, &progress).await?;
                    let _ = tokio::fs::remove_file(&path).await;
                }
                Err(error) => {
                    log::warn!("a track is not shared: {error}");
                    skipped += 1;
                    if skipped == tracks {
                        return Err(error);
                    }
                    asked.respond(encode(&Item::Skipped));
                }
            }
            asked = next_item(&mut requests).await?;
        }
        if let Some(tag) = self.tag {
            let image = match &tag.image {
                Some(path) => open(path).await.ok(),
                None => None,
            };
            asked.respond(encode(&Item::Tag {
                name: tag.name,
                description: tag.description,
                image: image.as_ref().map(|(_, bytes)| *bytes),
            }));
            if let Some((file, bytes)) = image {
                send(&mut requests, file, bytes, &mut sent, &progress).await?;
            }
            asked = next_item(&mut requests).await?;
        }
        asked.respond(encode(&Item::End));
        Ok(Served::Sent { skipped })
    }

    fn make(&self, index: usize) -> JoinHandle<Result<PathBuf, String>> {
        // It may outlive a share that is cancelled: the folder waits for it.
        let (make, folder) = (Arc::clone(&self.make), Arc::clone(&self.folder));
        tokio::task::spawn_blocking(move || make(index, folder.path()))
    }
}

async fn open(path: &Path) -> Result<(File, u64), String> {
    let opened = async {
        let file = File::open(path).await?;
        let bytes = file.metadata().await?.len();
        Ok::<_, std::io::Error>((file, bytes))
    };
    opened.await.map_err(read_error)
}

fn read_error(error: std::io::Error) -> String {
    format!("Cannot read a file to share: {error}")
}

async fn next_item(requests: &mut mpsc::Receiver<Incoming>) -> Result<Incoming, String> {
    match next(requests, IDLE_TIMEOUT).await? {
        (Request::Item, incoming) => Ok(incoming),
        (request, _) => Err(unexpected(&request)),
    }
}

/// Answer the requests for the blocks of `file`.
async fn send(
    requests: &mut mpsc::Receiver<Incoming>,
    mut file: File,
    mut remaining: u64,
    sent: &mut u64,
    progress: &impl Fn(u64),
) -> Result<(), String> {
    while remaining > 0 {
        let incoming = match next(requests, IDLE_TIMEOUT).await? {
            (Request::Block, incoming) => incoming,
            (request, _) => return Err(unexpected(&request)),
        };
        let mut block = vec![0; block_len(remaining)];
        file.read_exact(&mut block).await.map_err(read_error)?;
        remaining -= block.len() as u64;
        *sent += block.len() as u64;
        incoming.respond(block);
        progress(*sent);
    }
    Ok(())
}

/// What the peer offers to send. Dropping it closes the session.
pub(super) struct Download<N = SessionNetwork> {
    pub(super) about: About,
    pub(super) tracks: usize,
    /// About what will arrive.
    pub(super) bytes: u64,
    largest: u64,
    network: N,
    peer: PeerId,
}

impl Download {
    pub(super) async fn preview(session: Session) -> Result<Self, String> {
        Self::open(session.network, session.peer).await
    }
}

impl<N: Network> Download<N> {
    async fn open(network: N, peer: PeerId) -> Result<Self, String> {
        let summary: Summary = decode(&ask(&network, &peer, Request::Preview).await?)?;
        check_track_count(summary.tracks)?;
        let cover = if summary.cover {
            let cover = ask(&network, &peer, Request::Cover).await?;
            // The share goes on without a picture that cannot be shown.
            tokio::task::spawn_blocking(move || images::is_picture(&cover).then_some(cover))
                .await
                .map_err(|error| error.to_string())?
        } else {
            None
        };
        let subtitle = summary.subtitle.as_deref();
        Ok(Self {
            about: About::new(&summary.sender, &summary.title, subtitle, cover),
            tracks: summary.tracks,
            bytes: summary.bytes,
            largest: summary.largest,
            network,
            peer,
        })
    }

    pub(super) async fn decline(self) -> Result<(), String> {
        ask(&self.network, &self.peer, Request::Decline).await?;
        Ok(())
    }

    /// The most the sender may send: what it announced, and room for the
    /// tags it writes into the files.
    fn limit(&self) -> u64 {
        self.bytes
            .saturating_add(self.bytes / 10)
            .saturating_add(16 << 20)
    }

    /// The free space needed: the library's files, and the two that wait to
    /// be imported.
    pub(super) fn space(&self) -> u64 {
        self.limit().saturating_add(self.largest.saturating_mul(2))
    }

    /// Write each file to `root`, an existing folder, and hand it to `files`,
    /// reporting the bytes received so far. Returns how many tracks the
    /// sender skipped.
    pub(super) async fn receive(
        self,
        root: &Path,
        files: mpsc::Sender<ReceivedFile>,
        progress: impl Fn(u64),
    ) -> Result<usize, String> {
        let mut arrived = 0;
        let mut received = 0;
        let mut skipped = 0;
        let mut tagged = false;
        loop {
            // Waits for the import first, so that files do not pile up here.
            let ready = files
                .reserve()
                .await
                .map_err(|_| "The import was stopped")?;
            let more = arrived + skipped < self.tracks;
            match decode(&ask(&self.network, &self.peer, Request::Item).await?)? {
                Item::Track { extension, bytes } if more => {
                    let extension =
                        audio_extension(&extension).ok_or("Unsupported audio format")?;
                    let path = root.join(format!("{:05}.{extension}", arrived + 1));
                    self.save(&path, bytes, &mut received, &progress).await?;
                    ready.send(ReceivedFile::Track(path));
                    arrived += 1;
                }
                Item::Skipped if more => skipped += 1,
                Item::Tag {
                    name,
                    description,
                    image,
                } if !more && !tagged => {
                    tagged = true;
                    let image = match image {
                        Some(bytes) if bytes > MAX_IMAGE => return Err("Invalid picture".into()),
                        Some(bytes) => {
                            let path = root.join("tag-image");
                            self.save(&path, bytes, &mut received, &progress).await?;
                            Some(path)
                        }
                        None => None,
                    };
                    let name = clean_text(&name, tape_core::ops::MAX_TAG_NAME_CHARS);
                    if name.is_empty() {
                        return Err("The shared tag has no name".into());
                    }
                    ready.send(ReceivedFile::Tag {
                        name,
                        description,
                        image,
                    });
                }
                Item::End if !more => return Ok(skipped),
                _ => return Err("The other device sent something it did not announce".into()),
            }
        }
    }

    async fn save(
        &self,
        path: &Path,
        mut remaining: u64,
        received: &mut u64,
        progress: &impl Fn(u64),
    ) -> Result<(), String> {
        if received.saturating_add(remaining) > self.limit() {
            return Err("The other device sent more than it announced".into());
        }
        let write_error = |error| format!("Cannot save a received file: {error}");
        // Fails if anything has this name, even a dangling link.
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .await
            .map_err(write_error)?;
        while remaining > 0 {
            let block = ask(&self.network, &self.peer, Request::Block).await?;
            if block.len() != block_len(remaining) {
                return Err("The other device sent an incomplete file".into());
            }
            file.write_all(&block).await.map_err(write_error)?;
            remaining -= block.len() as u64;
            *received += block.len() as u64;
            progress(*received);
        }
        // Tokio reports the error of the last write only here.
        file.flush().await.map_err(write_error)
    }
}

/// For the user. `error` names the peer by an id made for this session.
pub(super) fn lost(error: NetworkError) -> String {
    log::warn!("sharing: {error}");
    "Lost the connection to the other device".into()
}

async fn ask(network: &impl Network, peer: &PeerId, request: Request) -> Result<Vec<u8>, String> {
    let answer = network
        .request(peer, PROTOCOL, encode(&request))
        .await
        .map_err(lost)?;
    if answer.len() > BLOCK_BYTES {
        return Err("The other device sent an invalid answer".into());
    }
    Ok(answer)
}

/// The recipient's next request. The channel ends with the session.
async fn next(
    requests: &mut mpsc::Receiver<Incoming>,
    wait: Duration,
) -> Result<(Request, Incoming), String> {
    let incoming = timeout(wait, requests.recv())
        .await
        .map_err(|_| "The other device stopped responding")?
        .ok_or("The other device disconnected")?;
    Ok((decode(incoming.payload())?, incoming))
}

fn unexpected(request: &Request) -> String {
    format!("The other device sent an unexpected request: {request:?}")
}

fn encode(message: &impl Serialize) -> Vec<u8> {
    serde_json::to_vec(message).expect("sharing messages are valid JSON")
}

fn decode<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, String> {
    serde_json::from_slice(bytes).map_err(|_| "The other device sent an invalid message".into())
}

/// The length of the next block of a file with `remaining` bytes to send.
fn block_len(remaining: u64) -> usize {
    remaining.min(BLOCK_BYTES as u64) as usize
}

/// The known extension equal to `text`, whatever its case.
fn audio_extension(text: &str) -> Option<&'static str> {
    EXTENSIONS
        .iter()
        .find(|known| known.eq_ignore_ascii_case(text))
        .copied()
}

fn check_track_count(tracks: usize) -> Result<(), String> {
    match tracks {
        0 => Err("There are no tracks to share".into()),
        1..=MAX_TRACKS => Ok(()),
        _ => Err(format!("At most {MAX_TRACKS} tracks can be shared at once")),
    }
}

/// Without line breaks or text direction marks.
fn clean_text(text: &str, chars: usize) -> String {
    let deceptive = |c: char| {
        c.is_control()
            || matches!(c, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}'
                | '\u{2066}'..='\u{2069}')
    };
    let text: String = text
        .chars()
        .filter(|c| !deceptive(*c))
        .take(chars)
        .collect();
    text.trim().to_owned()
}

#[cfg(test)]
mod tests;
