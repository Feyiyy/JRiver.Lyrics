use crate::cache::{
    load_cached_track, load_config, save_cached_track, save_config, save_sidecar_lrc,
    save_user_offset, CachedTrackSelection,
};
use crate::d2d_util::load_cover_assets;
use crate::helper_sources::convert_doc_to_simplified;
use crate::parser::{bake_document_offset, export_lrc_with_offset, find_active_line};
use crate::smtc::{SmtcBridge, SmtcTrackSnapshot};
use crate::sources::{load_local_lyrics, load_lrc_file_path, search_online_lyrics_cancellable_pref};
use crate::types::*;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

pub const WM_APP_REDRAW: u32 = 0x8000 + 204;

const MIN_AUTO_MATCH_SCORE: i32 = 40;

pub struct PendingTagSave {
    pub file_key: i32,
    pub lyrics_text: String,
}

pub struct SharedCore {
    pub host_hwnd: isize,
    pub desktop_hwnd: isize,

    pub config: AppConfig,
    pub theme: ThemeColors,
    pub track: TrackMeta,
    pub track_generation: Arc<AtomicU64>,
    pub search_generation: Arc<AtomicU64>,
    pub offset_save_gen: Arc<AtomicU64>,

    pub raw_doc: Arc<LyricDocument>,
    pub doc: Arc<LyricDocument>,
    pub doc_version: u64,
    pub candidates: Vec<LyricCandidate>,
    pub search_results: Vec<LyricCandidate>,
    pub search_loading: bool,
    pub user_offset_ms: i64,
    pub is_loading: bool,
    pub status_hint: String,

    pub clock: PlaybackClock,
    pub cover_pixels_64: Option<Vec<u8>>,
    pub cover_thumb_128: Option<Vec<u8>>,
    pub cover_accent_rgb: Option<u32>,
    pub cover_version: u64,

    pub smtc: SmtcBridge,
    pub pending_tag_saves: VecDeque<PendingTagSave>,
}

fn schedule_debounced_offset_save(gen_arc: &Arc<AtomicU64>, key: String, offset_ms: i64) {
    let ver = gen_arc.fetch_add(1, Ordering::SeqCst) + 1;
    let gen_bg = Arc::clone(gen_arc);
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(400));
        if gen_bg.load(Ordering::SeqCst) == ver {
            save_user_offset(&key, offset_ms);
        }
    });
}

impl SharedCore {
    pub fn new(host_hwnd: isize) -> Arc<Mutex<Self>> {
        let config = load_config();
        let smtc_active = config.plugin_enabled && (config.smtc_enabled || config.smtc_only);
        let smtc = SmtcBridge::start(host_hwnd, smtc_active);
        Arc::new(Mutex::new(Self {
            host_hwnd,
            desktop_hwnd: 0,
            config,
            theme: ThemeColors::default(),
            track: TrackMeta::default(),
            track_generation: Arc::new(AtomicU64::new(1)),
            search_generation: Arc::new(AtomicU64::new(1)),
            offset_save_gen: Arc::new(AtomicU64::new(1)),
            raw_doc: Arc::new(LyricDocument::default()),
            doc: Arc::new(LyricDocument::default()),
            doc_version: 1,
            candidates: Vec::new(),
            search_results: Vec::new(),
            search_loading: false,
            user_offset_ms: 0,
            is_loading: false,
            status_hint: String::new(),
            clock: PlaybackClock::default(),
            cover_pixels_64: None,
            cover_thumb_128: None,
            cover_accent_rgb: None,
            cover_version: 0,
            smtc,
            pending_tag_saves: VecDeque::new(),
        }))
    }

    pub fn set_doc(&mut self, doc: LyricDocument) {
        let raw = Arc::new(doc);
        self.doc = if self.config.auto_t2s {
            Arc::new(convert_doc_to_simplified(&raw))
        } else {
            Arc::clone(&raw)
        };
        self.raw_doc = raw;
        self.doc_version = self.doc_version.wrapping_add(1);
    }

    pub fn refresh_doc_t2s(&mut self) {
        self.doc = if self.config.auto_t2s {
            Arc::new(convert_doc_to_simplified(&self.raw_doc))
        } else {
            Arc::clone(&self.raw_doc)
        };
        self.doc_version = self.doc_version.wrapping_add(1);
    }

