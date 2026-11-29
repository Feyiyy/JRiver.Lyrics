use serde::{Deserialize, Serialize};
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlaybackState {
    Stopped = 0,
    Paused = 1,
    Playing = 2,
    Waiting = 3,
}

impl PlaybackState {
    pub fn from_i32(v: i32) -> Self {
        match v {
            1 => PlaybackState::Paused,
            2 => PlaybackState::Playing,
            3 => PlaybackState::Waiting,
            _ => PlaybackState::Stopped,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TrackMeta {
    pub file_key: i32,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub file_path: String,
    pub cover_path: String,
    pub embedded_lyrics: String,
    pub duration_ms: i64,
    pub position_ms: i64,
    pub state: i32,
    pub sample_rate: i32,
    pub bit_depth: i32,
    pub bitrate: i32,
    pub file_type: String,
    pub genre: String,
    pub track_number: u32,
    pub album_track_count: u32,
}

impl TrackMeta {
    pub fn identity_key(&self) -> String {
        if self.file_key > 0 {
            format!("key:{}", self.file_key)
        } else if !self.file_path.is_empty() {
            format!("path:{}", self.file_path.to_lowercase())
        } else {
            format!(
                "meta:{}|{}",
                self.artist.trim().to_lowercase(),
                self.title.trim().to_lowercase()
            )
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WordSpan {
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LyricLine {
    pub time_ms: i64,
    pub end_ms: i64,
    pub text: String,
    pub translation: Option<String>,
    #[serde(default)]
    pub romanization: Option<String>,
    pub words: Vec<WordSpan>,
    #[serde(default)]
    pub is_bg: bool,
    #[serde(default)]
    pub is_duet: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum LyricSourceKind {
    None,
    LocalSidecar,
    EmbeddedTag,
    AmllDb,
    Netease,
    QQMusic,
    Kugou,
    Lrclib,
    Ttml,
    PlainText,
}

impl LyricSourceKind {
    pub fn badge(&self) -> &'static str {
        match self {
            LyricSourceKind::None => "无歌词",
            LyricSourceKind::LocalSidecar => "本地歌词",
            LyricSourceKind::EmbeddedTag => "内嵌标签",
            LyricSourceKind::AmllDb => "AMLL库",
            LyricSourceKind::Netease => "网易云",
            LyricSourceKind::QQMusic => "QQ音乐",
            LyricSourceKind::Kugou => "酷狗",
            LyricSourceKind::Lrclib => "LRCLIB",
            LyricSourceKind::Ttml => "TTML逐字",
            LyricSourceKind::PlainText => "纯文本",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LyricDocument {
    pub source: LyricSourceKind,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub raw_lrc: String,
    pub lines: Vec<LyricLine>,
    pub is_synced: bool,
    pub has_karaoke: bool,
    #[serde(default)]
    pub is_instrumental: bool,
    pub file_offset_ms: i64,
}

impl Default for LyricDocument {
    fn default() -> Self {
        Self {
            source: LyricSourceKind::None,
            title: String::new(),
            artist: String::new(),
            album: String::new(),
            raw_lrc: String::new(),
            lines: Vec::new(),
            is_synced: false,
            has_karaoke: false,
            is_instrumental: false,
            file_offset_ms: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LyricCandidate {
    pub id: String,
    pub source: LyricSourceKind,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: i64,
    pub score: i32,
    pub has_translation: bool,
    #[serde(default)]
    pub has_romanization: bool,
    pub has_karaoke: bool,
    pub raw_lrc: String,
    pub doc: LyricDocument,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SecondaryTextMode {
    TransFirst,
    TransOnly,
    RomaOnly,
    Both,
    Hidden,
}

impl SecondaryTextMode {
    pub fn next(self) -> Self {
        match self {
            Self::TransFirst => Self::TransOnly,
            Self::TransOnly => Self::RomaOnly,
            Self::RomaOnly => Self::Both,
            Self::Both => Self::Hidden,
            Self::Hidden => Self::TransFirst,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::TransFirst => "智能译文",
            Self::TransOnly => "中文",
            Self::RomaOnly => "音译",
            Self::Both => "双译文",
            Self::Hidden => "无译文",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DesktopLayoutMode {
    Staggered,
    Centered,
    SingleLine,
}

impl DesktopLayoutMode {
    pub fn next(self) -> Self {
        match self {
            Self::Staggered => Self::Centered,
            Self::Centered => Self::SingleLine,
            Self::SingleLine => Self::Staggered,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Staggered => "双行交替",
            Self::Centered => "居中双行",
            Self::SingleLine => "精简单行",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PerfMode {
    #[default]
    Eco,
    Balanced,
    Ultra,
}

impl PerfMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Eco => "省电流畅",
            Self::Balanced => "均衡",
            Self::Ultra => "极致",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum DesktopBackdropMode {
    Off,
    #[default]
    HoverOnly,
    Always,
}

impl DesktopBackdropMode {
    pub fn next(self) -> Self {
        match self {
            Self::Off => Self::HoverOnly,
            Self::HoverOnly => Self::Always,
            Self::Always => Self::Off,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "纯透",
            Self::HoverOnly => "悬停显示",
            Self::Always => "常驻磨砂",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AccentPreset {
    FollowCover,
    IceCyan,
    Emerald,
    Amber,
    Rose,
    PureWhite,
}

impl AccentPreset {
    pub fn next(self) -> Self {
        match self {
            Self::FollowCover => Self::IceCyan,
            Self::IceCyan => Self::Emerald,
            Self::Emerald => Self::Amber,
            Self::Amber => Self::Rose,
            Self::Rose => Self::PureWhite,
            Self::PureWhite => Self::FollowCover,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::FollowCover => "随封面",
            Self::IceCyan => "冰川青",
            Self::Emerald => "晴空蓝",
            Self::Amber => "琥珀金",
            Self::Rose => "樱花粉",
            Self::PureWhite => "纯白",
        }
    }

    pub fn fixed_rgb(self) -> Option<u32> {
        match self {
            Self::FollowCover => None,
            Self::IceCyan => Some(0x5CE1E6),
            Self::Emerald => Some(0x60A5FA),
            Self::Amber => Some(0xFBBF24),
            Self::Rose => Some(0xFB7185),
            Self::PureWhite => Some(0xFFFFFF),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThemeColors {
    pub bg_rgb: u32,
    pub fg_rgb: u32,
    pub accent_rgb: u32,
}

impl Default for ThemeColors {
    fn default() -> Self {
        Self {
            bg_rgb: 0x181A20,
            fg_rgb: 0xECEFF4,
            accent_rgb: 0x4FC3F7,
        }
    }
}

fn legacy_config_version() -> u32 {
    0
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    #[serde(default = "legacy_config_version")]
    pub config_version: u32,
    pub desktop_enabled: bool,
    pub desktop_locked: bool,
    pub desktop_x: Option<i32>,
    pub desktop_y: Option<i32>,
    pub desktop_width: i32,
    pub desktop_height: i32,
    pub desktop_font_size: f32,
    pub desktop_dual_line: bool,
    pub desktop_layout: DesktopLayoutMode,
    pub desktop_backdrop: bool,
    #[serde(default)]
    pub desktop_backdrop_mode: DesktopBackdropMode,
    pub desktop_accent_rgb: u32,
    pub panel_font_size: f32,
    pub show_translation: bool,
    pub secondary_mode: SecondaryTextMode,
    pub enable_karaoke: bool,
    #[serde(default = "default_true")]
    pub prefer_karaoke: bool,
    #[serde(default = "default_true")]
    pub export_word_tags: bool,
    #[serde(default)]
    pub perf_mode: PerfMode,
    #[serde(default = "default_true")]
    pub auto_t2s: bool,
    #[serde(default = "default_true")]
    pub smtc_enabled: bool,
    #[serde(default)]
    pub smtc_only: bool,
    #[serde(default = "default_true")]
    pub plugin_enabled: bool,
    pub standalone_topmost: bool,
    pub center_align: bool,
    pub cover_blur_bg: bool,
    pub show_control_bar: bool,
    pub show_interlude_dots: bool,
    pub accent_preset: AccentPreset,
    pub auto_save_lrc: bool,
    pub active_color_rgb: u32,
    pub hotkeys_enabled: bool,
    pub cache_max_entries: usize,
    pub amll_blur: bool,
    pub amll_spring: bool,
    pub amll_scale: bool,
    pub amll_dynamic_bg: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            config_version: 4,
            desktop_enabled: true,
            desktop_locked: false,
            desktop_x: None,
            desktop_y: None,
            desktop_width: 880,
            desktop_height: 118,
            desktop_font_size: 32.0,
            desktop_dual_line: true,
            desktop_layout: DesktopLayoutMode::Staggered,
            desktop_backdrop: false,
            desktop_backdrop_mode: DesktopBackdropMode::HoverOnly,
            desktop_accent_rgb: 0x5CE1E6,
            panel_font_size: 18.0,
            show_translation: true,
            secondary_mode: SecondaryTextMode::TransFirst,
            enable_karaoke: true,
            prefer_karaoke: true,
            export_word_tags: true,
            perf_mode: PerfMode::Eco,
            auto_t2s: true,
            smtc_enabled: true,
            smtc_only: false,
            plugin_enabled: true,
            standalone_topmost: false,
            center_align: true,
            cover_blur_bg: true,
            show_control_bar: true,
            show_interlude_dots: true,
            accent_preset: AccentPreset::FollowCover,
            auto_save_lrc: false,
            active_color_rgb: 0x5CE1E6,
            hotkeys_enabled: true,
            cache_max_entries: 1000,
            amll_blur: true,
            amll_spring: true,
            amll_scale: true,
            amll_dynamic_bg: true,
        }
    }
}

/// High-precision monotonic playback clock avoiding JRiver ~1s host step jitter.
#[derive(Debug, Clone)]
pub struct PlaybackClock {
    pub state: PlaybackState,
    anchor_pos_ms: i64,
    anchor_instant: Instant,
    last_host_pos_ms: i64,
    step_synced: bool,
    lead_streak: u8,
    pub duration_ms: i64,
}

impl Default for PlaybackClock {
    fn default() -> Self {
        Self {
            state: PlaybackState::Stopped,
            anchor_pos_ms: 0,
            anchor_instant: Instant::now(),
            last_host_pos_ms: -1,
            step_synced: false,
            lead_streak: 0,
            duration_ms: 0,
        }
    }
}

impl PlaybackClock {
    pub fn current_ms(&self) -> i64 {
        let raw = match self.state {
            PlaybackState::Playing => {
                let elapsed = self.anchor_instant.elapsed().as_millis() as i64;
                self.anchor_pos_ms.saturating_add(elapsed)
            }
            _ => self.anchor_pos_ms,
        };
        if self.duration_ms > 0 {
            raw.clamp(0, self.duration_ms)
        } else {
            raw.max(0)
        }
    }

    pub fn force_sync(&mut self, state: PlaybackState, pos_ms: i64, duration_ms: i64) {
        self.state = state;
        self.anchor_pos_ms = pos_ms.max(0);
        self.anchor_instant = Instant::now();
        self.last_host_pos_ms = pos_ms.max(0);
        self.step_synced = false;
        self.lead_streak = 0;
        if duration_ms > 0 {
            self.duration_ms = duration_ms;
        }
    }

    /// Calibrate on fresh host step edges or real seeks; converge sustained positive/negative drift.
    pub fn calibrate(&mut self, state: PlaybackState, host_pos_ms: i64, duration_ms: i64) -> bool {
        if duration_ms > 0 {
            self.duration_ms = duration_ms;
        }
        let host_pos = host_pos_ms.max(0);
        let state_changed = self.state != state;

        if state_changed || state != PlaybackState::Playing {
            self.state = state;
            self.anchor_pos_ms = host_pos;
            self.anchor_instant = Instant::now();
            self.last_host_pos_ms = host_pos;
            self.step_synced = false;
            self.lead_streak = 0;
            return true;
        }

        // Ignore frozen/repeated host timestamps between JRiver's ~1s updates.
        if host_pos == self.last_host_pos_ms {
            return false;
        }

        let prev_host = self.last_host_pos_ms;
        self.last_host_pos_ms = host_pos;

        let predicted = self.current_ms();
        let diff = host_pos - predicted;

        // First fresh step edge after track start/resume, backward seek, or >1.2s forward seek: snap cleanly.
        if !self.step_synced || (prev_host >= 0 && host_pos + 200 < prev_host) || diff.abs() > 1200 {
            self.anchor_pos_ms = host_pos;
            self.anchor_instant = Instant::now();
            self.step_synced = true;
            self.lead_streak = 0;
            return true;
        }

        // Gentle forward catch-up if clock genuinely lagged behind JRiver.
        if diff > 150 {
            self.lead_streak = 0;
            let nudged = predicted + (diff / 3);
            self.anchor_pos_ms = nudged;
            self.anchor_instant = Instant::now();
            return true;
        }

        // Converge sustained negative lead (e.g. ASIO init stall / post-seek host lag) without reacting to 1s jitter.
        if diff < -350 {
            self.lead_streak = self.lead_streak.saturating_add(1);
            if self.lead_streak >= 2 {
                let nudged = (predicted + (diff / 2)).max(host_pos);
                self.anchor_pos_ms = nudged;
                self.anchor_instant = Instant::now();
                self.lead_streak = 0;
                return true;
            }
        } else {
            self.lead_streak = 0;
        }

        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn test_clock_ignores_1s_quantized_plateau_and_snaps_on_seek() {
        let mut clk = PlaybackClock::default();
        clk.force_sync(PlaybackState::Playing, 66_530, 250_000);

        // Repeated frozen host pos must not reset anchor backward
        std::thread::sleep(Duration::from_millis(40));
        let before = clk.current_ms();
        assert!(!clk.calibrate(PlaybackState::Playing, 66_530, 250_000));
        assert!(clk.current_ms() >= before);

        // First step edge locks step_synced cleanly
        assert!(clk.calibrate(PlaybackState::Playing, 67_524, 250_000));
        let after_step = clk.current_ms();

        // Simulate clock advancing ~40ms while host sends the same frozen 67524 again
        std::thread::sleep(Duration::from_millis(40));
        let advanced = clk.current_ms();
        assert!(advanced >= after_step + 20);
        assert!(!clk.calibrate(PlaybackState::Playing, 67_524, 250_000));
        assert!(clk.current_ms() >= advanced);

        // Single slightly lagging step does NOT trigger negative pull (must see 2 consecutive steps)
        clk.anchor_pos_ms = 68_500;
        clk.anchor_instant = Instant::now();
        assert!(!clk.calibrate(PlaybackState::Playing, 68_050, 250_000));
        // Second consecutive lagging step (~-500ms lead) gently pulls clock back
        clk.anchor_pos_ms = 69_000;
        clk.anchor_instant = Instant::now();
        assert!(clk.calibrate(PlaybackState::Playing, 68_500, 250_000));
        assert!(clk.current_ms() < 68_900);

        // Real backward seek snaps immediately
        assert!(clk.calibrate(PlaybackState::Playing, 40_000, 250_000));
        assert!(clk.current_ms() < 41_000);
    }
}

/// Pick displayable secondary line(s) according to `SecondaryTextMode` & `show_translation`.
pub fn format_secondary_line(line: &LyricLine, cfg: &AppConfig) -> Option<String> {
    if !cfg.show_translation {
        return None;
    }
    match cfg.secondary_mode {
        SecondaryTextMode::Hidden => None,
        SecondaryTextMode::TransOnly => line.translation.clone(),
        SecondaryTextMode::RomaOnly => line.romanization.clone(),
        SecondaryTextMode::TransFirst => line.translation.clone().or_else(|| line.romanization.clone()),
        SecondaryTextMode::Both => match (&line.translation, &line.romanization) {
            (Some(t), Some(r)) => Some(format!("{}\n{}", r, t)),
            (Some(t), None) => Some(t.clone()),
            (None, Some(r)) => Some(r.clone()),
            (None, None) => None,
        },
    }
}

/// Action IDs posted from Rust windows to C# host via WM_APP + 101.
pub const WM_LYRICS_HOST_ACTION: u32 = 0x8000 + 101;
pub const HOST_ACTION_SEEK_MS: usize = 1;
pub const HOST_ACTION_SAVE_TAG: usize = 2;
pub const HOST_ACTION_PLAY_PAUSE: usize = 3;
pub const HOST_ACTION_PREV: usize = 4;
pub const HOST_ACTION_NEXT: usize = 5;
pub const HOST_ACTION_SYNC_NOW: usize = 6;
pub const HOST_ACTION_UI_DIRTY: usize = 7;
pub const HOST_ACTION_SEARCH_READY: usize = 8;
pub const HOST_ACTION_OPEN_PANEL: usize = 9;
pub const HOST_ACTION_OPEN_SEARCH: usize = 10;
pub const HOST_ACTION_PLAY: usize = 11;
pub const HOST_ACTION_PAUSE: usize = 12;
pub const HOST_ACTION_STOP: usize = 13;
