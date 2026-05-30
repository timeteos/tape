use std::sync::Arc;

use tape_catalog::Catalog;
use tape_core::{DeviceId, NodeId};
use tape_replication::{ReplicationManager, ReplicationServerHandle};

use crate::{AppError, AppResult};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LibraryAdvertisement {
    pub pairing_code: String,
    pub expires_at_unix_ms: i64,
}

pub(crate) struct LibraryAdvertiser {
    catalog: Catalog,
    device_id: String,
    device_name: String,
    replication: ReplicationManager,
    replication_server: Option<ReplicationServerHandle>,
}

impl LibraryAdvertiser {
    pub(crate) fn new(
        catalog: Catalog,
        device_id: impl Into<String>,
        device_name: impl Into<String>,
    ) -> AppResult<Self> {
        let device_id = device_id.into();
        let device_name = device_name.into();
        let replication = ReplicationManager::with_identity(
            NodeId(format!("node:{device_id}")),
            DeviceId(device_id.clone()),
            device_name.clone(),
        )
        .map_err(replication_error)?;

        Ok(Self {
            catalog,
            device_id,
            device_name,
            replication,
            replication_server: None,
        })
    }

    pub(crate) async fn start_pairing_advertisement(&mut self) -> AppResult<LibraryAdvertisement> {
        eprintln!(
            "[tape-app] library advertisement starting device={} name={}",
            self.device_id, self.device_name
        );

        if self.replication_server.is_none() {
            let server = self
                .replication
                .start_replication_server(Arc::new(self.catalog.clone()))
                .await
                .map_err(replication_error)?;
            eprintln!(
                "[tape-app] library replication advertised address={} port={}",
                server.address, server.port
            );
            self.replication_server = Some(server);
        }

        let session = self
            .replication
            .start_pairing_server()
            .await
            .map_err(replication_error)?;
        eprintln!(
            "[tape-app] library pairing advertised code_len={} expires_at_unix_ms={}",
            session.code.0.len(),
            session.expires_at_unix_ms
        );

        Ok(LibraryAdvertisement {
            pairing_code: session.code.0,
            expires_at_unix_ms: session.expires_at_unix_ms,
        })
    }

    pub(crate) async fn stop_pairing_advertisement(&mut self) -> AppResult<()> {
        eprintln!(
            "[tape-app] library advertisement stopping device={}",
            self.device_id
        );
        self.replication.stop_pairing_server().await;
        self.replication_server.take();
        Ok(())
    }
}

fn replication_error(error: tape_replication::ReplicationError) -> AppError {
    AppError::new(format!("replication error: {}", error.message))
}