    pub fn effective_ms(&self) -> i64 {
        self.clock
            .current_ms()
            .saturating_add(self.user_offset_ms)
            .saturating_add(self.doc.file_offset_ms)
    }

    pub fn active_line_index(&self) -> Option<usize> {
        if !self.doc.is_synced {
            return None;
        }
        find_active_line(&self.doc.lines, self.effective_ms())
    }

    pub fn post_host_action(&self, action: usize, lparam: isize) {
        if self.host_hwnd != 0 {
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(self.host_hwnd as *mut core::ffi::c_void)),
                    WM_LYRICS_HOST_ACTION,
                    WPARAM(action),
                    LPARAM(lparam),
                );
            }
        }
    }

    pub fn notify_desktop_redraw(&self, code: usize) {
        if self.desktop_hwnd != 0 {
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(self.desktop_hwnd as *mut core::ffi::c_void)),
                    WM_APP_REDRAW,
                    WPARAM(code),
                    LPARAM(0),
                );
            }
        }
    }

    pub fn notify_windows_redraw(&self) {
        self.notify_desktop_redraw(0);
        self.post_host_action(HOST_ACTION_UI_DIRTY, 0);
    }

    pub fn save_config(&self) {
        save_config(&self.config);
    }

    pub fn adjust_offset(&mut self, delta_ms: i64) {
        self.user_offset_ms = (self.user_offset_ms + delta_ms).clamp(-30_000, 30_000);
        let key = self.track.identity_key();
        schedule_debounced_offset_save(&self.offset_save_gen, key, self.user_offset_ms);
        self.status_hint = format!("时间偏移: {:+.1}s", self.user_offset_ms as f64 / 1000.0);
        self.notify_windows_redraw();
    }

    pub fn set_user_offset_live(&mut self, new_offset_ms: i64) {
        self.user_offset_ms = new_offset_ms.clamp(-30_000, 30_000);
        self.status_hint = format!("时间偏移: {:+.2}s", self.user_offset_ms as f64 / 1000.0);
        self.notify_windows_redraw();
    }

    pub fn commit_offset_save(&self) {
        let key = self.track.identity_key();
        schedule_debounced_offset_save(&self.offset_save_gen, key, self.user_offset_ms);
    }

    pub fn reset_offset(&mut self) {
        self.user_offset_ms = 0;
        let key = self.track.identity_key();
        schedule_debounced_offset_save(&self.offset_save_gen, key, 0);
        self.status_hint = "已重置时间偏移".to_string();
        self.notify_windows_redraw();
    }

    pub fn apply_candidate(&mut self, cand: LyricCandidate) {
        let key = self.track.identity_key();
        let meta = CachedTrackSelection {
            cache_schema: 3,
            source: Some(cand.source.clone()),
            candidate_id: cand.id.clone(),
            title: cand.title.clone(),
            artist: cand.artist.clone(),
            album: cand.album.clone(),
            user_offset_ms: self.user_offset_ms,
            has_lyric: true,
            manual_override: true,
            cached_doc: None,
        };
        save_cached_track(&key, &meta, Some(&cand.doc), self.config.cache_max_entries);
        self.set_doc(cand.doc);
        self.is_loading = false;
        self.status_hint = format!("已应用 [{}]", self.doc.source.badge());
        self.notify_windows_redraw();
    }

    pub fn resolved_accent_rgb(&self) -> u32 {
        match self.config.accent_preset.fixed_rgb() {
            Some(rgb) => rgb,
            None => self.cover_accent_rgb.unwrap_or(self.config.active_color_rgb),
        }
    }

    pub fn align_line_to_now(&mut self, line_time_ms: i64) {
        let raw_now = self.clock.current_ms();
        self.user_offset_ms = (line_time_ms - raw_now - self.doc.file_offset_ms).clamp(-30_000, 30_000);
        let key = self.track.identity_key();
        schedule_debounced_offset_save(&self.offset_save_gen, key, self.user_offset_ms);
        self.status_hint = format!("已对齐至当前时刻 ({:+.1}s)", self.user_offset_ms as f64 / 1000.0);
        self.notify_windows_redraw();
    }

    pub fn apply_imported_doc(&mut self, doc: LyricDocument) {
        let key = self.track.identity_key();
        let meta = CachedTrackSelection {
            cache_schema: 3,
            source: Some(doc.source.clone()),
            candidate_id: format!("local:{}", self.track.title),
            title: self.track.title.clone(),
            artist: self.track.artist.clone(),
            album: self.track.album.clone(),
            user_offset_ms: self.user_offset_ms,
            has_lyric: true,
            manual_override: true,
            cached_doc: None,
        };
        save_cached_track(&key, &meta, Some(&doc), self.config.cache_max_entries);
        self.set_doc(doc);
        self.is_loading = false;
        self.status_hint = "已导入本地歌词".to_string();
        self.notify_windows_redraw();
    }

    pub fn import_local_file(&mut self, path: &str) {
        if let Some(doc) = load_lrc_file_path(path) {
            self.apply_imported_doc(doc);
        } else {
            self.status_hint = "本地歌词文件为空或格式无法解析".to_string();
            self.notify_windows_redraw();
        }
    }

    fn bake_active_offset_after_export(&mut self) {
        if self.user_offset_ms != 0 || self.doc.file_offset_ms != 0 {
            let baked = bake_document_offset(&self.doc, self.user_offset_ms);
            self.set_doc(baked);
            self.user_offset_ms = 0;
            let key = self.track.identity_key();
            schedule_debounced_offset_save(&self.offset_save_gen, key, 0);
        }
    }

    pub fn save_current_sidecar(&mut self, standard_only: bool) -> Result<String, String> {
        if self.doc.lines.is_empty() && self.doc.raw_lrc.trim().is_empty() {
            return Err("当前没有可保存的歌词".to_string());
        }
        let content = export_lrc_with_offset(&self.doc, !standard_only, self.user_offset_ms);
        let path = save_sidecar_lrc(&self.track.file_path, &content)?;
        self.bake_active_offset_after_export();
        self.status_hint = format!(
            "已保存 {}",
            path.file_name().and_then(|n| n.to_str()).unwrap_or("LRC")
        );
        self.notify_windows_redraw();
        Ok(path.to_string_lossy().into_owned())
    }

    pub fn queue_save_to_tag(&mut self, standard_only: bool) -> Result<(), String> {
        if self.track.file_key <= 0 {
            return Err("当前曲目无有效 FileKey".to_string());
        }
        if self.doc.lines.is_empty() && self.doc.raw_lrc.trim().is_empty() {
            return Err("当前没有可写入的歌词".to_string());
        }
        let content = export_lrc_with_offset(&self.doc, !standard_only, self.user_offset_ms);
        self.pending_tag_saves.push_back(PendingTagSave {
            file_key: self.track.file_key,
            lyrics_text: content,
        });
        self.bake_active_offset_after_export();
        self.post_host_action(HOST_ACTION_SAVE_TAG, 0);
        self.status_hint = "已写入音频 Lyrics 标签".to_string();
        self.notify_windows_redraw();
        Ok(())
    }
}

