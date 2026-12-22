//! System notifications on Windows: toasts, silent, since Pitwall plays its own sound
//! (`sound.rs`). A toast names the app it comes from by an AppUserModelID that Windows knows from
//! a Start menu shortcut: the NSIS and MSI installers give Pitwall's shortcut the bundle
//! identifier. A dev binary has no shortcut, so it posts on behalf of PowerShell, as Tauri's own
//! notification plugin does. A click on the toast opens the project while Pitwall runs.
//!
//! Whether Windows shows Pitwall's toasts is asked of it when the first run's last step shows it
//! (`access`), never kept. Windows has no question of its own to ask the user first.

use std::path::Path;
use std::sync::OnceLock;
use std::thread;

use tauri_winrt_notification::{IconCrop, Toast};
use windows::core::HSTRING;
use windows::UI::Notifications::{NotificationSetting, ToastNotificationManager};

/// `identifier` in `tauri.conf.json`: the AppUserModelID of the installed app's shortcut.
const APP_ID: &str = "com.aenzenith.pitwall";

type OnClick = Box<dyn Fn(String) + Send + Sync>;

/// What a click on a notification does with its project.
static ON_CLICK: OnceLock<OnClick> = OnceLock::new();
static BUNDLED: OnceLock<bool> = OnceLock::new();

/// Once, at start: takes the clicks and picks the sender (the installed app, or PowerShell).
pub fn start(bundled: bool, on_click: impl Fn(String) + Send + Sync + 'static) {
    let _ = BUNDLED.set(bundled);
    let _ = ON_CLICK.set(Box::new(on_click));
}

fn bundled() -> bool {
    BUNDLED.get().copied().unwrap_or(false)
}

/// Whether Windows shows Pitwall's toasts, asked of it now: `allowed`, or `off` (for Pitwall, for
/// every app, or by a policy). A dev binary's are PowerShell's, and so is their switch: `borrowed`.
/// `unknown` when Windows doesn't say, as of an app it doesn't know yet (no shortcut opened).
/// Do Not Disturb isn't told apart: the toasts then go to the notification centre.
pub fn access() -> &'static str {
    if !bundled() {
        return "borrowed";
    }
    let setting = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP_ID)).and_then(|notifier| notifier.Setting());
    match setting {
        Ok(NotificationSetting::Enabled) => "allowed",
        Ok(
            NotificationSetting::DisabledForApplication
            | NotificationSetting::DisabledForUser
            | NotificationSetting::DisabledByGroupPolicy
            | NotificationSetting::DisabledByManifest,
        ) => "off",
        _ => "unknown",
    }
}

/// Nothing to ask for before a toast.
pub fn ask() -> bool {
    true
}

/// Windows' Settings › System › Notifications, where every app's switch is.
pub fn settings_url(_identifier: &str) -> Option<String> {
    Some("ms-settings:notifications".into())
}

/// A notification about `path`, with `image` (a PNG) as the toast's logo.
pub fn post(path: String, title: String, body: String, image: Option<&Path>) {
    let sender = if bundled() { APP_ID } else { Toast::POWERSHELL_APP_ID };
    let image = image.map(Path::to_path_buf);

    // Showing goes through WinRT, off the thread that asked.
    thread::spawn(move || {
        let mut toast = Toast::new(sender).title(&title).text1(&body).sound(None);
        if let Some(image) = image.as_deref() {
            toast = toast.icon(image, IconCrop::Square, "");
        }
        let _ = toast
            .on_activated(move |_action| {
                if let Some(on_click) = ON_CLICK.get() {
                    on_click(path.clone());
                }
                Ok(())
            })
            .show();
    });
}
