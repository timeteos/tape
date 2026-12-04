//! MusicBrainz album dates and tracklists, and artwork from MusicBrainz/Cover Art Archive,
//! Deezer and Apple Music. Traffic is paced per service (one process-wide gate each),
//! identified, cached and backed off on overload.
use reqwest::{Client, StatusCode, Url};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::{
        OnceLock,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, SystemTime},
};
use tokio::{
    sync::{Mutex, MutexGuard},
    time::Instant,
};

const TTL: Duration = Duration::from_secs(24 * 60 * 60);
const MAX_BODY: usize = 16 * 1024 * 1024;
const UA: &str = concat!(
    "Tape/",
    env!("CARGO_PKG_VERSION"),
    " (https://gitlab.com/timete_OS/track)"
);
/// The longest server cooldown a request waits out instead of failing.
const MAX_WAIT: Duration = Duration::from_secs(30);
const BUSY: &str = "Lookup service is busy; please try again later";

/// One request slot at a time per service: at least `interval` between requests.
struct Gate {
    next: OnceLock<Mutex<Instant>>,
    interval: Duration,
}
impl Gate {
    const fn new(interval_ms: u64) -> Self {
        Self {
            next: OnceLock::new(),
            interval: Duration::from_millis(interval_ms),
        }
    }
    async fn lock(&self) -> MutexGuard<'_, Instant> {
        self.next
            .get_or_init(|| Mutex::new(Instant::now()))
            .lock()
            .await
    }
}
/// MusicBrainz, Cover Art Archive and archive.org (the default).
static MUSICBRAINZ: Gate = Gate::new(1100);
static DEEZER: Gate = Gate::new(200);
static ITUNES: Gate = Gate::new(3000);
/// The Deezer and Apple image hosts: light, apart from their search APIs.
static DEEZER_IMAGES: Gate = Gate::new(100);
static APPLE_IMAGES: Gate = Gate::new(100);

fn gate_for(url: &Url) -> &'static Gate {
    match url.host_str().unwrap_or_default() {
        "api.deezer.com" => &DEEZER,
        "itunes.apple.com" => &ITUNES,
        h if h.ends_with(".dzcdn.net") => &DEEZER_IMAGES,
        h if h.ends_with(".mzstatic.com") => &APPLE_IMAGES,
        _ => &MUSICBRAINZ,
    }
}

/// Where cover candidates come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoverSource {
    MusicBrainz,
    Deezer,
    ITunes,
}
impl CoverSource {
    /// The service searched, as the picker names it.
    pub fn name(self) -> &'static str {
        match self {
            Self::MusicBrainz => "MusicBrainz",
            Self::Deezer => "Deezer",
            Self::ITunes => "Apple Music",
        }
    }
    /// Who is credited for the images.
    pub fn credit(self) -> &'static str {
        match self {
            Self::MusicBrainz => "Cover Art Archive (MusicBrainz)",
            other => other.name(),
        }
    }
}
/// The services a cover search queries, in parallel. Removing a line disables a source.
pub const COVER_SOURCES: &[CoverSource] = &[
    CoverSource::MusicBrainz,
    CoverSource::Deezer,
    CoverSource::ITunes,
];

#[derive(Debug, Clone)]
pub struct CoverCandidate {
    pub source: CoverSource,
    /// The source's own id for the album, kept for provenance.
    pub id: String,
    pub title: String,
    pub artist_credit: String,
    pub date: Option<String>,
    pub country: Option<String>,
    pub track_count: Option<u32>,
    pub thumbnail_path: PathBuf,
    /// The image `download_cover` fetches.
    pub image_url: Url,
    /// Its pixel size; `None` if unreadable.
    pub size: Option<(u32, u32)>,
}

impl CoverCandidate {
    /// Where the cover came from, as recorded with a chosen cover.
    pub fn provenance(&self) -> String {
        format!(
            "{} · {} · {} {}",
            self.title,
            self.artist_credit,
            self.source.name(),
            self.id
        )
    }
}

