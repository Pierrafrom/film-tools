//! Telling the user what happened (spec 003 R10).

/// Shows a message to the user.
pub trait Notifier {
    /// Show `body` under `title`. Failures are the implementation's to log:
    /// a notification that cannot be shown never stops the watcher.
    fn notify(&self, title: &str, body: &str);
}

/// Windows toast notifications (desktop notifications elsewhere).
#[derive(Debug, Clone, Copy, Default)]
pub struct ToastNotifier;

impl Notifier for ToastNotifier {
    fn notify(&self, title: &str, body: &str) {
        if let Err(error) = notify_rust::Notification::new()
            .summary(title)
            .body(body)
            .show()
        {
            tracing::warn!(%error, "notification could not be shown");
        }
    }
}
