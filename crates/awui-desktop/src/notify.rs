//! Native notifications through argv, never a string evaluated by a shell.
use std::io;

/// A display command for one bounded notification. Unsupported platforms return None.
pub fn command(title: &str, body: &str) -> Option<(String, Vec<String>)> {
    let title: String = title.chars().take(120).collect();
    let body: String = body.chars().take(400).collect();
    #[cfg(target_os = "linux")]
    return Some(("notify-send".to_string(), vec![title, body]));
    #[cfg(target_os = "macos")]
    return Some(("osascript".to_string(), vec![
        "-e".to_string(),
        "on run argv".to_string(),
        "-e".to_string(),
        "display notification (item 2 of argv) with title (item 1 of argv)".to_string(),
        "-e".to_string(),
        "end run".to_string(),
        "--".to_string(),
        title,
        body,
    ]));
    #[allow(unreachable_code)]
    {
        let _ = (title, body);
        None
    }
}

/// Send one notification through the platform's executable. There is no shell to
/// interpret quotation marks, substitutions, or other characters in either string.
pub fn send(title: &str, body: &str) -> io::Result<()> {
    #[cfg(windows)]
    return toast(title, body);
    #[allow(unreachable_code)]
    let Some((program, args)) = command(title, body) else {
        return Err(io::Error::new(io::ErrorKind::Unsupported, "native notifications are not ported to this platform"));
    };
    let status = std::process::Command::new(program).args(args).status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!("notification command exited with {status}")))
    }
}

/// Windows' own notification, through the PowerShell every Windows has. The script is fixed: both texts reach it as
/// variables and go into the notification as text nodes, so nothing in them is read as code or markup.
#[cfg(windows)]
fn toast(title: &str, body: &str) -> io::Result<()> {
    const SCRIPT: &str = "$ErrorActionPreference='Stop';\
        $kind=[Windows.UI.Notifications.ToastTemplateType,Windows.UI.Notifications,ContentType=WindowsRuntime]::ToastText02;\
        $page=[Windows.UI.Notifications.ToastNotificationManager,Windows.UI.Notifications,ContentType=WindowsRuntime]::GetTemplateContent($kind);\
        $text=$page.GetElementsByTagName('text');\
        [void]$text.Item(0).AppendChild($page.CreateTextNode($env:AWUI_TOAST_TITLE));\
        [void]$text.Item(1).AppendChild($page.CreateTextNode($env:AWUI_TOAST_BODY));\
        [Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier($env:AWUI_TOAST_APP).Show([Windows.UI.Notifications.ToastNotification]::new($page))";
    let status = awui_core::process::command("powershell.exe", &[])
        .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
        .env("AWUI_TOAST_TITLE", title.chars().take(120).collect::<String>())
        .env("AWUI_TOAST_BODY", body.chars().take(400).collect::<String>())
        .env("AWUI_TOAST_APP", crate::native::APP_ID)
        .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null())
        .status()?;
    if status.success() { Ok(()) } else { Err(io::Error::other(format!("the notification was refused ({status})"))) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_notifications_are_separate_bounded_arguments() {
        let long = "é".repeat(500);
        let (program, args) = command(&long, "body with \"quotes\" and $HOME").unwrap();
        assert_eq!(program, "notify-send");
        assert_eq!(args.len(), 2);
        assert_eq!(args[0].chars().count(), 120);
        assert_eq!(args[1], "body with \"quotes\" and $HOME");
        let (_, args) = command("title", &long).unwrap();
        assert_eq!(args[1].chars().count(), 400);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_notifications_are_static_applescript_plus_argv() {
        let (program, args) = command("title with \"quotes\"", "body with $HOME").unwrap();
        assert_eq!(program, "osascript");
        assert!(!args.join(" ").contains("quotes"));
        assert_eq!(&args[args.len() - 2..], ["title with \"quotes\"", "body with $HOME"]);
    }
}
