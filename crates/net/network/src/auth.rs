//! Session-bound membership and identity proofs (ADR 0004).
//! Fixed-length messages, client membership first, server identity first.

use ring::hmac;
use tape_core::ops::{DeviceKey, DiscoverySecret};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::identity::{Identity, verify_proof};

pub(crate) const EXPORTER: &[u8] = b"EXPORTER-tape-sync-0";

#[cfg(test)]
mod tests;

fn message(role: &[u8], exporter: &[u8; 32]) -> Vec<u8> {
    [role, exporter].concat()
}

pub(crate) async fn membership<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut S,
    secret: DiscoverySecret,
    exporter: &[u8; 32],
    server: bool,
) -> Option<()> {
    let key = hmac::Key::new(hmac::HMAC_SHA256, &secret.0);
    let (send, receive) = if server {
        (
            b"server membership".as_slice(),
            b"client membership".as_slice(),
        )
    } else {
        (
            b"client membership".as_slice(),
            b"server membership".as_slice(),
        )
    };
    let tag = hmac::sign(&key, &message(send, exporter));
    if !server {
        stream.write_all(tag.as_ref()).await.ok()?;
        stream.flush().await.ok()?;
    }
    let mut theirs = [0; 32];
    stream.read_exact(&mut theirs).await.ok()?;
    hmac::verify(&key, &message(receive, exporter), &theirs).ok()?;
    if server {
        stream.write_all(tag.as_ref()).await.ok()?;
        stream.flush().await.ok()?;
    }
    Some(())
}

pub(crate) async fn send_identity<S: AsyncWrite + Unpin>(
    stream: &mut S,
    identity: &Identity,
    exporter: &[u8; 32],
    server: bool,
) -> Option<()> {
    let role = if server {
        b"server identity"
    } else {
        b"client identity"
    };
    let proof = identity.proof(&message(role, exporter)).ok()?;
    stream.write_all(&proof).await.ok()?;
    stream.flush().await.ok()?;
    Some(())
}

pub(crate) async fn receive_identity<S: AsyncRead + Unpin>(
    stream: &mut S,
    exporter: &[u8; 32],
    server: bool,
) -> Option<DeviceKey> {
    let role = if server {
        b"server identity"
    } else {
        b"client identity"
    };
    let mut proof = [0; 129];
    stream.read_exact(&mut proof).await.ok()?;
    verify_proof(&proof, &message(role, exporter))
}
