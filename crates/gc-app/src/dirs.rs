//! Where the app keeps its files on each system.
//!
//! | | settings, palettes, autosave | caches, crash log |
//! |---|---|---|
//! | Windows | `%APPDATA%\GlitchCraft` | `%LOCALAPPDATA%\GlitchCraft` |
//! | macOS | `~/Library/Application Support/GlitchCraft` | `~/Library/Caches/GlitchCraft` |
//! | Linux, BSD | `$XDG_CONFIG_HOME/glitch-craft` (`~/.config/…`) | `$XDG_CACHE_HOME/glitch-craft` (`~/.cache/…`) |
use std::ffi::OsString;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Os {
    Windows,
    Mac,
    Unix,
}

const OS: Os = if cfg!(windows) {
    Os::Windows
} else if cfg!(target_os = "macos") {
    Os::Mac
} else {
    Os::Unix
};

/// An absolute path from an environment variable (XDG ignores relative ones). Checked by
/// its text, so the rules of every system can be tested on any of them.
fn abs(env: &impl Fn(&str) -> Option<OsString>, var: &str) -> Option<PathBuf> {
    let v = env(var)?;
    let s = v.to_string_lossy();
    let drive = s.get(1..3).is_some_and(|d| d == ":/" || d == ":\\");
    (s.starts_with('/') || s.starts_with('\\') || drive).then(|| PathBuf::from(v))
}

fn config_in(os: Os, env: &impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    match os {
        Os::Windows => abs(env, "APPDATA").map(|d| d.join("GlitchCraft")),
        Os::Mac => abs(env, "HOME").map(|h| h.join("Library/Application Support/GlitchCraft")),
        Os::Unix => abs(env, "XDG_CONFIG_HOME")
            .or_else(|| abs(env, "HOME").map(|h| h.join(".config")))
            .map(|d| d.join("glitch-craft")),
    }
}

fn cache_in(os: Os, env: &impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    match os {
        Os::Windows => abs(env, "LOCALAPPDATA").map(|d| d.join("GlitchCraft")),
        Os::Mac => abs(env, "HOME").map(|h| h.join("Library/Caches/GlitchCraft")),
        Os::Unix => abs(env, "XDG_CACHE_HOME")
            .or_else(|| abs(env, "HOME").map(|h| h.join(".cache")))
            .map(|d| d.join("glitch-craft")),
    }
}

/// Settings, palettes, presets, recent files and autosave.
pub fn config() -> Option<PathBuf> {
    config_in(OS, &|v| std::env::var_os(v))
}

/// Caches that can be deleted at any time (video frames) and the crash log.
pub fn cache() -> Option<PathBuf> {
    cache_in(OS, &|v| std::env::var_os(v))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<OsString> {
        move |k| pairs.iter().find(|p| p.0 == k).map(|p| p.1.into())
    }

    #[test]
    fn each_system_keeps_files_in_its_usual_place() {
        let win = env(&[
            ("APPDATA", "C:/U/a/Roaming"),
            ("LOCALAPPDATA", "C:/U/a/Local"),
        ]);
        assert_eq!(
            config_in(Os::Windows, &win),
            Some(PathBuf::from("C:/U/a/Roaming/GlitchCraft"))
        );
        assert_eq!(
            cache_in(Os::Windows, &win),
            Some(PathBuf::from("C:/U/a/Local/GlitchCraft"))
        );
        let mac = env(&[("HOME", "/Users/a")]);
        assert_eq!(
            config_in(Os::Mac, &mac),
            Some(PathBuf::from(
                "/Users/a/Library/Application Support/GlitchCraft"
            ))
        );
        assert_eq!(
            cache_in(Os::Mac, &mac),
            Some(PathBuf::from("/Users/a/Library/Caches/GlitchCraft"))
        );
        // Linux: ~/.config and ~/.cache unless XDG says otherwise; a relative XDG path is ignored.
        let plain = env(&[("HOME", "/home/a")]);
        assert_eq!(
            config_in(Os::Unix, &plain),
            Some(PathBuf::from("/home/a/.config/glitch-craft"))
        );
        assert_eq!(
            cache_in(Os::Unix, &plain),
            Some(PathBuf::from("/home/a/.cache/glitch-craft"))
        );
        let xdg = env(&[
            ("HOME", "/home/a"),
            ("XDG_CONFIG_HOME", "/cfg"),
            ("XDG_CACHE_HOME", "rel/cache"),
        ]);
        assert_eq!(
            config_in(Os::Unix, &xdg),
            Some(PathBuf::from("/cfg/glitch-craft"))
        );
        assert_eq!(
            cache_in(Os::Unix, &xdg),
            Some(PathBuf::from("/home/a/.cache/glitch-craft"))
        );
        assert_eq!(config_in(Os::Unix, &env(&[])), None);
    }
}