/// How a cover search ended.
#[derive(Debug, Clone, Default)]
pub struct CoverSearchSummary {
    /// Candidates skipped because they could not be loaded.
    pub failed: usize,
    /// Sources whose search failed altogether.
    pub unreachable: Vec<CoverSource>,
}

/// A search hit, before its preview and size are read.
struct Found {
    source: CoverSource,
    id: String,
    title: String,
    artist_credit: String,
    date: Option<String>,
    country: Option<String>,
    track_count: Option<u32>,
    thumbnail_url: Url,
    image_url: Url,
}

#[derive(Debug, Clone)]
pub struct AlbumYearCandidate {
    pub title: String,
    pub artist: String,
    pub year: u32,
    pub disambiguation: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseTrack {
    pub disc_number: u32,
    pub track_number: u32,
    pub title: String,
    pub duration_seconds: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseTracklist {
    pub release_mbid: String,
    pub release_title: String,
    pub artist_credit: String,
    pub date: Option<String>,
    pub country: Option<String>,
    pub status: Option<String>,
    pub disambiguation: String,
    pub format: Option<String>,
    pub disc_count: u32,
    pub track_count: u32,
    pub score: u8,
    pub tracks: Vec<ReleaseTrack>,
}

pub struct Lookup {
    client: Client,
    cache: PathBuf,
}
impl Lookup {
    pub fn new(cache: PathBuf) -> Result<Self, String> {
        let client = Client::builder()
            .user_agent(UA)
            .timeout(Duration::from_secs(20))
            .redirect(reqwest::redirect::Policy::custom(|attempt| {
                if attempt.previous().len() >= 5 {
                    attempt.error("Too many redirects")
                } else if allowed(attempt.url()) {
                    attempt.follow()
                } else {
                    attempt.error("Untrusted artwork redirect")
                }
            }))
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self { client, cache })
    }
    /// Searches every `COVER_SOURCES` service in parallel, publishing each preview as soon
    /// as it is ready; no full-size images here. A candidate that cannot be loaded is
    /// skipped and counted; a source that fails is listed as unreachable. Only every
    /// source failing is an error. Only call after an explicit user request. Never
    /// called by library scans.
    pub async fn find_covers_with_progress(
        &self,
        artist: &str,
        album: &str,
        on_candidate: impl FnMut(CoverCandidate) + Send,
    ) -> Result<CoverSearchSummary, String> {
        check_query(artist, album)?;
        tokio::fs::create_dir_all(&self.cache)
            .await
            .map_err(|e| e.to_string())?;
        let on_candidate = std::sync::Mutex::new(on_candidate);
        let publish = |candidate| (on_candidate.lock().unwrap())(candidate);
        let results = futures_util::future::join_all(COVER_SOURCES.iter().map(|&source| {
            let publish = &publish;
            async move {
                let result = match source {
                    CoverSource::MusicBrainz => {
                        self.musicbrainz_covers(artist, album, publish).await
                    }
                    CoverSource::Deezer => {
                        self.found_covers(deezer_url(artist, album), artist, deezer_covers, publish)
                            .await
                    }
                    CoverSource::ITunes => {
                        self.found_covers(itunes_url(artist, album), artist, itunes_covers, publish)
                            .await
                    }
                };
                (source, result)
            }
        }))
        .await;
        let mut summary = CoverSearchSummary::default();
        let mut last_error = None;
        for (source, result) in results {
            match result {
                Ok(failed) => summary.failed += failed,
                Err(error) => {
                    summary.unreachable.push(source);
                    last_error = Some(error);
                }
            }
        }
        match last_error {
            Some(error) if summary.unreachable.len() == COVER_SOURCES.len() => Err(error),
            _ => Ok(summary),
        }
    }

    /// Candidates of one search-API source: `parse` turns its answer into hits.
    /// Returns how many could not be loaded.
    async fn found_covers(
        &self,
        url: Url,
        artist: &str,
        parse: fn(&serde_json::Value, &str) -> Result<Vec<Found>, String>,
        publish: &(dyn Fn(CoverCandidate) + Sync),
    ) -> Result<usize, String> {
        const LIMIT: usize = 2 * 1024 * 1024;
        let bytes = self
            .cached(url.clone(), LIMIT, false)
            .await?
            .ok_or("Search was not found")?;
        // Deezer reports errors, quota included, in a 200 answer: never keep one.
        let hits = serde_json::from_slice(&bytes)
            .map_err(|e| e.to_string())
            .and_then(|data| parse(&data, artist));
        let hits = match hits {
            Ok(hits) => hits,
            Err(error) => {
                let _ = tokio::fs::remove_file(self.cache_path(&url, LIMIT, false)).await;
                return Err(error);
            }
        };
        let mut failed = 0;
        for found in hits {
            self.publish_found(found, publish, &mut failed).await;
        }
        Ok(failed)
    }

    async fn publish_found(
        &self,
        found: Found,
        publish: &(dyn Fn(CoverCandidate) + Sync),
        failed: &mut usize,
    ) {
        match self.candidate(found).await {
            Ok(Some(candidate)) => publish(candidate),
            Ok(None) => {}
            Err(_) => *failed += 1,
        }
    }

    /// The preview and size of a hit; `None` if its preview is gone.
    async fn candidate(&self, found: Found) -> Result<Option<CoverCandidate>, String> {
        let Some(image) = self.cached(found.thumbnail_url, MAX_BODY, false).await? else {
            return Ok(None);
        };
        let hash = blake3::hash(&image).to_hex().to_string();
        let thumbnail_path = self.cache.join(format!("{hash}-250.png"));
        if !thumbnail_path.exists() {
            let preview = tokio::task::spawn_blocking(move || thumbnail(image))
                .await
                .map_err(|e| e.to_string())??;
            atomic_write(&thumbnail_path, &preview).await?;
        }
        // The size of what the user would get: the image `download_cover` fetches,
        // read from the header in its first 64 KiB. A missing image is no candidate.
        let head = match self.cached(found.image_url.clone(), 64 * 1024, true).await {
            Ok(None) => return Ok(None),
            head => head.ok().flatten(),
        };
        let size = head.and_then(|head| {
            image::ImageReader::new(std::io::Cursor::new(head))
                .with_guessed_format()
                .ok()?
                .into_dimensions()
                .ok()
        });
        Ok(Some(CoverCandidate {
            source: found.source,
            id: found.id,
            title: found.title,
            artist_credit: found.artist_credit,
            date: found.date,
            country: found.country,
            track_count: found.track_count,
            thumbnail_path,
            image_url: found.image_url,
            size,
        }))
    }

    /// Up to four MusicBrainz releases with their Cover Art Archive front.
    /// Returns how many could not be loaded.
    async fn musicbrainz_covers(
        &self,
        artist: &str,
        album: &str,
        publish: &(dyn Fn(CoverCandidate) + Sync),
    ) -> Result<usize, String> {
        let data = self
            .search_musicbrainz("release", "release", artist, album)
            .await?;
        let mut failed = 0;
        for release in data["releases"].as_array().into_iter().flatten().take(4) {
            let Some(id) = release["id"].as_str().filter(|id| valid_mbid(id)) else {
                continue;
            };
            match self.caa_front(release, id, album).await {
                Ok(Some(found)) => self.publish_found(found, publish, &mut failed).await,
                Ok(None) => {}
                Err(_) => failed += 1,
            }
        }
        Ok(failed)
    }

    /// The front cover of one release; `None` if it has none.
    async fn caa_front(
        &self,
        release: &serde_json::Value,
        id: &str,
        album: &str,
    ) -> Result<Option<Found>, String> {
        let caa = Url::parse(&format!("https://coverartarchive.org/release/{id}/")).unwrap();
        let Some(bytes) = self.cached(caa, 2 * 1024 * 1024, false).await? else {
            return Ok(None);
        };
        let art: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        let Some(front) = art["images"].as_array().and_then(|xs| {
            xs.iter()
                .find(|x| x["front"] == true && x["approved"] == true)
        }) else {
            return Ok(None);
        };
        // Download only a small preview until the user chooses this image.
        let Some(image_id) = front["id"]
            .as_str()
            .map(str::to_owned)
            .or_else(|| front["id"].as_u64().map(|n| n.to_string()))
            .filter(|id| id.bytes().all(|c| c.is_ascii_digit()))
        else {
            return Ok(None);
        };
        Ok(Some(Found {
            source: CoverSource::MusicBrainz,
            id: id.into(),
            title: release["title"].as_str().unwrap_or(album).into(),
            artist_credit: artist_credit(release),
            date: release["date"].as_str().map(str::to_owned),
            country: release["country"].as_str().map(str::to_owned),
            track_count: release["track-count"]
                .as_u64()
                .and_then(|n| u32::try_from(n).ok()),
            thumbnail_url: Url::parse(&format!(
                "https://coverartarchive.org/release/{id}/{image_id}-250.jpg"
            ))
            .unwrap(),
            image_url: Url::parse(&format!(
                "https://coverartarchive.org/release/{id}/{image_id}-1200.jpg"
            ))
            .unwrap(),
        }))
    }

    /// Searches release groups for the original release year, independently of artwork.
    pub async fn find_album_years(
        &self,
        artist: &str,
        album: &str,
    ) -> Result<Vec<AlbumYearCandidate>, String> {
        let data = self
            .search_musicbrainz("release-group", "releasegroup", artist, album)
            .await?;
        album_years(&data)
    }

    /// Searches up to four MusicBrainz releases for an album, then fetches each
    /// release's tracklist (`inc=recordings`) and publishes it as soon as it is
    /// ready. Only call after an explicit user request. Never called by library scans.
    ///
    /// `expected_track_count` is only used locally to order fetches; it is never
    /// sent to MusicBrainz.
    pub async fn find_album_tracklists_with_progress(
        &self,
        artist: &str,
        album: &str,
        expected_track_count: Option<u32>,
        mut on_candidate: impl FnMut(ReleaseTracklist) + Send,
    ) -> Result<(), String> {
        let data = self
            .search_musicbrainz("release", "release", artist, album)
            .await?;
        let mut summaries = Vec::new();
        for release in data["releases"].as_array().into_iter().flatten().take(4) {
            let Some(id) = release["id"].as_str().filter(|id| valid_mbid(id)) else {
                continue;
            };
            if summaries
                .iter()
                .any(|existing: &ReleaseSummary| existing.id == id)
            {
                continue;
            }
            summaries.push(ReleaseSummary::from_search(release, id, album));
        }
        summaries.sort_by_key(|summary| {
            let official = summary.status.as_deref() == Some("Official");
            let exact_count =
                expected_track_count.is_some_and(|expected| summary.track_count == Some(expected));
            let count_diff = expected_track_count
                .and_then(|expected| summary.track_count.map(|count| count.abs_diff(expected)))
                .unwrap_or(u32::MAX);
            (
                std::cmp::Reverse(official),
                std::cmp::Reverse(exact_count),
                count_diff,
                std::cmp::Reverse(summary.score),
            )
        });
        for summary in summaries {
            let url = Url::parse(&format!(
                "https://musicbrainz.org/ws/2/release/{}?inc=recordings&fmt=json",
                summary.id
            ))
            .unwrap();
            let Some(bytes) = self.cached(url, 4 * 1024 * 1024, false).await? else {
                continue;
            };
            let detail: serde_json::Value =
                serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
            if let Some(tracklist) = parse_release_tracklist(&detail, &summary) {
                on_candidate(tracklist);
            }
        }
        Ok(())
    }

    async fn search_musicbrainz(
        &self,
        entity: &str,
        title_field: &str,
        artist: &str,
        album: &str,
    ) -> Result<serde_json::Value, String> {
        check_query(artist, album)?;
        tokio::fs::create_dir_all(&self.cache)
            .await
            .map_err(|e| e.to_string())?;
        let query = format!(
            "artist:\"{}\" AND {title_field}:\"{}\"",
            escape(artist.trim()),
            escape(album.trim())
        );
        let mut url = Url::parse(&format!("https://musicbrainz.org/ws/2/{entity}/")).unwrap();
        url.query_pairs_mut()
            .append_pair("query", &query)
            .append_pair("fmt", "json")
            .append_pair("limit", "4");
        let bytes = self
            .cached(url, 2 * 1024 * 1024, false)
            .await?
            .ok_or("MusicBrainz search was not found")?;
        serde_json::from_slice(&bytes).map_err(|e| e.to_string())
    }

    /// Fetch the bounded full image only for the selected candidate.
    pub async fn download_cover(&self, candidate: &CoverCandidate) -> Result<PathBuf, String> {
        let url = &candidate.image_url;
        if !allowed(url) {
            return Err("Untrusted artwork URL".into());
        }
        tokio::fs::create_dir_all(&self.cache)
            .await
            .map_err(|e| e.to_string())?;
        self.cached(url.clone(), MAX_BODY, false)
            .await?
            .ok_or("Cover is no longer available")?;
        Ok(self.cache_path(url, MAX_BODY, false))
    }
    /// Where `cached` keeps the body of `url`: a ranged read apart from the whole body.
    fn cache_path(&self, url: &Url, limit: usize, prefix: bool) -> PathBuf {
        let name = if prefix {
            format!("first-{limit}:{url}")
        } else {
            format!("full:{url}")
        };
        self.cache
            .join(blake3::hash(name.as_bytes()).to_hex().as_str())
    }
    /// The body of `url`, from the disk cache or the network. With `prefix`,
    /// only its first `limit` bytes (a ranged request), cached apart from the
    /// whole body.
    async fn cached(
        &self,
        url: Url,
        limit: usize,
        prefix: bool,
    ) -> Result<Option<Vec<u8>>, String> {
        let path = self.cache_path(&url, limit, prefix);
        if let Ok(meta) = tokio::fs::metadata(&path).await
            && meta.len() <= limit as u64
            && meta
                .modified()
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|age| age < TTL)
        {
            return tokio::fs::read(&path)
                .await
                .map(|b| if b.is_empty() { None } else { Some(b) })
                .map_err(|e| e.to_string());
        }
        let result = self.fetch(url, limit, prefix).await?;
        atomic_write(&path, result.as_deref().unwrap_or(&[])).await?;
        Ok(result)
    }
    async fn fetch(&self, url: Url, limit: usize, prefix: bool) -> Result<Option<Vec<u8>>, String> {
        if !allowed(&url) {
            return Err("Untrusted artwork URL".into());
        }
        // Hold the gate through response handling: concurrent callers cannot
        // ignore a server's Retry-After or an overload response.
        let gate = gate_for(&url);
        let mut next = gate.lock().await;
        for attempt in 0..2 {
            pace(&mut next, gate.interval).await?;
            let mut request = self.client.get(url.clone());
            if prefix {
                request = request.header("Range", format!("bytes=0-{}", limit - 1));
            }
            let mut response = request.send().await.map_err(|e| e.to_string())?;
            if matches!(
                response.status(),
                StatusCode::TOO_MANY_REQUESTS | StatusCode::SERVICE_UNAVAILABLE
            ) {
                let delay = retry_delay(
                    response
                        .headers()
                        .get("retry-after")
                        .and_then(|v| v.to_str().ok()),
                )
                .max(gate.interval);
                *next = Instant::now()
                    .checked_add(delay)
                    .unwrap_or_else(|| Instant::now() + Duration::from_secs(365 * 24 * 60 * 60));
                if attempt == 0 && delay <= MAX_WAIT {
                    continue;
                }
                return Err(BUSY.into());
            }
            if response.status() == StatusCode::NOT_FOUND {
                return Ok(None);
            }
            response.error_for_status_ref().map_err(|e| e.to_string())?;
            if !prefix && response.content_length().is_some_and(|n| n > limit as u64) {
                return Err("Artwork response is too large".into());
            }
            let mut bytes = Vec::new();
            while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
                if prefix {
                    // A server that ignores the range sends everything: stop at the limit.
                    let room = limit - bytes.len();
                    bytes.extend_from_slice(&chunk[..chunk.len().min(room)]);
                    if bytes.len() == limit {
                        break;
                    }
                } else if bytes.len() + chunk.len() > limit {
                    return Err("Artwork response is too large".into());
                } else {
                    bytes.extend_from_slice(&chunk);
                }
            }
            return Ok(Some(bytes));
        }
        unreachable!()
    }
}
fn check_query(artist: &str, album: &str) -> Result<(), String> {
    if artist.trim().is_empty() || album.trim().is_empty() {
        return Err("Artist and album are required".into());
    }
    if artist.len() > 4096 || album.len() > 4096 {
        return Err("Search text is too long".into());
    }
    Ok(())
}

