//! What the app does today (`TrackFilter::Text` in `query_sql.rs`): the whole
//! trimmed query as a substring of `lower(title)`, `lower(artist)` or
//! `lower(album)`. SQLite's `lower` is ASCII only, the needle is lowered with
//! Rust's `to_lowercase` as in the app. `%` and `_` in the query are not
//! treated as wildcards here.

use super::rank::Order;
use super::{Footprint, Method, Results};
use crate::library::Library;

#[derive(Default)]
pub struct Like {
    tracks: Vec<[String; 3]>,
    albums: Vec<String>,
    artists: Vec<String>,
    order: Option<Order>,
}

impl Method for Like {
    fn name(&self) -> String {
        "like".to_owned()
    }

    fn prepare(&mut self, library: &Library) -> Result<(), String> {
        let lower = |s: &str| s.to_ascii_lowercase();
        self.tracks = library
            .tracks
            .iter()
            .map(|t| [lower(&t.title), lower(&t.artist), lower(&t.album)])
            .collect();
        self.albums = library.albums.iter().map(|a| lower(&a.title)).collect();
        self.artists = library.artists.iter().map(|a| lower(a)).collect();
        self.order = Some(Order::new(library));
        Ok(())
    }

    fn search(&mut self, query: &str) -> Results {
        let needle = query.trim().to_lowercase();
        if needle.is_empty() {
            return Results::default();
        }
        let order = self.order.as_ref().expect("prepare first");
        let hits = |names: &[String]| -> Vec<usize> {
            names
                .iter()
                .enumerate()
                .filter(|(_, n)| n.contains(&needle))
                .map(|(i, _)| i)
                .collect()
        };
        let mut artists = hits(&self.artists);
        let mut albums = hits(&self.albums);
        let mut tracks: Vec<usize> = (0..self.tracks.len())
            .filter(|i| self.tracks[*i].iter().any(|s| s.contains(&needle)))
            .collect();
        artists.sort_by_key(|i| order.artists[*i]);
        albums.sort_by_key(|i| order.albums[*i]);
        tracks.sort_by_key(|i| order.tracks[*i]);
        Results {
            artists,
            albums,
            tracks,
            merged: None,
        }
    }

    fn footprint(&self) -> Footprint {
        let strings: usize = self
            .tracks
            .iter()
            .flatten()
            .chain(&self.albums)
            .chain(&self.artists)
            .map(|s| s.len() + 24)
            .sum();
        Footprint {
            bytes: strings as u64,
            kind: "memory",
        }
    }
}
