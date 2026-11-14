//! Importing files (ADR 0006): finding the files of a folder that may be
//! audio, and making of each a normalized copy (its audio, without its
//! metadata), its cover, and the fields of its track.
//!
//! Desktop only: the desktop app adapts these two functions to the app's
//! `Importer` trait. Nothing here touches a database or the network.

mod formats;
mod list;
mod prepare;
mod tags;

pub use formats::Format;
pub use list::list;
pub use prepare::{prepare, prepare_image};