fn deezer_url(artist: &str, album: &str) -> Url {
    let mut url = Url::parse("https://api.deezer.com/search/album").unwrap();
    url.query_pairs_mut()
        .append_pair("q", &format!("{} {}", artist.trim(), album.trim()))
        .append_pair("limit", "4");
    url
}

fn itunes_url(artist: &str, album: &str) -> Url {
    let mut url = Url::parse("https://itunes.apple.com/search").unwrap();
    url.query_pairs_mut()
        .append_pair("term", &format!("{} {}", artist.trim(), album.trim()))
        .append_pair("entity", "album")
        .append_pair("media", "music")
        .append_pair("limit", "4");
    url
}

/// Both services return loosely related albums: keep the searched artist's, by name
/// after case and space folding: the credit holds the searched name ("Artist feat. X"),
/// so a shorter name ("Pink" for "Pink Floyd") is not taken.
fn same_artist(searched: &str, found: &str) -> bool {
    let fold = |s: &str| {
        s.chars()
            .filter(|c| !c.is_whitespace())
            .flat_map(char::to_lowercase)
            .collect::<String>()
    };
    let (searched, found) = (fold(searched), fold(found));
    found.contains(&searched)
}

fn json_id(value: &serde_json::Value) -> Option<String> {
    value
        .as_u64()
        .map(|n| n.to_string())
        .or_else(|| value.as_str().map(str::to_owned))
}

