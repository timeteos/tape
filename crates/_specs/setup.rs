
#[derive(Clone)]
pub struct SetupState {
    pub device_name: String,
    pub device_id: String,
    pub status: RuntimeNode<StatusViewModel>,
    pub replication: RuntimeNode<ReplicationViewModel>,
}

pub struct SetupView {
    pub device_name: String,
    pub device_id: String,
    pub status: ViewNode<StatusViewModel>,
    pub replication: ViewNode<ReplicationViewModel>,
}


impl SetupState {
    fn to_view(&self) -> SetupView {
        AppView {
            self.status.view_node(),
            ...
        }
    }

    fn to_command_view(&self) -> CommandView<AppCommand, AppView> {
        CommandView {
            commands: CommandSender<AppCommand>::new(),
            views: self.to_view()
        }
    }
}

#[derive(Debug)]
pub enum SetupCommand {
    ImportPath(PathBuf),
    StartLibraryDiscovery,
    StopLibraryDiscovery,
    SubmitPairingCode(String),
}