pub fn set_track_and_fetch(core: &Arc<Mutex<SharedCore>>, new_track: TrackMeta, force_online: bool) {
    let (
        gen,
        gen_arc,
        key,
        cover_path,
        should_auto_save,
        export_word_tags,
        prefer_karaoke,
        cache_max,
        track_clone,
        has_any_source,
    ) = {
        let mut guard = core.lock().unwrap();
        let gen = guard.track_generation.fetch_add(1, Ordering::SeqCst) + 1;
        let gen_arc = Arc::clone(&guard.track_generation);
        let key = new_track.identity_key();
        let state = PlaybackState::from_i32(new_track.state);
        guard.clock.force_sync(state, new_track.position_ms, new_track.duration_ms);

        let cover_changed = guard.track.cover_path != new_track.cover_path || new_track.cover_path.is_empty();
        if cover_changed {
            guard.cover_pixels_64 = None;
            guard.cover_thumb_128 = None;
            guard.cover_accent_rgb = None;
            guard.cover_version = guard.cover_version.wrapping_add(1);
        }

        let cover_path = if cover_changed {
            new_track.cover_path.clone()
        } else {
            String::new()
        };

        guard.track = new_track.clone();
        if guard.config.plugin_enabled && (guard.config.smtc_enabled || guard.config.smtc_only) {
            let smtc_snap = SmtcTrackSnapshot::from_track(
                &new_track,
                state,
                new_track.position_ms,
                new_track.duration_ms,
            );
            guard.smtc.update_track(smtc_snap);
        }
        guard.candidates.clear();
        guard.search_results.clear();
        guard.search_loading = false;
        guard.user_offset_ms = 0;

        let has_any = track_has_metadata(&new_track);
        let plugin_enabled = guard.config.plugin_enabled;
        let smtc_only = guard.config.smtc_only;

        guard.set_doc(LyricDocument::default());
        if (!plugin_enabled || smtc_only) && !force_online {
            guard.is_loading = false;
            guard.status_hint = String::new();
            guard.notify_windows_redraw();
            return;
        }
        guard.is_loading = has_any;
        guard.status_hint = if has_any {
            if force_online {
                "正在重新匹配歌词...".to_string()
            } else {
                "正在加载歌词...".to_string()
            }
        } else {
            String::new()
        };
        let auto_save = guard.config.auto_save_lrc;
        let export_word_tags = guard.config.export_word_tags;
        let prefer_karaoke = guard.config.prefer_karaoke;
        let cache_max = guard.config.cache_max_entries;
        guard.notify_windows_redraw();
        (
            gen,
            gen_arc,
            key,
            cover_path,
            auto_save,
            export_word_tags,
            prefer_karaoke,
            cache_max,
            new_track,
            has_any,
        )
    };

    spawn_cover_loader(core, gen, cover_path);

    if !has_any_source {
        return;
    }

    let core_bg = Arc::clone(core);
    std::thread::spawn(move || {
        let mut resolved: Option<(LyricDocument, i64)> = None;
        let mut fallback_local: Option<(LyricDocument, i64)> = None;
        let mut preserved_offset = 0i64;

        if !force_online {
            let cached = load_cached_track(&key);
            if let Some((ref cmeta, _)) = cached {
                preserved_offset = cmeta.user_offset_ms;
            }
            if let Some((ref cmeta, Some(ref cdoc))) = cached {
                if cmeta.manual_override {
                    resolved = Some((cdoc.clone(), preserved_offset));
                }
            }
            if resolved.is_none() {
                if let Some(local_doc) = load_local_lyrics(&track_clone) {
                    let keep_local = local_doc.has_karaoke
                        || !prefer_karaoke
                        || local_doc.source != LyricSourceKind::EmbeddedTag;
                    if keep_local {
                        resolved = Some((local_doc, preserved_offset));
                    } else {
                        fallback_local = Some((local_doc, preserved_offset));
                    }
                }
            }
            if resolved.is_none() {
                if let Some((ref cmeta, Some(cdoc))) = cached {
                    if cmeta.cache_schema >= 3 {
                        resolved = Some((cdoc, preserved_offset));
                    }
                }
            }
        }

        if gen_arc.load(Ordering::SeqCst) != gen {
            return;
        }

        let (doc_opt, cands, offset_ms, from_local) = if let Some((doc, off)) = resolved {
            (Some(doc), Vec::new(), off, true)
        } else if track_clone.title.trim().is_empty() && track_clone.artist.trim().is_empty() {
            (fallback_local.as_ref().map(|(d, _)| d.clone()), Vec::new(), preserved_offset, true)
        } else {
            let cands = search_online_lyrics_cancellable_pref(
                &track_clone.title,
                &track_clone.artist,
                track_clone.duration_ms,
                3,
                &gen_arc,
                gen,
                prefer_karaoke,
            );
            if gen_arc.load(Ordering::SeqCst) != gen {
                return;
            }

            let best = cands.first().filter(|c| c.score >= MIN_AUTO_MATCH_SCORE).cloned();
            let chosen = if let Some((ref emb_doc, _)) = fallback_local {
                if let Some(ref b) = best {
                    if b.has_karaoke {
                        Some((b.doc.clone(), Some(b)))
                    } else {
                        Some((emb_doc.clone(), None))
                    }
                } else {
                    Some((emb_doc.clone(), None))
                }
            } else {
                best.as_ref().map(|b| (b.doc.clone(), Some(b)))
            };

            if let Some((ref chosen_doc, best_opt)) = chosen {
                let meta = match best_opt {
                    Some(b) => CachedTrackSelection {
                        cache_schema: 3,
                        source: Some(b.source.clone()),
                        candidate_id: b.id.clone(),
                        title: b.title.clone(),
                        artist: b.artist.clone(),
                        album: b.album.clone(),
                        user_offset_ms: preserved_offset,
                        has_lyric: true,
                        manual_override: false,
                        cached_doc: None,
                    },
                    None => CachedTrackSelection {
                        cache_schema: 3,
                        source: Some(chosen_doc.source.clone()),
                        candidate_id: "embedded:fallback".to_string(),
                        title: track_clone.title.clone(),
                        artist: track_clone.artist.clone(),
                        album: track_clone.album.clone(),
                        user_offset_ms: preserved_offset,
                        has_lyric: true,
                        manual_override: false,
                        cached_doc: None,
                    },
                };
                save_cached_track(&key, &meta, Some(chosen_doc), cache_max);
                if should_auto_save && best_opt.is_some() && !track_clone.file_path.is_empty() {
                    let text_out = export_lrc_with_offset(
                        chosen_doc,
                        export_word_tags && chosen_doc.has_karaoke,
                        0,
                    );
                    let _ = save_sidecar_lrc(&track_clone.file_path, &text_out);
                }
            }
            (chosen.map(|(d, _)| d), cands, preserved_offset, false)
        };

        let mut g = core_bg.lock().unwrap();
        if g.track_generation.load(Ordering::SeqCst) != gen {
            return;
        }
        g.is_loading = false;
        g.candidates = cands.clone();
        if g.search_results.is_empty() && !cands.is_empty() {
            g.search_results = cands;
        }
        g.user_offset_ms = offset_ms;
        if let Some(doc) = doc_opt {
            g.set_doc(doc);
            g.status_hint = String::new();
        } else {
            g.status_hint = if from_local {
                String::new()
            } else {
                "未自动匹配到高置信度歌词（可点右上角搜词手动选择）".to_string()
            };
        }
        g.notify_windows_redraw();
    });
}

