use crate::parser::parse_lrc;
use crate::types::{AppConfig, DesktopBackdropMode, LyricDocument, LyricSourceKind};
#[cfg(test)]
use crate::types::PerfMode;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::SystemTime;

static CACHE_SAVE_COUNT: AtomicUsize = AtomicUsize::new(0);
static PRUNE_IN_FLIGHT: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CachedTrackSelection {
    pub cache_schema: u32,
    pub source: Option<LyricSourceKind>,
    pub candidate_id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub user_offset_ms: i64,
    pub has_lyric: bool,
    pub manual_override: bool,
    pub cached_doc: Option<LyricDocument>,
}

pub fn app_data_dir() -> PathBuf {
    if let Ok(appdata) = std::env::var("APPDATA") {
        PathBuf::from(appdata).join("JRiver.Lyrics")
    } else if let Ok(local) = std::env::var("LOCALAPPDATA") {
        PathBuf::from(local).join("JRiver.Lyrics")
    } else {
        PathBuf::from(".").join("JRiver.Lyrics")
    }
}

pub fn config_path() -> PathBuf {
    app_data_dir().join("config.json")
}

pub fn cache_dir() -> PathBuf {
    app_data_dir().join("cache")
}

fn atomic_write_bytes(path: &Path, data: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let tmp_name = format!(
        "{}.tmp.{}",
        path.file_name().and_then(|s| s.to_str()).unwrap_or("file"),
        std::process::id()
    );
    let tmp_path = path.with_file_name(tmp_name);
    fs::write(&tmp_path, data)?;
    if let Err(e) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(e);
    }
    Ok(())
}

fn query_system_dpi_scale() -> f32 {
    use windows::Win32::Graphics::Gdi::{GetDC, GetDeviceCaps, ReleaseDC, LOGPIXELSY};
    unsafe {
        let dc = GetDC(None);
        let dpi = if !dc.is_invalid() {
            let d = GetDeviceCaps(Some(dc), LOGPIXELSY);
            let _ = ReleaseDC(None, dc);
            d
        } else {
            96
        };
        (dpi.max(96) as f32) / 96.0
    }
}

pub fn load_config() -> AppConfig {
    let path = config_path();
    if let Ok(txt) = fs::read_to_string(&path) {
        if let Ok(mut cfg) = serde_json::from_str::<AppConfig>(&txt) {
            // Migrate legacy (-1, -1) sentinel into None so genuine negative multi-monitor coords stay valid
            if cfg.desktop_x == Some(-1) && cfg.desktop_y == Some(-1) {
                cfg.desktop_x = None;
                cfg.desktop_y = None;
            }
            if cfg.config_version < 2 {
                let scale = query_system_dpi_scale();
                if scale > 1.01 {
                    cfg.desktop_width = ((cfg.desktop_width as f32) / scale).round() as i32;
                }
                cfg.desktop_width = cfg.desktop_width.clamp(460, 1400);
                cfg.config_version = 2;
                save_config(&cfg);
            }
            if cfg.config_version < 3 {
                cfg.enable_karaoke = true;
                cfg.auto_t2s = true;
                cfg.config_version = 3;
                save_config(&cfg);
            }
            if cfg.config_version < 4 {
                cfg.desktop_backdrop_mode = if cfg.desktop_backdrop {
                    DesktopBackdropMode::Always
                } else {
                    DesktopBackdropMode::HoverOnly
                };
                cfg.prefer_karaoke = true;
                cfg.export_word_tags = true;
                cfg.config_version = 4;
                save_config(&cfg);
            }
            return cfg;
        }
    }
    AppConfig::default()
}

pub fn save_config(cfg: &AppConfig) {
    let path = config_path();
    let mut stored = cfg.clone();
    stored.config_version = 4;
    if let Ok(json) = serde_json::to_string_pretty(&stored) {
        let _ = atomic_write_bytes(&path, json.as_bytes());
    }
}

fn sanitize_cache_key(key: &str) -> String {
    let mut out = String::with_capacity(key.len());
    let mut hash: u64 = 14695981039346656037;
    for b in key.as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(1099511628211);
    }
    for ch in key.chars().take(48) {
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    format!("{}_{:016x}", out, hash)
}

pub fn load_cached_meta(track_key: &str) -> Option<CachedTrackSelection> {
    let slug = sanitize_cache_key(track_key);
    let meta_path = cache_dir().join(format!("{}.json", slug));
    let meta_txt = fs::read_to_string(&meta_path).ok()?;
    serde_json::from_str::<CachedTrackSelection>(&meta_txt).ok()
}

pub fn load_cached_track(track_key: &str) -> Option<(CachedTrackSelection, Option<LyricDocument>)> {
    let meta = load_cached_meta(track_key)?;
    if !meta.has_lyric {
        return Some((meta, None));
    }

    if let Some(ref doc) = meta.cached_doc {
        return Some((meta.clone(), Some(doc.clone())));
    }

    // Legacy fallback: `.lrc` file beside `.json`
    let slug = sanitize_cache_key(track_key);
    let lrc_path = cache_dir().join(format!("{}.lrc", slug));
    let lrc_txt = fs::read_to_string(&lrc_path).ok()?;
    let source = meta.source.clone().unwrap_or(LyricSourceKind::LocalSidecar);
    let mut doc = parse_lrc(&lrc_txt, source);
    if !meta.title.is_empty() && doc.title.is_empty() {
        doc.title = meta.title.clone();
    }
    if !meta.artist.is_empty() && doc.artist.is_empty() {
        doc.artist = meta.artist.clone();
    }
    Some((meta, Some(doc)))
}

