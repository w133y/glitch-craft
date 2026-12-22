//! Web addresses shown in "About". They open in the browser only when clicked: the app makes no
//! network requests of its own (see "Privacy" in README.md).

pub struct Links {
    /// The source code.
    pub github: &'static str,
    /// The downloads page (free, with an optional donation).
    pub itch: &'static str,
    /// Donations.
    pub kofi: &'static str,
    /// Where to get FFmpeg.
    pub ffmpeg: &'static str,
}

pub const LINKS: Links = Links {
    github: "https://github.com/w133y/glitch-craft",
    // TODO: the real itch.io page once the project is made there.
    itch: "https://itch.io/",
    kofi: "https://ko-fi.com/w1z4rdd",
    ffmpeg: "https://ffmpeg.org/download.html",
};

/// The translation key of how to install FFmpeg on this system.
pub fn ffmpeg_how_key() -> &'static str {
    if cfg!(target_os = "windows") {
        "ffmpeg-how-windows"
    } else if cfg!(target_os = "macos") {
        "ffmpeg-how-mac"
    } else {
        "ffmpeg-how-linux"
    }
}
