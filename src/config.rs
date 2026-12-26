//! Persistent settings and well-known SnipRust folders.

use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CaptureMode {
    Rect,
    Free,
    Window,
    Full,
    Record,
}

impl CaptureMode {
    pub const ALL: [CaptureMode; 5] = [CaptureMode::Rect, CaptureMode::Free, CaptureMode::Window, CaptureMode::Full, CaptureMode::Record];

    pub fn idx(self) -> usize {
        match self {
            CaptureMode::Rect => 0,
            CaptureMode::Free => 1,
            CaptureMode::Window => 2,
            CaptureMode::Full => 3,
            CaptureMode::Record => 4,
        }
    }
    pub fn from_idx(i: usize) -> CaptureMode {
        Self::ALL.get(i).copied().unwrap_or(CaptureMode::Rect)
    }
    pub fn key(self) -> &'static str {
        match self {
            CaptureMode::Rect => "rect",
            CaptureMode::Free => "free",
            CaptureMode::Window => "window",
            CaptureMode::Full => "full",
            CaptureMode::Record => "record",
        }
    }
    pub fn from_key(s: &str) -> Option<CaptureMode> {
        Self::ALL.into_iter().find(|m| m.key() == s.trim())
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WebcamCorner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl WebcamCorner {
    pub const ALL: [WebcamCorner; 4] = [
        WebcamCorner::TopLeft,
        WebcamCorner::TopRight,
        WebcamCorner::BottomLeft,
        WebcamCorner::BottomRight,
    ];

    pub fn key(self) -> &'static str {
        match self {
            WebcamCorner::TopLeft => "tl",
            WebcamCorner::TopRight => "tr",
            WebcamCorner::BottomLeft => "bl",
            WebcamCorner::BottomRight => "br",
        }
    }

    pub fn from_key(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.key() == s.trim())
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WebcamSize {
    Small,
    Medium,
    Large,
}

impl WebcamSize {
    pub const ALL: [WebcamSize; 3] = [WebcamSize::Small, WebcamSize::Medium, WebcamSize::Large];

    pub fn key(self) -> &'static str {
        match self {
            WebcamSize::Small => "small",
            WebcamSize::Medium => "medium",
            WebcamSize::Large => "large",
        }
    }

    pub fn from_key(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|sz| sz.key() == s.trim())
    }

    pub fn label(self) -> &'static str {
        match self {
            WebcamSize::Small => "Small",
            WebcamSize::Medium => "Medium",
            WebcamSize::Large => "Large",
        }
    }

    /// Width of the webcam bubble as a fraction of the recorded frame's
    /// shorter side.
    pub fn frame_fraction(self) -> f32 {
        match self {
            WebcamSize::Small => 0.25,
            WebcamSize::Medium => 0.35,
            WebcamSize::Large => 0.46,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Settings {
    pub delay: u32,
    pub mic: bool,
    pub system_audio: bool,
    pub webcam: bool,
    /// Corner of the recording where the webcam bubble is placed.
    pub webcam_corner: WebcamCorner,
    pub webcam_size: WebcamSize,
    pub open_editor: bool,
    pub copy_after: bool,
    pub save_after: bool,
    pub last_mode: CaptureMode,
    pub fps: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            delay: 3,
            mic: true,
            system_audio: true,
            webcam: false,
            webcam_corner: WebcamCorner::BottomLeft,
            webcam_size: WebcamSize::Medium,
            open_editor: true,
            copy_after: true,
            save_after: false,
            last_mode: CaptureMode::Rect,
            fps: 30,
        }
    }
}

impl Settings {
    pub fn load(path: &Path) -> Self {
        let mut s = Self::default();
        let Ok(text) = std::fs::read_to_string(path) else { return s };
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            let k = k.trim();
            let v = v.trim();
            let b = |v: &str| v == "1" || v.eq_ignore_ascii_case("true");
            match k {
                "delay" => s.delay = v.parse().unwrap_or(s.delay),
                "mic" => s.mic = b(v),
                "system_audio" => s.system_audio = b(v),
                "webcam" => s.webcam = b(v),
                "webcam_pos" => {
                    if let Some(c) = WebcamCorner::from_key(v) {
                        s.webcam_corner = c;
                    }
                }
                "webcam_size" => {
                    if let Some(sz) = WebcamSize::from_key(v) {
                        s.webcam_size = sz;
                    }
                }
                "open_editor" => s.open_editor = b(v),
                "copy_after" => s.copy_after = b(v),
                "save_after" => s.save_after = b(v),
                "last_mode" => {
                    if let Some(m) = CaptureMode::from_key(v) {
                        s.last_mode = m;
                    }
                }
                "fps" => s.fps = v.parse().unwrap_or(s.fps).clamp(10, 60),
                _ => {}
            }
        }
        s
    }

    pub fn save(&self, path: &Path) {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let text = format!(
            "delay={}\nmic={}\nsystem_audio={}\nwebcam={}\nwebcam_pos={}\nwebcam_size={}\nopen_editor={}\ncopy_after={}\nsave_after={}\nlast_mode={}\nfps={}\n",
            self.delay,
            self.mic as u8,
            self.system_audio as u8,
            self.webcam as u8,
            self.webcam_corner.key(),
            self.webcam_size.key(),
            self.open_editor as u8,
            self.copy_after as u8,
            self.save_after as u8,
            self.last_mode.key(),
            self.fps
        );
        let _ = std::fs::write(path, text);
    }
}

