use serde::{Deserialize, Serialize};
use tape_app::ShareView;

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
        tracks: u32,
        bytes: u64,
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
        tracks: u32,
        bytes: u64,
    },
    Transferring {
        done: u64,
        bytes: u64,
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
                tracks,
                bytes,
                limit,
            } => Self::Inviting {
                code,
                qr,
                tracks,
                bytes,
                limit,
            },
            ShareView::Connecting { direct } => Self::Connecting { direct },
            ShareView::Preview {
                sender,
                tracks,
                bytes,
            } => Self::Preview {
                sender,
                tracks,
                bytes,
            },
            ShareView::Transferring { done, bytes } => Self::Transferring { done, bytes },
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