fn spawn_cover_loader(core: &Arc<Mutex<SharedCore>>, gen: u64, cover_path: String) {
    if cover_path.trim().is_empty() {
        return;
    }
    let core_bg = Arc::clone(core);
    std::thread::spawn(move || {
        let assets = load_cover_assets(&cover_path);
        let mut g = core_bg.lock().unwrap();
        if g.track_generation.load(Ordering::SeqCst) != gen {
            return;
        }
        if let Some(a) = assets {
            g.cover_pixels_64 = Some(a.blur_64);
            g.cover_thumb_128 = Some(a.thumb_128);
            g.cover_accent_rgb = Some(a.accent_rgb);
        } else {
            g.cover_pixels_64 = None;
            g.cover_thumb_128 = None;
            g.cover_accent_rgb = None;
        }
        g.cover_version = g.cover_version.wrapping_add(1);
        g.notify_windows_redraw();
    });
}

pub fn trigger_manual_search(
    core: &Arc<Mutex<SharedCore>>,
    title: String,
    artist: String,
    duration_ms: i64,
) -> u64 {
    let (req_id, sgen_arc, prefer_karaoke) = {
        let mut g = core.lock().unwrap();
        let id = g.search_generation.fetch_add(1, Ordering::SeqCst) + 1;
        g.search_loading = true;
        g.post_host_action(HOST_ACTION_SEARCH_READY, 0);
        (id, Arc::clone(&g.search_generation), g.config.prefer_karaoke)
    };
    let core_bg = Arc::clone(core);
    std::thread::spawn(move || {
        let cands = search_online_lyrics_cancellable_pref(
            &title,
            &artist,
            duration_ms,
            5,
            &sgen_arc,
            req_id,
            prefer_karaoke,
        );
        if sgen_arc.load(Ordering::SeqCst) != req_id {
            return;
        }
        let mut g = core_bg.lock().unwrap();
        if g.search_generation.load(Ordering::SeqCst) != req_id {
            return;
        }
        g.search_loading = false;
        g.search_results = cands;
        g.post_host_action(HOST_ACTION_SEARCH_READY, 0);
    });
    req_id
}

