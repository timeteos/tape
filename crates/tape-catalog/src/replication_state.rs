use libsql::params;
use tape_core::NodeId;

use crate::CatalogError;
use crate::catalog::Catalog;
use crate::types::PeerReplicationState;

impl Catalog {
    pub async fn read_replication_state(
        &self,
        peer_node_id: &NodeId,
    ) -> Result<Option<PeerReplicationState>, CatalogError> {
        let mut rows = self
            .inner
            .connection
            .query(
                "SELECT payload FROM replication_state WHERE peer_node_id = ?1 LIMIT 1",
                params![peer_node_id.0.as_str()],
            )
            .await?;
        let Some(row) = rows.next().await? else {
            return Ok(None);
        };
        let payload: String = row.get(0)?;
        serde_json::from_str(&payload).map(Some).map_err(Into::into)
    }

    pub async fn list_replication_states(&self) -> Result<Vec<PeerReplicationState>, CatalogError> {
        let mut rows = self
            .inner
            .connection
            .query(
                "SELECT payload FROM replication_state ORDER BY peer_node_id ASC",
                (),
            )
            .await?;
        let mut states = Vec::new();
        while let Some(row) = rows.next().await? {
            let payload: String = row.get(0)?;
            states.push(serde_json::from_str(&payload)?);
        }
        Ok(states)
    }

    pub async fn write_replication_state(
        &self,
        state: &PeerReplicationState,
    ) -> Result<(), CatalogError> {
        let payload = serde_json::to_string(state)?;
        self.inner
            .connection
            .execute(
                r#"
                INSERT INTO replication_state (peer_node_id, payload)
                VALUES (?1, ?2)
                ON CONFLICT(peer_node_id) DO UPDATE SET payload = excluded.payload
                "#,
                params![state.peer_node_id.0.as_str(), payload],
            )
            .await?;
        Ok(())
    }
}
