use std::sync::Arc;

use tokio::sync::watch;

use crate::device::Device;
use crate::runtime::RuntimeNode;
use crate::{
    CommandSender, CommandView, DeviceSettings, JoiningViewModel, OnboardingCommand,
    StatusViewModel, ViewNode,
};

#[derive(Clone)]
pub struct OnboardingView {
    pub device_name: String,
    pub device_id: String,
    pub status: ViewNode<StatusViewModel>,
    pub settings: ViewNode<DeviceSettings>,
    pub joining: ViewNode<JoiningViewModel>,
}

#[derive(Clone)]
pub(crate) struct OnboardingState {
    /// The device a library is created or joined on.
    pub(crate) device: Arc<Device>,
    device_name: String,
    status: RuntimeNode<StatusViewModel>,
    joining: RuntimeNode<JoiningViewModel>,
    /// The user is done with the onboarding screens
    /// ([`OnboardingCommand::Finish`]).
    finished: watch::Sender<bool>,
    closed: watch::Sender<bool>,
}

impl OnboardingState {
    pub(crate) fn new(device: Arc<Device>) -> Self {
        Self {
            device_name: device.name.current(),
            device,
            status: RuntimeNode::named("onboarding.status", StatusViewModel::default()),
            joining: RuntimeNode::named("onboarding.joining", JoiningViewModel::Idle),
            finished: watch::channel(false).0,
            closed: watch::channel(false).0,
        }
    }

    pub(crate) fn to_view(&self) -> OnboardingView {
        OnboardingView {
            device_name: self.device_name.clone(),
            device_id: self.device.identity.peer_id().0,
            status: self.status.view_node(),
            settings: self.device.settings.view_node(),
            joining: self.joining.view_node(),
        }
    }

    pub(crate) fn to_command_view(
        &self,
        commands: CommandSender<OnboardingCommand>,
    ) -> CommandView<OnboardingCommand, OnboardingView> {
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

    pub(crate) fn publish_joining(&self, joining: JoiningViewModel) {
        self.joining.publish(joining);
    }

    pub(crate) fn is_joining(&self) -> bool {
        self.joining.current() != JoiningViewModel::Idle
    }

    /// The user is done with the screens: a library joined opens once its
    /// first sync is done. Kept if no library is being joined yet (a
    /// device with no screens finishes before it joins).
    pub(crate) fn finish(&self) {
        self.finished.send_replace(true);
    }

    pub(crate) fn close(&self) {
        self.closed.send_replace(true);
    }

    pub(crate) async fn wait_closed(&self) {
        let _ = self.closed.subscribe().wait_for(|closed| *closed).await;
    }

    /// Wait until the user is done with the screens (at once if they
    /// already are).
    pub(crate) async fn wait_finished(&self) {
        let _ = self.finished.subscribe().wait_for(|done| *done).await;
    }
}