fn track_has_metadata(track: &TrackMeta) -> bool {
    !track.title.trim().is_empty()
        || !track.artist.trim().is_empty()
        || !track.file_path.trim().is_empty()
        || !track.embedded_lyrics.trim().is_empty()
}

pub fn set_plugin_enabled(core: &Arc<Mutex<SharedCore>>, enabled: bool) {
    let action = {
        let mut g = core.lock().unwrap();
        if g.config.plugin_enabled == enabled {
            return;
        }
        g.config.plugin_enabled = enabled;
        g.save_config();
        if !enabled {
            g.track_generation.fetch_add(1, Ordering::SeqCst);
            g.search_generation.fetch_add(1, Ordering::SeqCst);
            g.is_loading = false;
            g.search_loading = false;
            g.smtc.set_enabled(false);
            g.status_hint = "插件功能已暂停".to_string();
            g.notify_windows_redraw();
            None
        } else {
            let smtc_on = g.config.smtc_enabled || g.config.smtc_only;
            let smtc_only = g.config.smtc_only;
            let desk_on = g.config.desktop_enabled && !smtc_only;
            let track = g.track.clone();
            let cur_ms = g.clock.current_ms();
            let dur_ms = g.clock.duration_ms.max(track.duration_ms);
            let has_any = track_has_metadata(&track);
            g.smtc.set_enabled(smtc_on);
            if smtc_on && has_any {
                let snap = SmtcTrackSnapshot::from_track(&track, g.clock.state, cur_ms, dur_ms);
                g.smtc.update_track(snap);
            }
            g.status_hint = if smtc_only {
                "已开启插件（仅 SMTC 广播模式）".to_string()
            } else {
                "插件功能已开启".to_string()
            };
            g.notify_windows_redraw();
            Some((desk_on, smtc_only, track, has_any))
        }
    };

    match action {
        None => {
            crate::desktop_wnd::apply_desktop_window_visibility(core, false);
        }
        Some((desk_on, smtc_only, track, has_any)) => {
            if desk_on {
                crate::desktop_wnd::apply_desktop_window_visibility(core, true);
            }
            if !smtc_only && has_any {
                set_track_and_fetch(core, track, false);
            }
        }
    }
}