pub fn save_cached_track(
    track_key: &str,
    meta: &CachedTrackSelection,
    doc_opt: Option<&LyricDocument>,
    max_entries: usize,
) {
    let dir = cache_dir();
    let _ = fs::create_dir_all(&dir);
    let slug = sanitize_cache_key(track_key);
    let meta_path = dir.join(format!("{}.json", slug));

    let mut stored = meta.clone();
    if let Some(d) = doc_opt {
        stored.cached_doc = Some(d.clone());
    }
    if let Ok(json) = serde_json::to_string(&stored) {
        let _ = atomic_write_bytes(&meta_path, json.as_bytes());
    }

    if max_entries > 0 {
        let count = CACHE_SAVE_COUNT.fetch_add(1, Ordering::Relaxed) + 1;
        if count % 32 == 0
            && PRUNE_IN_FLIGHT
                .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
                .is_ok()
        {
            std::thread::spawn(move || {
                struct PruneGuard;
                impl Drop for PruneGuard {
                    fn drop(&mut self) {
                        PRUNE_IN_FLIGHT.store(false, Ordering::Release);
                    }
                }
                let _guard = PruneGuard;
                prune_cache_dir(&dir, max_entries);
            });
        }
    }
}

/// Persist user offset only in JSON metadata (without re-parsing or re-writing LRC payloads).
pub fn save_user_offset(track_key: &str, user_offset_ms: i64) {
    let slug = sanitize_cache_key(track_key);
    let meta_path = cache_dir().join(format!("{}.json", slug));
    let mut meta = load_cached_meta(track_key).unwrap_or_default();
    meta.user_offset_ms = user_offset_ms;
    if let Ok(json) = serde_json::to_string(&meta) {
        let _ = atomic_write_bytes(&meta_path, json.as_bytes());
    }
}

fn prune_cache_dir(dir: &Path, max_entries: usize) {
    let Ok(rd) = fs::read_dir(dir) else { return; };
    let mut json_files: Vec<(SystemTime, PathBuf)> = Vec::new();
    for entry in rd.flatten() {
        let p = entry.path();
        if p.extension().and_then(|e| e.to_str()) == Some("json") {
            let mtime = entry
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            json_files.push((mtime, p));
        }
    }
    let threshold = max_entries.saturating_add(100);
    if json_files.len() <= threshold {
        return;
    }
    json_files.sort_by_key(|(t, _)| *t);
    let target_len = max_entries.saturating_sub(50);
    let to_remove = json_files.len().saturating_sub(target_len);
    for (_, jp) in json_files.into_iter().take(to_remove) {
        let legacy_lrc = jp.with_extension("lrc");
        let _ = fs::remove_file(&jp);
        if legacy_lrc.exists() {
            let _ = fs::remove_file(&legacy_lrc);
        }
    }
}

/// Save sidecar `.lrc` next to the audio file (`song.flac` -> `song.lrc`).
pub fn save_sidecar_lrc(audio_path: &str, raw_lrc: &str) -> Result<PathBuf, String> {
    if audio_path.trim().is_empty() {
        return Err("音频文件路径为空".to_string());
    }
    let p = Path::new(audio_path);
    if !p.exists() {
        return Err(format!("找不到音频文件: {}", audio_path));
    }
    let lrc_path = p.with_extension("lrc");
    atomic_write_bytes(&lrc_path, raw_lrc.as_bytes())
        .map_err(|e| format!("写入 LRC 失败: {}", e))?;
    Ok(lrc_path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_legacy_config_defaults_to_version_zero_before_migration() {
        let legacy_json = r#"{"desktop_width": 1320, "desktop_x": -1, "desktop_y": -1}"#;
        let cfg: AppConfig = serde_json::from_str(legacy_json).unwrap();
        assert_eq!(cfg.config_version, 0);
        assert_eq!(cfg.desktop_width, 1320);

        let fresh = AppConfig::default();
        assert_eq!(fresh.config_version, 4);
        assert_eq!(fresh.desktop_width, 880);
        assert_eq!(fresh.desktop_font_size, 32.0);
        assert_eq!(fresh.perf_mode, PerfMode::Eco);
        assert_eq!(fresh.desktop_backdrop_mode, DesktopBackdropMode::HoverOnly);
        assert!(fresh.prefer_karaoke);
        assert!(fresh.export_word_tags);
        assert!(fresh.plugin_enabled);
        assert!(!fresh.smtc_only);
    }

    #[test]
    fn test_v3_config_deserializes_with_safe_v4_defaults() {
        let v3_json = r#"{
            "config_version": 3,
            "desktop_backdrop": true,
            "desktop_font_size": 30.0,
            "auto_t2s": false
        }"#;
        let cfg: AppConfig = serde_json::from_str(v3_json).unwrap();
        assert_eq!(cfg.config_version, 3);
        assert!(cfg.desktop_backdrop);
        assert_eq!(cfg.perf_mode, PerfMode::Eco);
        assert!(cfg.prefer_karaoke);
        assert!(cfg.export_word_tags);
        assert!(cfg.plugin_enabled);
        assert!(!cfg.smtc_only);
        assert_eq!(cfg.desktop_backdrop_mode, DesktopBackdropMode::HoverOnly);
        assert!(!cfg.auto_t2s);
    }

    #[test]
    fn test_plugin_enabled_deserializes_false_when_explicitly_set() {
        let json = r#"{"plugin_enabled": false, "smtc_only": true}"#;
        let cfg: AppConfig = serde_json::from_str(json).unwrap();
        assert!(!cfg.plugin_enabled);
        assert!(cfg.smtc_only);
    }
}