fn json_count(value: &serde_json::Value) -> Option<u32> {
    value.as_u64().and_then(|n| u32::try_from(n).ok())
}

/// The hits of a Deezer album search by `artist`. An error comes as an `error` object.
fn deezer_covers(data: &serde_json::Value, artist: &str) -> Result<Vec<Found>, String> {
    if let Some(error) = data.get("error") {
        return Err(format!(
            "Deezer: {}",
            error["message"].as_str().unwrap_or("error")
        ));
    }
    let albums = data["data"].as_array().ok_or("Invalid Deezer response")?;
    Ok(albums
        .iter()
        .take(4)
        .filter_map(|album| {
            let credit = album["artist"]["name"].as_str()?;
            same_artist(artist, credit).then_some(())?;
            Some(Found {
                source: CoverSource::Deezer,
                id: json_id(&album["id"])?,
                title: album["title"].as_str()?.to_owned(),
                artist_credit: credit.to_owned(),
                date: None,
                country: None,
                track_count: json_count(&album["nb_tracks"]),
                thumbnail_url: Url::parse(album["cover_medium"].as_str()?).ok()?,
                image_url: Url::parse(album["cover_xl"].as_str()?).ok()?,
            })
        })
        .collect())
}

/// The hits of an iTunes album search by `artist`.
fn itunes_covers(data: &serde_json::Value, artist: &str) -> Result<Vec<Found>, String> {
    let albums = data["results"]
        .as_array()
        .ok_or("Invalid iTunes response")?;
    Ok(albums
        .iter()
        .take(4)
        .filter_map(|album| {
            let credit = album["artistName"].as_str()?;
            same_artist(artist, credit).then_some(())?;
            let base = album["artworkUrl100"]
                .as_str()?
                .strip_suffix("100x100bb.jpg")?;
            Some(Found {
                source: CoverSource::ITunes,
                id: json_id(&album["collectionId"])?,
                title: album["collectionName"].as_str()?.to_owned(),
                artist_credit: credit.to_owned(),
                date: album["releaseDate"]
                    .as_str()
                    .and_then(|d| d.split('T').next())
                    .map(str::to_owned),
                country: album["country"].as_str().map(str::to_owned),
                track_count: json_count(&album["trackCount"]),
                thumbnail_url: Url::parse(&format!("{base}250x250bb.jpg")).ok()?,
                image_url: Url::parse(&format!("{base}1200x1200bb.jpg")).ok()?,
            })
        })
        .collect())
}

