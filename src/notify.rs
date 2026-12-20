//! Windows toast notifications (via WinRT through `notify-rust`).

/// Show a toast without blocking the UI thread.
pub fn toast(title: &str, body: &str) {
    let title = title.to_string();
    let body = body.to_string();
    std::thread::spawn(move || {
        let result = notify_rust::Notification::new()
            .appname("Battery Hub")
            .summary(&title)
            .body(&body)
            .show();
        if let Err(e) = result {
            crate::store::log_line(&format!("Уведомление не показано: {e}"));
        }
    });
}
