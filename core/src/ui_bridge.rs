use crate::desktop_wnd::{set_desktop_locked, set_desktop_visible};
use crate::helper_sources::to_simplified_text;
use crate::state::{set_track_and_fetch, trigger_manual_search, SharedCore};
use crate::types::{
    AccentPreset, DesktopBackdropMode, DesktopLayoutMode, LyricLine, PerfMode, SecondaryTextMode,
    TrackMeta, WordSpan, HOST_ACTION_NEXT, HOST_ACTION_PLAY_PAUSE, HOST_ACTION_PREV,
    HOST_ACTION_SEEK_MS,
};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AmllWord {
    start_time: i64,
    end_time: i64,
    word: String,
    roman_word: String,
    obscene: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AmllLine {
    words: Vec<AmllWord>,
    translated_lyric: String,
    roman_lyric: String,
    start_time: i64,
    end_time: i64,
    #[serde(rename = "isBG")]
    is_bg: bool,
    is_duet: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UiConfigDto {
    desktop_enabled: bool,
    desktop_locked: bool,
    desktop_layout: String,
    desktop_layout_mode: String,
    desktop_backdrop: bool,
    desktop_backdrop_mode: String,
    desktop_backdrop_label: String,
    desktop_font_size: f32,
    secondary_mode: String,
    secondary_label: String,
    accent_preset: String,
    accent_label: String,
    accent_hex: String,
    enable_karaoke: bool,
    prefer_karaoke: bool,
    export_word_tags: bool,
    perf_mode: String,
    perf_label: String,
    auto_t2s: bool,
    smtc_enabled: bool,
    smtc_only: bool,
    plugin_enabled: bool,
    standalone_topmost: bool,
    show_control_bar: bool,
    auto_save_lrc: bool,
    panel_font_size: f32,
    amll_blur: bool,
    amll_spring: bool,
    amll_scale: bool,
    amll_dynamic_bg: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UiSnapshotDto {
    #[serde(rename = "type")]
    kind: &'static str,
    title: String,
    artist: String,
    album: String,
    spec: String,
    has_cover: bool,
    cover_version: u64,
    duration_ms: i64,
    pos_ms: i64,
    state: i32,
    doc_version: u64,
    is_synced: bool,
    is_instrumental: bool,
    is_loading: bool,
    source_badge: String,
    status_hint: String,
    offset_ms: i64,
    file_offset_ms: i64,
    lines: Vec<AmllLine>,
    cfg: UiConfigDto,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SearchCandDto {
    id: String,
    source: String,
    source_key: String,
    title: String,
    artist: String,
    album: String,
    duration_ms: i64,
    has_translation: bool,
    has_romanization: bool,
    has_karaoke: bool,
    preview: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SearchResultsDto {
    #[serde(rename = "type")]
    kind: &'static str,
    loading: bool,
    candidates: Vec<SearchCandDto>,
}

fn format_audio_spec(track: &TrackMeta) -> String {
    let mut parts: Vec<String> = Vec::new();
    if !track.file_type.trim().is_empty() {
        parts.push(track.file_type.trim().to_ascii_uppercase());
    }
    if track.bit_depth > 0 && track.sample_rate > 0 {
        let khz = track.sample_rate as f32 / 1000.0;
        let khz_str = if (khz - khz.round()).abs() < 0.05 {
            format!("{}kHz", khz.round() as i32)
        } else {
            format!("{:.1}kHz", khz)
        };
        parts.push(format!("{}bit/{}", track.bit_depth, khz_str));
    } else if track.sample_rate > 0 {
        parts.push(format!("{}Hz", track.sample_rate));
    } else if track.bitrate > 0 {
        parts.push(format!("{}kbps", track.bitrate));
    }
    parts.join(" · ")
}

fn is_mergeable_punct_or_space(text: &str, dur_ms: i64) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return true;
    }
    if dur_ms > 350 {
        return false;
    }
    trimmed.chars().all(|c| {
        matches!(
            c,
            ',' | '.'
                | '!'
                | '?'
                | '，'
                | '。'
                | '！'
                | '？'
                | '、'
                | '；'
                | '：'
                | '~'
                | '…'
                | '—'
                | '-'
                | '('
                | ')'
                | '（'
                | '）'
        )
    })
}

fn compact_amll_words(raw_words: &[WordSpan]) -> Vec<AmllWord> {
    let mut out: Vec<AmllWord> = Vec::with_capacity(raw_words.len());
    let mut pending_prefix = String::new();
    let mut pending_start: Option<i64> = None;
    let mut pending_end: i64 = 0;

    for w in raw_words {
        if w.text.is_empty() {
            continue;
        }
        let st = w.start_ms.max(0);
        let en = w.end_ms.max(st + 10);
        let dur = (w.end_ms - w.start_ms).max(0);

        if is_mergeable_punct_or_space(&w.text, dur) {
            if let Some(last) = out.last_mut() {
                last.word.push_str(&w.text);
                last.end_time = last.end_time.max(en);
            } else {
                pending_prefix.push_str(&w.text);
                if pending_start.is_none() {
                    pending_start = Some(st);
                }
                pending_end = pending_end.max(en);
            }
            continue;
        }

        let mut word_text = String::new();
        let mut word_start = st;
        if !pending_prefix.is_empty() {
            word_text.push_str(&pending_prefix);
            pending_prefix.clear();
            if let Some(ps) = pending_start.take() {
                word_start = word_start.min(ps);
            }
            pending_end = 0;
        }
        word_text.push_str(&w.text);

        out.push(AmllWord {
            start_time: word_start,
            end_time: en.max(word_start + 10),
            word: word_text,
            roman_word: String::new(),
            obscene: false,
        });
    }

    if out.is_empty() && !pending_prefix.is_empty() {
        let st = pending_start.unwrap_or(0);
        out.push(AmllWord {
            start_time: st,
            end_time: pending_end.max(st + 10),
            word: pending_prefix,
            roman_word: String::new(),
            obscene: false,
        });
    }

    out
}

fn to_amll_line(
    line: &LyricLine,
    show_trans: bool,
    show_roma: bool,
    enable_karaoke: bool,
    is_synced: bool,
) -> AmllLine {
    let start_time = if is_synced { line.time_ms.max(0) } else { 0 };
    let end_time = if is_synced {
        line.end_ms.max(start_time + 200)
    } else {
        999_999_000
    };

    let compacted = if enable_karaoke && is_synced && !line.words.is_empty() {
        compact_amll_words(&line.words)
    } else {
        Vec::new()
    };

    let words = if !compacted.is_empty() {
        compacted
    } else {
        vec![AmllWord {
            start_time,
            end_time,
            word: line.text.clone(),
            roman_word: String::new(),
            obscene: false,
        }]
    };

    let translated_lyric = if show_trans {
        line.translation.clone().unwrap_or_default()
    } else {
        String::new()
    };
    let roman_lyric = if show_roma {
        line.romanization.clone().unwrap_or_default()
    } else {
        String::new()
    };

    AmllLine {
        words,
        translated_lyric,
        roman_lyric,
        start_time,
        end_time,
        is_bg: line.is_bg,
        is_duet: line.is_duet,
    }
}

pub fn build_ui_snapshot_json(core: &Arc<Mutex<SharedCore>>) -> String {
    let g = core.lock().unwrap();
    let cfg = &g.config;
    let (show_trans, show_roma) = if !cfg.show_translation {
        (false, false)
    } else {
        match cfg.secondary_mode {
            SecondaryTextMode::Hidden => (false, false),
            SecondaryTextMode::TransOnly => (true, false),
            SecondaryTextMode::RomaOnly => (false, true),
            SecondaryTextMode::TransFirst => (true, false),
            SecondaryTextMode::Both => (true, true),
        }
    };

    let lines: Vec<AmllLine> = g
        .doc
        .lines
        .iter()
        .map(|l| {
            let eff_roma = if cfg.secondary_mode == SecondaryTextMode::TransFirst
                && l.translation.is_none()
                && cfg.show_translation
            {
                true
            } else {
                show_roma
            };
            to_amll_line(l, show_trans, eff_roma, cfg.enable_karaoke, g.doc.is_synced)
        })
        .collect();

    let accent = g.resolved_accent_rgb();
    let snap = UiSnapshotDto {
        kind: "snapshot",
        title: g.track.title.clone(),
        artist: g.track.artist.clone(),
        album: g.track.album.clone(),
        spec: format_audio_spec(&g.track),
        has_cover: !g.track.cover_path.trim().is_empty(),
        cover_version: g.cover_version,
        duration_ms: g.clock.duration_ms.max(g.track.duration_ms),
        pos_ms: g.clock.current_ms(),
        state: g.clock.state as i32,
        doc_version: g.doc_version,
        is_synced: g.doc.is_synced,
        is_instrumental: g.doc.is_instrumental,
        is_loading: g.is_loading,
        source_badge: g.doc.source.badge().to_string(),
        status_hint: g.status_hint.clone(),
        offset_ms: g.user_offset_ms,
        file_offset_ms: g.doc.file_offset_ms,
        lines,
        cfg: UiConfigDto {
            desktop_enabled: cfg.desktop_enabled,
            desktop_locked: cfg.desktop_locked,
            desktop_layout: cfg.desktop_layout.label().to_string(),
            desktop_layout_mode: format!("{:?}", cfg.desktop_layout),
            desktop_backdrop: cfg.desktop_backdrop_mode != DesktopBackdropMode::Off,
            desktop_backdrop_mode: format!("{:?}", cfg.desktop_backdrop_mode),
            desktop_backdrop_label: cfg.desktop_backdrop_mode.label().to_string(),
            desktop_font_size: cfg.desktop_font_size,
            secondary_mode: format!("{:?}", cfg.secondary_mode),
            secondary_label: cfg.secondary_mode.label().to_string(),
            accent_preset: format!("{:?}", cfg.accent_preset),
            accent_label: cfg.accent_preset.label().to_string(),
            accent_hex: format!("#{:06X}", accent & 0xFFFFFF),
            enable_karaoke: cfg.enable_karaoke,
            prefer_karaoke: cfg.prefer_karaoke,
            export_word_tags: cfg.export_word_tags,
            perf_mode: format!("{:?}", cfg.perf_mode),
            perf_label: cfg.perf_mode.label().to_string(),
            auto_t2s: cfg.auto_t2s,
            smtc_enabled: cfg.smtc_enabled,
            smtc_only: cfg.smtc_only,
            plugin_enabled: cfg.plugin_enabled,
            standalone_topmost: cfg.standalone_topmost,
            show_control_bar: cfg.show_control_bar,
            auto_save_lrc: cfg.auto_save_lrc,
            panel_font_size: cfg.panel_font_size,
            amll_blur: cfg.amll_blur,
            amll_spring: cfg.amll_spring,
            amll_scale: cfg.amll_scale,
            amll_dynamic_bg: cfg.amll_dynamic_bg,
        },
    };
    serde_json::to_string(&snap).unwrap_or_else(|_| "{}".to_string())
}

pub fn build_search_results_json(core: &Arc<Mutex<SharedCore>>) -> String {
    let g = core.lock().unwrap();
    let auto_t2s = g.config.auto_t2s;
    let list = if !g.search_results.is_empty() {
        &g.search_results
    } else {
        &g.candidates
    };
    let candidates = list
        .iter()
        .map(|c| {
            let mut preview = String::new();
            for l in c.doc.lines.iter().take(40) {
                let line_txt = if auto_t2s { to_simplified_text(&l.text) } else { l.text.clone() };
                preview.push_str(&line_txt);
                preview.push('\n');
                if let Some(ref tr) = l.translation {
                    let tr_txt = if auto_t2s { to_simplified_text(tr) } else { tr.clone() };
                    preview.push_str("  ");
                    preview.push_str(&tr_txt);
                    preview.push('\n');
                }
            }
            SearchCandDto {
                id: c.id.clone(),
                source: c.source.badge().to_string(),
                source_key: format!("{:?}", c.source),
                title: if auto_t2s { to_simplified_text(&c.title) } else { c.title.clone() },
                artist: if auto_t2s { to_simplified_text(&c.artist) } else { c.artist.clone() },
                album: if auto_t2s { to_simplified_text(&c.album) } else { c.album.clone() },
                duration_ms: c.duration_ms,
                has_translation: c.has_translation,
                has_romanization: c.has_romanization,
                has_karaoke: c.has_karaoke,
                preview,
            }
        })
        .collect();
    let dto = SearchResultsDto {
        kind: "search_results",
        loading: g.search_loading,
        candidates,
    };
    serde_json::to_string(&dto).unwrap_or_else(|_| "{}".to_string())
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
enum UiCommand {
    Seek { ms: i64 },
    PlayPause,
    Prev,
    Next,
    Search { title: String, artist: String },
    ApplyCandidate { id: String, save_lrc: Option<bool> },
    Refetch,
    AdjustOffset { delta_ms: i64 },
    ResetOffset,
    AlignLineNow { line_time_ms: i64 },
    SaveSidecar { standard_only: bool },
    SaveTag { standard_only: bool },
    ToggleDesktop,
    ToggleDesktopLock,
    CycleDesktopLayout,
    SetDesktopLayout { mode: DesktopLayoutMode },
    ToggleDesktopBackdrop,
    SetDesktopBackdropMode { mode: DesktopBackdropMode },
    SetDesktopFontDelta { delta: f32 },
    CycleSecondaryMode,
    SetSecondaryMode { mode: SecondaryTextMode },
    CycleAccent,
    SetAccentPreset { preset: AccentPreset },
    ToggleKaraoke,
    TogglePreferKaraoke,
    ToggleExportWordTags,
    SetPerfMode { mode: PerfMode },
    ToggleAutoT2s,
    ToggleSmtc,
    ToggleSmtcOnly,
    SetSmtcOnly { enabled: bool },
    TogglePluginEnabled,
    SetPluginEnabled { enabled: bool },
    ToggleStandaloneTopmost,
    ToggleAutoSave,
    ToggleControlBar,
    SetFontDelta { delta: f32 },
    ToggleAmllBlur,
    ToggleAmllSpring,
    ToggleAmllScale,
    ToggleAmllDynamicBg,
}

pub fn handle_ui_command_json(core: &Arc<Mutex<SharedCore>>, json_str: &str) {
    let Ok(cmd) = serde_json::from_str::<UiCommand>(json_str) else {
        return;
    };
    match cmd {
        UiCommand::Seek { ms } => {
            let mut g = core.lock().unwrap();
            let target = ms.max(0);
            let st = g.clock.state;
            let dur = g.clock.duration_ms.max(g.track.duration_ms);
            g.clock.force_sync(st, target, dur);
            if g.config.plugin_enabled {
                g.smtc.update_playback(st, target, dur);
            }
            g.post_host_action(HOST_ACTION_SEEK_MS, target as isize);
            g.notify_windows_redraw();
        }
        UiCommand::PlayPause => core.lock().unwrap().post_host_action(HOST_ACTION_PLAY_PAUSE, 0),
        UiCommand::Prev => core.lock().unwrap().post_host_action(HOST_ACTION_PREV, 0),
        UiCommand::Next => core.lock().unwrap().post_host_action(HOST_ACTION_NEXT, 0),
        UiCommand::Search { title, artist } => {
            let dur = { core.lock().unwrap().track.duration_ms };
            trigger_manual_search(core, title, artist, dur);
        }
        UiCommand::ApplyCandidate { id, save_lrc } => {
            let mut g = core.lock().unwrap();
            let found = g
                .search_results
                .iter()
                .chain(g.candidates.iter())
                .find(|c| c.id == id)
                .cloned();
            if let Some(cand) = found {
                g.apply_candidate(cand);
                if save_lrc.unwrap_or(false) {
                    let standard_only = !g.config.export_word_tags;
                    if let Err(e) = g.save_current_sidecar(standard_only) {
                        g.status_hint = e;
                        g.notify_windows_redraw();
                    }
                }
            }
        }
        UiCommand::Refetch => {
            let (enabled, smtc_only, track) = {
                let g = core.lock().unwrap();
                (g.config.plugin_enabled, g.config.smtc_only, g.track.clone())
            };
            if !enabled {
                let mut g = core.lock().unwrap();
                g.status_hint = "插件已暂停，请先开启总开关".to_string();
                g.notify_windows_redraw();
            } else if smtc_only {
                let mut g = core.lock().unwrap();
                g.status_hint = "当前为仅 SMTC 广播模式，请先恢复完整歌词功能".to_string();
                g.notify_windows_redraw();
            } else {
                set_track_and_fetch(core, track, true);
            }
        }
        UiCommand::AdjustOffset { delta_ms } => core.lock().unwrap().adjust_offset(delta_ms),
        UiCommand::ResetOffset => core.lock().unwrap().reset_offset(),
        UiCommand::AlignLineNow { line_time_ms } => core.lock().unwrap().align_line_to_now(line_time_ms),
        UiCommand::SaveSidecar { standard_only } => {
            let mut g = core.lock().unwrap();
            if let Err(e) = g.save_current_sidecar(standard_only) {
                g.status_hint = e;
                g.notify_windows_redraw();
            }
        }
        UiCommand::SaveTag { standard_only } => {
            let mut g = core.lock().unwrap();
            if let Err(e) = g.queue_save_to_tag(standard_only) {
                g.status_hint = e;
                g.notify_windows_redraw();
            }
        }
        UiCommand::ToggleDesktop => {
            let cur = { core.lock().unwrap().config.desktop_enabled };
            set_desktop_visible(core, !cur);
            core.lock().unwrap().notify_windows_redraw();
        }
        UiCommand::ToggleDesktopLock => {
            let cur = { core.lock().unwrap().config.desktop_locked };
            set_desktop_locked(core, !cur);
            core.lock().unwrap().notify_windows_redraw();
        }
        UiCommand::CycleDesktopLayout => {
            let mut g = core.lock().unwrap();
            let next = g.config.desktop_layout.next();
            g.config.desktop_layout = next;
            g.save_config();
            g.notify_desktop_redraw(4);
            g.post_host_action(crate::types::HOST_ACTION_UI_DIRTY, 0);
        }
        UiCommand::SetDesktopLayout { mode } => {
            let mut g = core.lock().unwrap();
            g.config.desktop_layout = mode;
            g.save_config();
            g.notify_desktop_redraw(4);
            g.post_host_action(crate::types::HOST_ACTION_UI_DIRTY, 0);
        }
        UiCommand::ToggleDesktopBackdrop => {
            let mut g = core.lock().unwrap();
            let next = g.config.desktop_backdrop_mode.next();
            g.config.desktop_backdrop_mode = next;
            g.config.desktop_backdrop = next != DesktopBackdropMode::Off;
            g.save_config();
            g.notify_windows_redraw();
        }
        UiCommand::SetDesktopBackdropMode { mode } => {
            let mut g = core.lock().unwrap();
            g.config.desktop_backdrop_mode = mode;
            g.config.desktop_backdrop = mode != DesktopBackdropMode::Off;
            g.save_config();
            g.notify_windows_redraw();
        }
        UiCommand::SetDesktopFontDelta { delta } => {
            let mut g = core.lock().unwrap();
            g.config.desktop_font_size = (g.config.desktop_font_size + delta).clamp(20.0, 48.0);
            g.save_config();
            g.notify_windows_redraw();
        }
        UiCommand::CycleSecondaryMode => {
            let mut g = core.lock().unwrap();
            let next = g.config.secondary_mode.next();
            g.config.secondary_mode = next;
            g.config.show_translation = next != SecondaryTextMode::Hidden;
            g.status_hint = format!("译文模式: {}", next.label());
            g.save_config();
            g.notify_windows_redraw();
        }
        UiCommand::SetSecondaryMode { mode } => {
            let mut g = core.lock().unwrap();
            g.config.secondary_mode = mode;
            g.config.show_translation = mode != SecondaryTextMode::Hidden;
            g.status_hint = format!("译文模式: {}", mode.label());
            g.save_config();
            g.notify_windows_redraw();
        }
        UiCommand::CycleAccent => {
            let mut g = core.lock().unwrap();
            let next = g.config.accent_preset.next();
            g.config.accent_preset = next;
            g.status_hint = format!("高亮配色: {}", next.label());
            g.save_config();
            g.notify_windows_redraw();
        }
        UiCommand::SetAccentPreset { preset } => {
            let mut g = core.lock().unwrap();
            g.config.accent_preset = preset;
            g.status_hint = format!("高亮配色: {}", preset.label());
            g.save_config();
            g.notify_windows_redraw();
        }
        UiCommand::ToggleKaraoke => {
            let mut g = core.lock().unwrap();
            g.config.enable_karaoke = !g.config.enable_karaoke;
            g.save_config();
            g.notify_windows_redraw();
        }
        UiCommand::TogglePreferKaraoke => {
            let mut g = core.lock().unwrap();
            g.config.prefer_karaoke = !g.config.prefer_karaoke;
            g.status_hint = if g.config.prefer_karaoke {
                "搜词将优先匹配逐字歌词".to_string()
            } else {
                "搜词已取消逐字优先权重".to_string()
            };
            g.save_config();
            g.notify_windows_redraw();
        }
        UiCommand::ToggleExportWordTags => {
            let mut g = core.lock().unwrap();
            g.config.export_word_tags = !g.config.export_word_tags;
            g.save_config();
            g.notify_windows_redraw();
        }
        UiCommand::SetPerfMode { mode } => {
            let mut g = core.lock().unwrap();
            g.config.perf_mode = mode;
            match mode {
                PerfMode::Eco => {
                    g.config.amll_blur = false;
                    g.config.amll_scale = false;
                }
                PerfMode::Balanced => {
                    g.config.amll_blur = false;
                    g.config.amll_scale = true;
                    g.config.amll_dynamic_bg = true;
                }
                PerfMode::Ultra => {
                    g.config.amll_blur = true;
                    g.config.amll_scale = true;
                    g.config.amll_dynamic_bg = true;
                }
            }
            g.status_hint = format!("画面与流畅度: {}", mode.label());
            g.save_config();
            g.notify_windows_redraw();
        }
        UiCommand::ToggleAutoT2s => {
            let mut g = core.lock().unwrap();
            g.config.auto_t2s = !g.config.auto_t2s;
            let on = g.config.auto_t2s;
            g.refresh_doc_t2s();
            g.status_hint = if on {
                "已开启繁体自动转简体".to_string()
            } else {
                "已切换为原始简繁字符".to_string()
            };
            g.save_config();
            g.notify_windows_redraw();
        }
        UiCommand::ToggleSmtc => {
            let mut g = core.lock().unwrap();
            g.config.smtc_enabled = !g.config.smtc_enabled;
            let on = g.config.smtc_enabled;
            if !on && g.config.smtc_only {
                g.config.smtc_only = false;
            }
            let plugin_on = g.config.plugin_enabled;
            g.smtc.set_enabled(plugin_on && on);
            if plugin_on && on {
                let cur_ms = g.clock.current_ms();
                let dur_ms = g.clock.duration_ms.max(g.track.duration_ms);
                let snap = crate::smtc::SmtcTrackSnapshot::from_track(&g.track, g.clock.state, cur_ms, dur_ms);
                g.smtc.update_track(snap);
            }
            g.status_hint = if on {
                "已开启 SMTC 系统媒体广播".to_string()
            } else {
                "已关闭 SMTC 广播".to_string()
            };
            g.save_config();
            g.notify_windows_redraw();
        }
        UiCommand::ToggleSmtcOnly => {
            let cur = { core.lock().unwrap().config.smtc_only };
            crate::state::set_smtc_only(core, !cur);
        }
        UiCommand::SetSmtcOnly { enabled } => {
            crate::state::set_smtc_only(core, enabled);
        }
        UiCommand::TogglePluginEnabled => {
            let cur = { core.lock().unwrap().config.plugin_enabled };
            crate::state::set_plugin_enabled(core, !cur);
        }
        UiCommand::SetPluginEnabled { enabled } => {
            crate::state::set_plugin_enabled(core, enabled);
        }
        UiCommand::ToggleStandaloneTopmost => {
            let mut g = core.lock().unwrap();
            g.config.standalone_topmost = !g.config.standalone_topmost;
            let on = g.config.standalone_topmost;
            g.status_hint = if on {
                "独立歌词窗已置顶".to_string()
            } else {
                "已取消独立窗置顶".to_string()
            };
            g.save_config();
            g.notify_windows_redraw();
        }
        UiCommand::ToggleAutoSave => {
            let mut g = core.lock().unwrap();
            g.config.auto_save_lrc = !g.config.auto_save_lrc;
            g.save_config();
            g.notify_windows_redraw();
        }
        UiCommand::ToggleControlBar => {
            let mut g = core.lock().unwrap();
            g.config.show_control_bar = !g.config.show_control_bar;
            g.save_config();
            g.notify_windows_redraw();
        }
        UiCommand::SetFontDelta { delta } => {
            let mut g = core.lock().unwrap();
            g.config.panel_font_size = (g.config.panel_font_size + delta).clamp(14.0, 38.0);
            g.save_config();
            g.notify_windows_redraw();
        }
        UiCommand::ToggleAmllBlur => {
            let mut g = core.lock().unwrap();
            g.config.amll_blur = !g.config.amll_blur;
            g.save_config();
            g.notify_windows_redraw();
        }
        UiCommand::ToggleAmllSpring => {
            let mut g = core.lock().unwrap();
            g.config.amll_spring = !g.config.amll_spring;
            g.save_config();
            g.notify_windows_redraw();
        }
        UiCommand::ToggleAmllScale => {
            let mut g = core.lock().unwrap();
            g.config.amll_scale = !g.config.amll_scale;
            g.save_config();
            g.notify_windows_redraw();
        }
        UiCommand::ToggleAmllDynamicBg => {
            let mut g = core.lock().unwrap();
            g.config.amll_dynamic_bg = !g.config.amll_dynamic_bg;
            g.save_config();
            g.notify_windows_redraw();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_compact_amll_words_merges_whitespace_and_short_punctuation() {
        let raw = vec![
            WordSpan { start_ms: 950, end_ms: 990, text: "（".into() },
            WordSpan { start_ms: 1000, end_ms: 1400, text: "Hello".into() },
            WordSpan { start_ms: 1400, end_ms: 1420, text: " ".into() },
            WordSpan { start_ms: 1420, end_ms: 1800, text: "world".into() },
            WordSpan { start_ms: 1800, end_ms: 1950, text: ",".into() },
            WordSpan { start_ms: 2000, end_ms: 2500, text: "now".into() },
            WordSpan { start_ms: 2500, end_ms: 3100, text: "…".into() },
        ];
        let compacted = compact_amll_words(&raw);
        assert_eq!(compacted.len(), 4);
        assert_eq!(compacted[0].word, "（Hello ");
        assert_eq!(compacted[0].start_time, 950);
        assert_eq!(compacted[0].end_time, 1420);
        assert_eq!(compacted[1].word, "world,");
        assert_eq!(compacted[1].end_time, 1950);
        // Punctuation > 350ms remains its own span
        assert_eq!(compacted[2].word, "now");
        assert_eq!(compacted[3].word, "…");
    }
}