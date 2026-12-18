use super::*;
#[tokio::test]
async fn native_permission_callback_is_async_cancellation_safe_and_delivery_checks_permission() {
    struct Host {
        requests: tokio::sync::mpsc::UnboundedSender<u64>,
        notices: tokio::sync::mpsc::UnboundedSender<String>,
        permission: Mutex<String>,
    }
    impl NotificationHost for Host {
        fn permission_status(&self) -> Result<String, HostError> {
            Ok(self.permission.lock().unwrap().clone())
        }
        fn request_permission(&self, id: u64) -> Result<(), HostError> {
            self.requests.send(id).unwrap();
            Ok(())
        }
        fn show_notification(
            &self,
            id: String,
            _: String,
            _: String,
            _: Option<String>,
        ) -> Result<(), HostError> {
            self.notices.send(id).unwrap();
            Ok(())
        }
        fn dismiss_notification(&self, id: String) -> Result<(), HostError> {
            self.notices.send(format!("dismiss:{id}")).unwrap();
            Ok(())
        }
    }
    let (requests, mut request_rx) = tokio::sync::mpsc::unbounded_channel();
    let (notices, mut notice_rx) = tokio::sync::mpsc::unbounded_channel();
    let host = Arc::new(Host {
        requests,
        notices,
        permission: Mutex::new("denied".into()),
    });
    install_notification_host(host.clone());
    let cancelled = tokio::spawn(async { MobileNotifications.request_permission().await });
    let id = request_rx.recv().await.unwrap();
    cancelled.abort();
    let _ = cancelled.await;
    assert!(!pending().lock().unwrap().contains_key(&id));
    complete_notification_permission(id, "granted".into()); // Late native response is harmless.
    let request = tokio::spawn(async { MobileNotifications.request_permission().await });
    let id = request_rx.recv().await.unwrap();
    complete_notification_permission(id, "granted".into());
    assert_eq!(request.await.unwrap().unwrap(), Permission::Granted);
    let notice = Notification {
        id: "download".into(),
        title: "Failed".into(),
        body: "Offline".into(),
        image: None,
        transient: false,
    };
    assert_eq!(
        MobileNotifications.show(notice.clone()).await,
        Err(Error::PermissionDenied)
    );
    assert!(notice_rx.try_recv().is_err());
    *host.permission.lock().unwrap() = "granted".into();
    MobileNotifications.show(notice).await.unwrap();
    assert_eq!(notice_rx.recv().await.unwrap(), "download");
    MobileNotifications
        .dismiss("download".into())
        .await
        .unwrap();
    assert_eq!(notice_rx.recv().await.unwrap(), "dismiss:download");
}
