use eframe::egui::{Context, os::OperatingSystem};
use std::borrow::Cow;

pub fn display_shortcut<'a>(ctx: &Context, portable: &'a str) -> Cow<'a, str> {
    format_shortcut(ctx.os(), portable)
}

fn format_shortcut(os: OperatingSystem, portable: &str) -> Cow<'_, str> {
    match portable.strip_prefix("Ctrl/Cmd+") {
        Some(keys) => {
            let command = if os.is_mac() { "Cmd" } else { "Ctrl" };
            Cow::Owned(format!("{command}+{keys}"))
        }
        None => Cow::Borrowed(portable),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_modifier_uses_the_host_platform() {
        assert_eq!(
            format_shortcut(OperatingSystem::Mac, "Ctrl/Cmd+Shift+Z"),
            "Cmd+Shift+Z"
        );
        assert_eq!(
            format_shortcut(OperatingSystem::Windows, "Ctrl/Cmd+Enter"),
            "Ctrl+Enter"
        );
        assert_eq!(format_shortcut(OperatingSystem::Nix, "Space"), "Space");
    }
}
