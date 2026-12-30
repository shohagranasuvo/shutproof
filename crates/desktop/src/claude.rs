//! Counts open Claude Code sessions.

use std::time::{Duration, Instant};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

const REFRESH: Duration = Duration::from_secs(5);

pub struct Sessions {
    /// `None` when the system does not let us list programs; then we report zero.
    system: Option<System>,
    checked: Option<Instant>,
    count: u32,
}

impl Default for Sessions {
    fn default() -> Self {
        Self { system: System::new().ok(), checked: None, count: 0 }
    }
}

/// The Claude desktop app has the same program name on Windows, but lives elsewhere.
fn is_claude_code(name: &str, path: &str) -> bool {
    let desktop_app = ["AnthropicClaude", "WindowsApps", "Claude.app"].iter().any(|p| path.contains(p));
    matches!(name, "claude" | "claude.exe") && !desktop_app
}

impl Sessions {
    pub fn count(&mut self) -> u32 {
        let Some(system) = &mut self.system else { return 0 };
        if self.checked.is_none_or(|t| t.elapsed() >= REFRESH) {
            self.checked = Some(Instant::now());
            let what = ProcessRefreshKind::nothing().with_exe(UpdateKind::OnlyIfNotSet);
            system.refresh_processes_specifics(ProcessesToUpdate::All, true, what);
            self.count = system
                .processes()
                .values()
                .filter(|p| p.thread_kind().is_none())
                .filter(|p| {
                    let path = p.exe().map(|e| e.to_string_lossy()).unwrap_or_default();
                    is_claude_code(&p.name().to_string_lossy(), &path)
                })
                .count() as u32;
        }
        self.count
    }
}

#[cfg(test)]
mod tests {
    use super::is_claude_code;

    #[test]
    fn tells_claude_code_from_the_desktop_app() {
        assert!(is_claude_code("claude", "/Users/me/.local/bin/claude"));
        assert!(is_claude_code("claude.exe", r"C:\Users\me\.local\bin\claude.exe"));
        assert!(!is_claude_code("claude.exe", r"C:\Users\me\AppData\Local\AnthropicClaude\app-1\claude.exe"));
        assert!(!is_claude_code("claude.exe", r"C:\Program Files\WindowsApps\Claude_1\app\claude.exe"));
        assert!(!is_claude_code("Claude", "/Applications/Claude.app/Contents/MacOS/Claude"));
        assert!(!is_claude_code("claudette", "/usr/bin/claudette"));
    }
}