pub fn set_smtc_only(core: &Arc<Mutex<SharedCore>>, smtc_only: bool) {
    let action = {
        let mut g = core.lock().unwrap();
        if g.config.smtc_only == smtc_only {
            return;
        }
        g.config.smtc_only = smtc_only;
        if smtc_only {
            g.config.smtc_enabled = true;
            g.track_generation.fetch_add(1, Ordering::SeqCst);
            g.search_generation.fetch_add(1, Ordering::SeqCst);
            g.is_loading = false;
            g.search_loading = false;
            g.set_doc(LyricDocument::default());
            g.candidates.clear();
            g.search_results.clear();
            if g.config.plugin_enabled {
                g.smtc.set_enabled(true);
                if track_has_metadata(&g.track) {
                    let cur_ms = g.clock.current_ms();
                    let dur_ms = g.clock.duration_ms.max(g.track.duration_ms);
                    let snap = SmtcTrackSnapshot::from_track(&g.track, g.clock.state, cur_ms, dur_ms);
                    g.smtc.update_track(snap);
                }
            }
            g.status_hint = "已切换为仅 SMTC 系统广播模式".to_string();
            g.save_config();
            g.notify_windows_redraw();
            None
        } else {
            let plugin_on = g.config.plugin_enabled;
            let desk_on = plugin_on && g.config.desktop_enabled;
            let track = g.track.clone();
            let has_any = track_has_metadata(&track);
            g.status_hint = "已恢复完整歌词功能".to_string();
            g.save_config();
            g.notify_windows_redraw();
            Some((plugin_on, desk_on, track, has_any))
        }
    };

    match action {
        None => {
            crate::desktop_wnd::apply_desktop_window_visibility(core, false);
        }
        Some((plugin_on, desk_on, track, has_any)) => {
            if desk_on {
                crate::desktop_wnd::apply_desktop_window_visibility(core, true);
            }
            if plugin_on && has_any {
                set_track_and_fetch(core, track, false);
            }
        }
    }
}