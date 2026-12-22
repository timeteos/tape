use serde::{Deserialize, Serialize};
use tape_app::{ShareOffer, ShareView};

/// The music shared.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShareOfferDto {
    pub title: String,
    pub subtitle: Option<String>,
    /// The path of a picture, there as long as the music is offered or moving.
    pub cover: Option<String>,
    pub tracks: u32,
    pub bytes: u64,
}

impl From<ShareOffer> for ShareOfferDto {
    fn from(value: ShareOffer) -> Self {
        Self {
            title: value.title,
            subtitle: value.subtitle,
            cover: value.cover.map(|path| path.to_string_lossy().into_owned()),
            tracks: value.tracks,
            bytes: value.bytes,
        }
    }
}

/// Where sharing music with another device stands (ADR 0019).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "kind"
)]
pub enum ShareDto {
    Preparing,
    /// `qr` is the code as square rows, dark modules true, without the quiet
    /// border.
    Inviting {
        code: String,
        qr: Vec<Vec<bool>>,
        offer: ShareOfferDto,
        /// The tracks left out: their files are not on this device.
        missing: u32,
        /// Why some devices cannot receive it yet, and what to do about it.
        limit: Option<String>,
    },
    /// `direct` when a device leaves its Wi-Fi network for the other's.
    Connecting {
        direct: bool,
    },
    /// What the sender offers, to accept or decline.
    Preview {
        sender: String,
        offer: ShareOfferDto,
    },
    /// `done`: bytes, out of the offer's.
    Transferring {
        done: u64,
        offer: ShareOfferDto,
    },
    /// `skipped`: the tracks that could not be exported or imported.
    Sent {
        skipped: usize,
    },
    /// Received whole, and imported.
    Received {
        skipped: usize,
    },
    Declined,
    /// Both devices have the same library: nothing to transfer.
    SameLibrary,
    Failed {
        reason: String,
    },
}

impl From<ShareView> for ShareDto {
    fn from(value: ShareView) -> Self {
        match value {
            ShareView::Preparing => Self::Preparing,
            ShareView::Inviting {
                code,
                qr,
                offer,
                missing,
                limit,
            } => Self::Inviting {
                code,
                qr,
                offer: offer.into(),
                missing,
                limit,
            },
            ShareView::Connecting { direct } => Self::Connecting { direct },
            ShareView::Preview { sender, offer } => Self::Preview {
                sender,
                offer: offer.into(),
            },
            ShareView::Transferring { done, offer } => Self::Transferring {
                done,
                offer: offer.into(),
            },
            ShareView::Sent { skipped } => Self::Sent { skipped },
            ShareView::Received { skipped } => Self::Received { skipped },
            ShareView::Declined => Self::Declined,
            ShareView::SameLibrary => Self::SameLibrary,
            ShareView::Failed(reason) => Self::Failed { reason },
        }
    }
}

#[cfg(test)]
mod tests;
