use std::sync::OnceLock;
use tokio::sync::mpsc::UnboundedSender;

static LOG_SENDER: OnceLock<UnboundedSender<String>> = OnceLock::new();

pub fn set_log_sender(sender: UnboundedSender<String>) {
    let _ = LOG_SENDER.set(sender);
}

pub fn log_line(message: impl Into<String>) {
    let message = message.into();
    println!("{message}");
    if let Some(sender) = LOG_SENDER.get() {
        let _ = sender.send(message);
    }
}

pub fn log_error(message: impl Into<String>) {
    let message = message.into();
    eprintln!("{message}");
    if let Some(sender) = LOG_SENDER.get() {
        let _ = sender.send(message);
    }
}

#[macro_export]
macro_rules! logln {
    ($($arg:tt)*) => {
        $crate::utils::log::log_line(format!("[{}:{}] {}", file!(), line!(), format!($($arg)*)));
    };
}

#[macro_export]
macro_rules! logerr {
    ($($arg:tt)*) => {
        $crate::utils::log::log_error(format!("[{}:{}] {}", file!(), line!(), format!($($arg)*)));
    };
}
