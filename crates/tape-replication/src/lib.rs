use tape_protocol::{PushOperations, PushOperationsAck};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplicationError {
    pub message: String,
}

pub trait ReplicationTransport {
    fn push_operations(
        &mut self,
        request: PushOperations,
    ) -> Result<PushOperationsAck, ReplicationError>;
}

pub struct Replicator<T> {
    transport: T,
}

impl<T> Replicator<T>
where
    T: ReplicationTransport,
{
    pub fn new(transport: T) -> Self {
        Self { transport }
    }

    pub fn push(&mut self, request: PushOperations) -> Result<PushOperationsAck, ReplicationError> {
        self.transport.push_operations(request)
    }
}

