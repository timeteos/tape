use std::sync::Arc;

use crate::device::Device;
use crate::runtime::RuntimeNode;
use crate::{CommandSender, CommandView, DeviceSettings, SetupCommand, StatusViewModel, ViewNode};

#[derive(Clone)]
pub struct SetupView {
    pub device_name: String,
    pub device_id: String,
    pub status: ViewNode<StatusViewModel>,
    pub settings: ViewNode<DeviceSettings>,
}

#[derive(Clone)]
pub(crate) struct SetupState {
    /// The device a library is created or joined on.
    pub(crate) device: Arc<Device>,
    device_name: String,
    status: RuntimeNode<StatusViewModel>,
}

impl SetupState {
    pub(crate) fn new(device: Arc<Device>) -> Self {
        Self {
            device_name: device.name.current(),
            device,
            status: RuntimeNode::named("setup.status", StatusViewModel::default()),
        }
    }

    pub(crate) fn to_view(&self) -> SetupView {
        SetupView {
            device_name: self.device_name.clone(),
            device_id: self.device.identity.peer_id().0,
            status: self.status.view_node(),
            settings: self.device.settings.view_node(),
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

    pub(crate) fn publish_last_error(&self, error: crate::AppError) {
        self.status.update(|status| status.last_error = Some(error));
    }
}