fn thumbnail(bytes: Vec<u8>) -> Result<Vec<u8>, String> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(10_000);
    limits.max_image_height = Some(10_000);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let decoded = reader
        .decode()
        .map_err(|e| format!("Invalid online artwork: {e}"))?;
    let mut preview = std::io::Cursor::new(Vec::new());
    decoded
        .thumbnail(250, 250)
        .write_to(&mut preview, image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(preview.into_inner())
}

/// Waits for the next request slot, then books the one after `interval`. A server
/// cooldown longer than `MAX_WAIT` fails at once and stays in place for later requests.
async fn pace(next: &mut Instant, interval: Duration) -> Result<(), String> {
    if next.saturating_duration_since(Instant::now()) > MAX_WAIT {
        return Err(BUSY.into());
    }
    tokio::time::sleep_until(*next).await;
    *next = Instant::now() + interval;
    Ok(())
}

fn allowed(url: &Url) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none_or(|p| p == 443)
        && url.host_str().is_some_and(|h| {
            matches!(
                h,
                "musicbrainz.org"
                    | "coverartarchive.org"
                    | "archive.org"
                    | "api.deezer.com"
                    | "itunes.apple.com"
            ) || [".archive.org", ".dzcdn.net", ".mzstatic.com"]
                .iter()
                .any(|suffix| h.ends_with(suffix))
        })
}
fn artist_credit(release: &serde_json::Value) -> String {
    release["artist-credit"]
        .as_array()
        .map(|xs| {
            xs.iter()
                .map(|x| {
                    format!(
                        "{}{}",
                        x["name"]
                            .as_str()
                            .or_else(|| x["artist"]["name"].as_str())
                            .unwrap_or(""),
                        x["joinphrase"].as_str().unwrap_or("")
                    )
                })
                .collect::<String>()
        })
        .unwrap_or_default()
}

