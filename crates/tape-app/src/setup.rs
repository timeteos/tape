use crate::runtime::RuntimeNode;
use crate::{
    CommandSender, CommandView, ReplicationViewModel, SetupCommand, StatusViewModel, ViewNode,
};

#[derive(Clone)]
pub struct SetupView {
    pub device_name: String,
    pub device_id: String,
    pub status: ViewNode<StatusViewModel>,
    pub replication: ViewNode<ReplicationViewModel>,
}

#[derive(Clone)]
pub(crate) struct SetupState {
    device_name: String,
    device_id: String,
    status: RuntimeNode<StatusViewModel>,
    replication: RuntimeNode<ReplicationViewModel>,
}

impl SetupState {
    pub(crate) fn new(device_name: impl Into<String>, device_id: impl Into<String>) -> Self {
        Self {
            device_name: device_name.into(),
            device_id: device_id.into(),
            status: RuntimeNode::named("setup.status", StatusViewModel::default()),
            replication: RuntimeNode::named("setup.replication", ReplicationViewModel::default()),
        }
    }

    pub(crate) fn to_view(&self) -> SetupView {
        SetupView {
            device_name: self.device_name.clone(),
            device_id: self.device_id.clone(),
            status: self.status.view_node(),
            replication: self.replication.view_node(),
        }
    }

    pub(crate) fn to_command_view(
        &self,
        commands: CommandSender<SetupCommand>,
    ) -> CommandView<SetupCommand, SetupView> {
        CommandView {
            commands,
            views: self.to_view(),
        }
    }

    pub(crate) fn publish_status(&self, status: StatusViewModel) {
        self.status.publish(status);
    }

    pub(crate) fn publish_replication(&self, replication: ReplicationViewModel) {
        self.replication.publish(replication);
    }
}