#[derive(Clone, Debug)]
pub struct Paths {
    /// Pictures\SnipRust — saved screenshots.
    pub snips: PathBuf,
    /// Videos\SnipRust — recorded videos.
    pub recordings: PathBuf,
    /// %APPDATA%\SnipRust — settings and caches.
    pub config: PathBuf,
}

impl Paths {
    pub fn resolve() -> Self {
        let pictures = crate::platform::known_folder_pictures()
            .unwrap_or_else(|| PathBuf::from(std::env::var("USERPROFILE").unwrap_or_else(|_| "C:\\".into())).join("Pictures"));
        let videos = crate::platform::known_folder_videos()
            .unwrap_or_else(|| PathBuf::from(std::env::var("USERPROFILE").unwrap_or_else(|_| "C:\\".into())).join("Videos"));
        let config = std::env::var("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|_| std::env::temp_dir())
            .join("SnipRust");
        let p = Self {
            snips: pictures.join("SnipRust"),
            recordings: videos.join("SnipRust"),
            config,
        };
        let _ = std::fs::create_dir_all(&p.snips);
        let _ = std::fs::create_dir_all(&p.recordings);
        let _ = std::fs::create_dir_all(&p.config);
        p
    }

    pub fn settings_file(&self) -> PathBuf {
        self.config.join("settings.ini")
    }
    pub fn recordings_index(&self) -> PathBuf {
        self.config.join("recordings.ini")
    }
}

/// Friendly label for a timestamp: "Today, 18:04", "Yesterday, 11:12", "23 Dec, 09:30".
pub fn friendly_time(t: chrono::DateTime<chrono::Local>) -> String {
    let now = chrono::Local::now();
    let today = now.date_naive();
    let d = t.date_naive();
    if d == today {
        format!("Today, {}", t.format("%H:%M"))
    } else if today.signed_duration_since(d).num_days() == 1 {
        format!("Yesterday, {}", t.format("%H:%M"))
    } else if d.format("%Y").to_string() == today.format("%Y").to_string() {
        format!("{}, {}", t.format("%-d %b"), t.format("%H:%M"))
    } else {
        format!("{}, {}", t.format("%-d %b %Y"), t.format("%H:%M"))
    }
}

/// Timestamp file name stem used for snips: `Snip_2026-12-24_18-04-05`.
pub fn new_snip_stem(now: chrono::DateTime<chrono::Local>) -> String {
    format!("Snip_{}", now.format("%Y-%m-%d_%H-%M-%S"))
}
pub fn new_recording_stem(now: chrono::DateTime<chrono::Local>) -> String {
    format!("Recording_{}", now.format("%Y-%m-%d_%H-%M-%S"))
}

/// Ensure `dir/stem.ext` is unique by appending `_2`, `_3`, ...
pub fn unique_path(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let candidate = dir.join(format!("{stem}.{ext}"));
    if !candidate.exists() {
        return candidate;
    }
    for i in 2..10_000 {
        let c = dir.join(format!("{stem}_{i}.{ext}"));
        if !c.exists() {
            return c;
        }
    }
    dir.join(format!("{stem}_{}.{ext}", std::process::id()))
}

pub fn human_size(bytes: u64) -> String {
    if bytes >= 1024 * 1024 * 1024 {
        format!("{:.1} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    } else if bytes >= 1024 * 1024 {
        format!("{:.0} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.0} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_webcam_placement() {
        let path = std::env::temp_dir().join(format!("sniprust-settings-test-{}.ini", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut s = Settings::default();
        assert!(!s.webcam);
        assert_eq!(s.webcam_corner, WebcamCorner::BottomLeft);
        assert_eq!(s.webcam_size, WebcamSize::Medium);
        s.webcam = true;
        s.webcam_corner = WebcamCorner::TopRight;
        s.webcam_size = WebcamSize::Large;
        s.save(&path);
        let loaded = Settings::load(&path);
        assert!(loaded.webcam);
        assert_eq!(loaded.webcam_corner, WebcamCorner::TopRight);
        assert_eq!(loaded.webcam_size, WebcamSize::Large);
        let _ = std::fs::remove_file(&path);

        // Unknown keys fall back to the default placement.
        let bad = std::env::temp_dir().join(format!("sniprust-settings-bad-{}.ini", std::process::id()));
        std::fs::write(&bad, "webcam=1\nwebcam_pos=middle\nwebcam_size=huge\n").unwrap();
        let loaded = Settings::load(&bad);
        assert!(loaded.webcam);
        assert_eq!(loaded.webcam_corner, WebcamCorner::BottomLeft);
        assert_eq!(loaded.webcam_size, WebcamSize::Medium);
        let _ = std::fs::remove_file(&bad);
    }
}