fn album_years(data: &serde_json::Value) -> Result<Vec<AlbumYearCandidate>, String> {
    let groups = data["release-groups"]
        .as_array()
        .ok_or("Invalid MusicBrainz search response")?;
    Ok(groups
        .iter()
        .take(4)
        .filter_map(|group| {
            let title = group["title"].as_str()?.to_owned();
            let date = group["first-release-date"].as_str()?;
            let year = date.split('-').next()?;
            if year.len() != 4 || !year.bytes().all(|byte| byte.is_ascii_digit()) {
                return None;
            }
            let year: u32 = year.parse().ok()?;
            (year > 0).then(|| AlbumYearCandidate {
                title,
                year,
                artist: artist_credit(group),
                disambiguation: group["disambiguation"].as_str().unwrap_or("").into(),
            })
        })
        .collect())
}

#[derive(Debug, Clone)]
struct ReleaseSummary {
    id: String,
    title: String,
    artist_credit: String,
    date: Option<String>,
    country: Option<String>,
    status: Option<String>,
    disambiguation: String,
    track_count: Option<u32>,
    score: u8,
}

impl ReleaseSummary {
    fn from_search(release: &serde_json::Value, id: &str, fallback_album: &str) -> Self {
        Self {
            id: id.into(),
            title: release["title"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(fallback_album)
                .into(),
            artist_credit: artist_credit(release),
            date: release["date"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .map(str::to_owned),
            country: release["country"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .map(str::to_owned),
            status: release["status"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .map(str::to_owned),
            disambiguation: release["disambiguation"].as_str().unwrap_or("").into(),
            track_count: release["track-count"]
                .as_u64()
                .and_then(|n| u32::try_from(n).ok()),
            score: release["score"]
                .as_u64()
                .or_else(|| release["score"].as_str().and_then(|s| s.parse().ok()))
                .unwrap_or(0)
                .min(100) as u8,
        }
    }
}

fn parse_release_tracklist(
    detail: &serde_json::Value,
    summary: &ReleaseSummary,
) -> Option<ReleaseTracklist> {
    let media = detail["media"].as_array()?;
    let mut tracks = Vec::new();
    let mut non_empty_media = 0u32;
    let mut formats = Vec::new();
    for (medium_index, medium) in media.iter().enumerate() {
        let disc_number = medium["position"]
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .filter(|&n| n > 0)
            .unwrap_or(medium_index as u32 + 1);
        let Some(medium_tracks) = medium["tracks"].as_array() else {
            continue;
        };
        let mut medium_count = 0usize;
        for track in medium_tracks {
            let Some(track_number) = track["position"]
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .filter(|&n| n > 0)
                .or_else(|| {
                    track["number"]
                        .as_str()
                        .and_then(|s| s.trim().parse::<u32>().ok())
                        .filter(|&n| n > 0)
                })
            else {
                continue;
            };
            let Some(title) = track["title"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .or_else(|| {
                    track["recording"]["title"]
                        .as_str()
                        .filter(|s| !s.trim().is_empty())
                })
            else {
                continue;
            };
            let duration_seconds = track["length"]
                .as_u64()
                .or_else(|| track["recording"]["length"].as_u64())
                .and_then(|ms| u32::try_from((ms + 500) / 1000).ok())
                .filter(|&s| s > 0);
            tracks.push(ReleaseTrack {
                disc_number,
                track_number,
                title: title.trim().to_owned(),
                duration_seconds,
            });
            medium_count += 1;
        }
        if medium_count > 0 {
            non_empty_media += 1;
            if let Some(format) = medium["format"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                formats.push(format.to_owned());
            }
        }
    }
    if tracks.is_empty() {
        return None;
    }
    let credit = artist_credit(detail);
    let artist_credit = if credit.is_empty() {
        summary.artist_credit.clone()
    } else {
        credit
    };
    let release_title = detail["title"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| summary.title.clone());
    let date = detail["date"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
        .or_else(|| summary.date.clone());
    let country = detail["country"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
        .or_else(|| summary.country.clone());
    let status = detail["status"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
        .or_else(|| summary.status.clone());
    let disambiguation = detail["disambiguation"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| summary.disambiguation.clone());
    Some(ReleaseTracklist {
        release_mbid: summary.id.clone(),
        release_title,
        artist_credit,
        date,
        country,
        status,
        disambiguation,
        format: summarize_formats(&formats),
        disc_count: non_empty_media.max(1),
        track_count: tracks.len() as u32,
        score: summary.score,
        tracks,
    })
}

fn summarize_formats(formats: &[String]) -> Option<String> {
    if formats.is_empty() {
        return None;
    }
    let mut grouped: Vec<(&str, usize)> = Vec::new();
    for format in formats {
        if let Some((_, count)) = grouped.iter_mut().find(|(name, _)| *name == format) {
            *count += 1;
        } else {
            grouped.push((format.as_str(), 1));
        }
    }
    Some(
        grouped
            .into_iter()
            .map(|(name, count)| {
                if count > 1 {
                    format!("{count}×{name}")
                } else {
                    name.to_owned()
                }
            })
            .collect::<Vec<_>>()
            .join(" + "),
    )
}

fn valid_mbid(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(i, b)| {
            if [8, 13, 18, 23].contains(&i) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
}
fn escape(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if "+-&|!(){}[]^\"~*?:\\/".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}
fn retry_delay(value: Option<&str>) -> Duration {
    value
        .and_then(|v| {
            v.parse::<u64>().ok().map(Duration::from_secs).or_else(|| {
                httpdate::parse_http_date(v)
                    .ok()
                    .map(|t| t.duration_since(SystemTime::now()).unwrap_or_default())
            })
        })
        .unwrap_or(Duration::from_secs(5))
}
/// Each write has its own temporary file: concurrent writers of one cache
/// entry never interleave, the last rename wins with a whole body.
async fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let temp = path.with_extension(format!("{}-{n}.part", std::process::id()));
    let result = async {
        tokio::fs::write(&temp, bytes).await?;
        tokio::fs::rename(&temp, path).await
    }
    .await;
    if result.is_err() {
        let _ = tokio::fs::remove_file(&temp).await;
    }
    result.map_err(|e| e.to_string())
}
#[cfg(test)]
mod tests;
