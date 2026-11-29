use crate::http::http_get_timeout;
use crate::parser::{
    attach_secondary_lrc_to_doc, detect_instrumental, parse_lrc, parse_netease_yrc_multi,
    parse_ttml, serialize_merged_lrc,
};
use crate::sources::{
    fetch_netease_yrc_by_id, normalize_query_text, score_candidate_with_pref, search_kugou_pref,
};
use crate::types::{LyricCandidate, LyricDocument, LyricLine, LyricSourceKind, WordSpan};
use lyrics_helper::helpers::chinese_helper::to_simplified_forced;
use lyrics_helper::models::{
    LineInfo, LyricsAlignment, LyricsData, LyricsRawTypes, SyllableItem, TrackMetadata,
};
use lyrics_helper::providers::web::amll_ttml_db;
use lyrics_helper::searchers::amll_ttml_db::AmllTtmlDbSearcher;
use lyrics_helper::searchers::lrclib::LRCLIBSearcher;
use lyrics_helper::searchers::netease::NeteaseSearcher;
use lyrics_helper::searchers::qq_music::QQMusicSearcher;
use lyrics_helper::searchers::search_result::SearchResult;
use lyrics_helper::searchers::searcher::Searcher;
use lyrics_helper::searchers::{search_with_refinement, MatchType};
use lyrics_helper::{fetch_lyrics, parse, parse_auto, FetchedLyrics};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Once, OnceLock};
use std::time::Duration;

static TOKIO_RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
static AMLL_MIRROR_INIT: Once = Once::new();

fn runtime() -> Option<&'static tokio::runtime::Runtime> {
    TOKIO_RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .enable_all()
            .build()
            .expect("tokio runtime for lyric search")
    });
    TOKIO_RT.get()
}

fn ensure_amll_mirror() {
    AMLL_MIRROR_INIT.call_once(|| {
        let _ = amll_ttml_db::api::set_base_url(amll_ttml_db::api::BIKONOO_BASE_URL);
    });
}

/// Convert Traditional Chinese characters across document titles, lines, words, translations, and raw LRC.
pub fn to_simplified_text(s: &str) -> String {
    if s.is_ascii() || s.is_empty() {
        return s.to_string();
    }
    to_simplified_forced(s)
}

/// Return a Simplified-Chinese converted clone of `doc` (preserving romanization untouched).
pub fn convert_doc_to_simplified(doc: &LyricDocument) -> LyricDocument {
    let mut out = doc.clone();
    out.title = to_simplified_text(&out.title);
    out.artist = to_simplified_text(&out.artist);
    out.album = to_simplified_text(&out.album);
    for line in &mut out.lines {
        line.text = to_simplified_text(&line.text);
        if let Some(ref tr) = line.translation {
            line.translation = Some(to_simplified_text(tr));
        }
        for w in &mut line.words {
            w.text = to_simplified_text(&w.text);
        }
    }
    if !out.raw_lrc.is_empty() {
        out.raw_lrc = serialize_merged_lrc(&out);
    }
    out
}

fn extract_syllables(items: &[SyllableItem]) -> (String, Vec<WordSpan>) {
    let mut text = String::new();
    let mut words = Vec::new();
    for item in items {
        for part in item.parts() {
            if part.text.is_empty() {
                continue;
            }
            let s = (part.start_time as i64).max(0);
            let e = (part.end_time as i64).max(s);
            text.push_str(&part.text);
            words.push(WordSpan {
                start_ms: s,
                end_ms: e,
                text: part.text.clone(),
            });
        }
    }
    (text, words)
}

fn pick_translation(map: &std::collections::HashMap<String, String>) -> Option<String> {
    if map.is_empty() {
        return None;
    }
    for key in ["zh-Hans", "zh-CN", "zh_CN", "zh", "zh-Hant", "zh-TW", "en"] {
        if let Some(v) = map.get(key) {
            let t = v.trim();
            if !t.is_empty() {
                return Some(t.to_string());
            }
        }
    }
    map.values()
        .map(|s| s.trim())
        .find(|s| !s.is_empty())
        .map(|s| s.to_string())
}

fn push_line_info(out: &mut Vec<LyricLine>, info: &LineInfo, is_bg: bool) {
    let alignment_duet = |al: LyricsAlignment| matches!(al, LyricsAlignment::Right);

    match info {
        LineInfo::Line {
            text,
            start_time,
            end_time,
            alignment,
            sub_line,
        } => {
            let clean = text.trim();
            if !clean.is_empty() {
                let st = start_time.unwrap_or(0).max(0) as i64;
                let en = end_time.map(|v| (v as i64).max(st + 200)).unwrap_or(st);
                out.push(LyricLine {
                    time_ms: st,
                    end_ms: en,
                    text: clean.to_string(),
                    translation: None,
                    romanization: None,
                    words: Vec::new(),
                    is_bg,
                    is_duet: alignment_duet(*alignment),
                });
            }
            if let Some(sub) = sub_line {
                push_line_info(out, sub, true);
            }
        }
        LineInfo::Syllable {
            syllables,
            start_time,
            end_time,
            alignment,
            sub_line,
        } => {
            let (raw_txt, words) = extract_syllables(syllables);
            let clean = raw_txt.trim();
            if !clean.is_empty() {
                let first_s = words.first().map(|w| w.start_ms).unwrap_or(0);
                let last_e = words.last().map(|w| w.end_ms).unwrap_or(first_s);
                let st = start_time.map(|v| (v as i64).max(0)).unwrap_or(first_s);
                let en = end_time
                    .map(|v| (v as i64).max(st + 100))
                    .unwrap_or_else(|| last_e.max(st + 100));
                out.push(LyricLine {
                    time_ms: st,
                    end_ms: en,
                    text: clean.to_string(),
                    translation: None,
                    romanization: None,
                    words,
                    is_bg,
                    is_duet: alignment_duet(*alignment),
                });
            }
            if let Some(sub) = sub_line {
                push_line_info(out, sub, true);
            }
        }
        LineInfo::FullLine {
            text,
            start_time,
            end_time,
            alignment,
            sub_line,
            translations,
            pronunciation,
        } => {
            let clean = text.trim();
            if !clean.is_empty() {
                let st = start_time.unwrap_or(0).max(0) as i64;
                let en = end_time.map(|v| (v as i64).max(st + 200)).unwrap_or(st);
                out.push(LyricLine {
                    time_ms: st,
                    end_ms: en,
                    text: clean.to_string(),
                    translation: pick_translation(translations),
                    romanization: pronunciation
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string),
                    words: Vec::new(),
                    is_bg,
                    is_duet: alignment_duet(*alignment),
                });
            }
            if let Some(sub) = sub_line {
                push_line_info(out, sub, true);
            }
        }
        LineInfo::FullSyllable {
            syllables,
            start_time,
            end_time,
            alignment,
            sub_line,
            translations,
            pronunciation,
        } => {
            let (raw_txt, words) = extract_syllables(syllables);
            let clean = raw_txt.trim();
            if !clean.is_empty() {
                let first_s = words.first().map(|w| w.start_ms).unwrap_or(0);
                let last_e = words.last().map(|w| w.end_ms).unwrap_or(first_s);
                let st = start_time.map(|v| (v as i64).max(0)).unwrap_or(first_s);
                let en = end_time
                    .map(|v| (v as i64).max(st + 100))
                    .unwrap_or_else(|| last_e.max(st + 100));
                out.push(LyricLine {
                    time_ms: st,
                    end_ms: en,
                    text: clean.to_string(),
                    translation: pick_translation(translations),
                    romanization: pronunciation
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string),
                    words,
                    is_bg,
                    is_duet: alignment_duet(*alignment),
                });
            }
            if let Some(sub) = sub_line {
                push_line_info(out, sub, true);
            }
        }
    }
}

fn finalize_line_timings(lines: &mut [LyricLine]) {
    let n = lines.len();
    for i in 0..n {
        if lines[i].end_ms <= lines[i].time_ms {
            let next_start = lines
                .iter()
                .skip(i + 1)
                .find(|l| !l.is_bg && l.time_ms > lines[i].time_ms)
                .map(|l| l.time_ms);
            lines[i].end_ms = next_start
                .map(|ns| ns.max(lines[i].time_ms + 200))
                .unwrap_or(lines[i].time_ms + 5000);
        }
    }
}

fn data_to_document(
    data: LyricsData,
    source: LyricSourceKind,
    title: &str,
    artist: &str,
    album: &str,
) -> Option<LyricDocument> {
    let raw_lines = data.lines?;
    let mut lines = Vec::with_capacity(raw_lines.len());
    for info in &raw_lines {
        push_line_info(&mut lines, info, false);
    }
    if lines.is_empty() {
        return None;
    }
    lines.sort_by_key(|l| (l.time_ms, l.is_bg));
    finalize_line_timings(&mut lines);
    let has_karaoke = lines.iter().any(|l| !l.words.is_empty());
    let is_synced = lines.iter().any(|l| l.time_ms > 0) || has_karaoke || lines.len() > 1;
    let is_instrumental = detect_instrumental(&lines);
    let mut doc = LyricDocument {
        source,
        title: title.to_string(),
        artist: artist.to_string(),
        album: album.to_string(),
        raw_lrc: String::new(),
        lines,
        is_synced,
        has_karaoke,
        is_instrumental,
        file_offset_ms: 0,
    };
    doc.raw_lrc = serialize_merged_lrc(&doc);
    Some(doc)
}

fn raw_type_priority(t: LyricsRawTypes) -> u8 {
    match t {
        LyricsRawTypes::Ttml => 5,
        LyricsRawTypes::Qrc | LyricsRawTypes::QrcFull => 4,
        LyricsRawTypes::Yrc | LyricsRawTypes::YrcFull => 3,
        LyricsRawTypes::Krc | LyricsRawTypes::LyricifySyllable => 2,
        LyricsRawTypes::Lrc | LyricsRawTypes::LyricifyLines => 1,
        _ => 0,
    }
}

fn attach_secondary_tracks(
    doc: &mut LyricDocument,
    fetched: &FetchedLyrics,
    source: &LyricSourceKind,
    title: &str,
    artist: &str,
    album: &str,
) {
    if doc.title.is_empty() {
        doc.title = title.to_string();
    }
    if doc.artist.is_empty() {
        doc.artist = artist.to_string();
    }
    if doc.album.is_empty() {
        doc.album = album.to_string();
    }
    if doc.lines.iter().all(|l| l.translation.is_none()) {
        if let Some(tr) = fetched.translations.first() {
            let parsed_tr = parse_lrc(&tr.text, source.clone());
            if !parsed_tr.lines.is_empty() {
                attach_secondary_lrc_to_doc(doc, &parsed_tr.lines, false);
            }
        }
    }
    if doc.lines.iter().all(|l| l.romanization.is_none()) {
        if let Some(rm) = fetched.romanizations.first() {
            let parsed_rm = parse_lrc(&rm.text, source.clone());
            if !parsed_rm.lines.is_empty() {
                attach_secondary_lrc_to_doc(doc, &parsed_rm.lines, true);
            }
        }
    }
    doc.raw_lrc = serialize_merged_lrc(doc);
}

fn fetched_to_document(
    fetched: &FetchedLyrics,
    source: LyricSourceKind,
    title: &str,
    artist: &str,
    album: &str,
) -> Option<LyricDocument> {
    let mut ordered: Vec<_> = fetched
        .originals
        .iter()
        .filter(|o| !o.text.trim().is_empty())
        .collect();
    ordered.sort_by(|a, b| raw_type_priority(b.raw_type).cmp(&raw_type_priority(a.raw_type)));

    let mut best_doc: Option<((bool, u8, usize, usize), LyricDocument)> = None;

    for orig in ordered {
        let prio = raw_type_priority(orig.raw_type);
        let is_yrc = matches!(orig.raw_type, LyricsRawTypes::Yrc | LyricsRawTypes::YrcFull);

        let mut doc_opt = if orig.raw_type == LyricsRawTypes::Ttml
            || orig.text.trim_start().starts_with('<')
        {
            let d = parse_ttml(&orig.text, source.clone());
            if !d.lines.is_empty() {
                Some(d)
            } else {
                parse(&orig.text, orig.raw_type)
                    .or_else(|| parse_auto(&orig.text))
                    .and_then(|data| data_to_document(data, source.clone(), title, artist, album))
            }
        } else if is_yrc {
            let parsed_lh = parse(&orig.text, orig.raw_type)
                .and_then(|data| data_to_document(data, source.clone(), title, artist, album));
            let need_yrc_fallback = parsed_lh
                .as_ref()
                .map_or(true, |d| d.lines.is_empty() || !d.has_karaoke);
            if need_yrc_fallback {
                let yrc_doc = parse_netease_yrc_multi(&orig.text, None, None, "", None, None);
                if !yrc_doc.lines.is_empty() && yrc_doc.has_karaoke {
                    Some(yrc_doc)
                } else {
                    parsed_lh.or_else(|| (!yrc_doc.lines.is_empty()).then_some(yrc_doc))
                }
            } else {
                parsed_lh
            }
        } else {
            parse(&orig.text, orig.raw_type)
                .or_else(|| parse_auto(&orig.text))
                .and_then(|data| data_to_document(data, source.clone(), title, artist, album))
                .or_else(|| {
                    let d = parse_lrc(&orig.text, source.clone());
                    (!d.lines.is_empty()).then_some(d)
                })
        };

        if let Some(ref mut doc) = doc_opt {
            doc.source = source.clone();
            attach_secondary_tracks(doc, fetched, &source, title, artist, album);
            let k_count = doc.lines.iter().filter(|l| !l.words.is_empty()).count();
            let key = (doc.has_karaoke, prio, k_count, doc.lines.len());
            let take = best_doc
                .as_ref()
                .map_or(true, |(cur_key, _)| key > *cur_key);
            if take {
                best_doc = Some((key, doc.clone()));
            }
        }
    }

    best_doc.map(|(_, d)| d)
}

fn match_bonus(m: Option<MatchType>) -> i32 {
    match m {
        Some(MatchType::Perfect) => 12,
        Some(MatchType::VeryHigh) => 9,
        Some(MatchType::High) => 6,
        Some(MatchType::PrettyHigh) => 3,
        Some(MatchType::Medium) => 0,
        _ => -5,
    }
}

pub(crate) fn amll_ttml_candidate_urls(platform: &str, track_id: &str) -> Vec<String> {
    let trimmed = track_id.trim();
    if trimmed.is_empty()
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Vec::new();
    }
    let dir = match platform {
        "ncm" => "ncm-lyrics",
        "qq" => "qq-lyrics",
        _ => return Vec::new(),
    };
    let mirror = amll_ttml_db::api::BIKONOO_BASE_URL.trim_end_matches('/');
    vec![
        format!("{}/{}/{}.ttml", mirror, dir, trimmed),
        format!(
            "https://raw.githubusercontent.com/amll-dev/amll-ttml-db/main/{}/{}.ttml",
            dir, trimmed
        ),
    ]
}

async fn probe_amll_ttml_direct(
    platform: &'static str,
    hit_id: &str,
    hit_title: &str,
    hit_artist: &str,
    hit_album: &str,
    cand_dur: i64,
    match_type: Option<MatchType>,
    target_title: &str,
    target_artist: &str,
    target_duration_ms: i64,
    prefer_karaoke: bool,
) -> Option<LyricCandidate> {
    let urls = amll_ttml_candidate_urls(platform, hit_id);
    if urls.is_empty() {
        return None;
    }
    let xml = tokio::task::spawn_blocking(move || {
        for url in urls {
            if let Ok(body) = http_get_timeout(&url, &[], 1800) {
                if !body.trim().is_empty() {
                    return Some(body);
                }
            }
        }
        None
    })
    .await
    .ok()??;

    let mut doc = parse_ttml(&xml, LyricSourceKind::Ttml);
    if doc.lines.is_empty() {
        return None;
    }
    if doc.title.is_empty() {
        doc.title = hit_title.to_string();
    }
    if doc.artist.is_empty() {
        doc.artist = hit_artist.to_string();
    }
    if doc.album.is_empty() {
        doc.album = hit_album.to_string();
    }
    let has_trans = doc.lines.iter().any(|l| l.translation.is_some());
    let has_roma = doc.lines.iter().any(|l| l.romanization.is_some());
    let mut score = score_candidate_with_pref(
        target_title,
        target_artist,
        target_duration_ms,
        hit_title,
        hit_artist,
        cand_dur,
        has_trans,
        doc.has_karaoke,
        doc.is_synced,
        doc.is_instrumental,
        Some(&LyricSourceKind::Ttml),
        prefer_karaoke,
    );
    score += match_bonus(match_type) + 10;
    let raw_lrc = doc.raw_lrc.clone();
    Some(LyricCandidate {
        id: format!("ttml-db:{}:{}", platform, hit_id),
        source: LyricSourceKind::Ttml,
        title: hit_title.to_string(),
        artist: hit_artist.to_string(),
        album: hit_album.to_string(),
        duration_ms: cand_dur,
        score,
        has_translation: has_trans,
        has_romanization: has_roma,
        has_karaoke: doc.has_karaoke,
        raw_lrc,
        doc,
    })
}

async fn search_one_platform(
    searcher: &dyn Searcher,
    source_kind: LyricSourceKind,
    id_prefix: &'static str,
    track: &TrackMetadata,
    target_title: &str,
    target_artist: &str,
    target_duration_ms: i64,
    fetch_limit: usize,
    prefer_karaoke: bool,
) -> Vec<LyricCandidate> {
    let Ok(hits) = tokio::time::timeout(
        Duration::from_secs(7),
        search_with_refinement(searcher, track, false),
    )
    .await
    else {
        return Vec::new();
    };
    let Ok(results) = hits else {
        return Vec::new();
    };
    let top_hits: Vec<SearchResult> = results.into_iter().take(fetch_limit.max(1)).collect();
    let mut set = tokio::task::JoinSet::new();

    for (idx, hit) in top_hits.into_iter().enumerate() {
        let sk = source_kind.clone();
        let qt = target_title.to_string();
        let qa = target_artist.to_string();
        let should_probe_ttml = idx < 2 && (id_prefix == "ncm" || id_prefix == "qq");

        set.spawn(async move {
            let hit_id = hit.id.clone();
            let hit_title = hit.title.clone();
            let hit_artist = hit.artist();
            let hit_album = hit.album.clone();
            let cand_dur = hit.duration_ms.unwrap_or(0) as i64;
            let hit_match = hit.match_type;

            let fetch_fut = async {
                let fetched = tokio::time::timeout(Duration::from_secs(7), fetch_lyrics(&hit))
                    .await
                    .ok()?
                    .ok()??;
                let doc = fetched_to_document(
                    &fetched,
                    sk.clone(),
                    &hit_title,
                    &hit_artist,
                    &hit_album,
                )?;
                if doc.lines.is_empty() && !doc.is_instrumental {
                    return None;
                }
                let has_trans = doc.lines.iter().any(|l| l.translation.is_some());
                let has_roma = doc.lines.iter().any(|l| l.romanization.is_some());
                let mut score = score_candidate_with_pref(
                    &qt,
                    &qa,
                    target_duration_ms,
                    &hit_title,
                    &hit_artist,
                    cand_dur,
                    has_trans,
                    doc.has_karaoke,
                    doc.is_synced,
                    doc.is_instrumental,
                    Some(&sk),
                    prefer_karaoke,
                );
                score += match_bonus(hit_match);
                match sk {
                    LyricSourceKind::AmllDb => score += 10,
                    LyricSourceKind::QQMusic | LyricSourceKind::Netease | LyricSourceKind::Kugou => {
                        score += 4;
                    }
                    LyricSourceKind::Lrclib => score -= 4,
                    _ => {}
                }
                let raw_lrc = doc.raw_lrc.clone();
                Some(LyricCandidate {
                    id: format!("{}:{}", id_prefix, hit_id),
                    source: sk,
                    title: hit_title.clone(),
                    artist: hit_artist.clone(),
                    album: hit_album.clone(),
                    duration_ms: cand_dur,
                    score,
                    has_translation: has_trans,
                    has_romanization: has_roma,
                    has_karaoke: doc.has_karaoke,
                    raw_lrc,
                    doc,
                })
            };

            let ttml_fut = async {
                if !should_probe_ttml {
                    return None;
                }
                probe_amll_ttml_direct(
                    id_prefix,
                    &hit_id,
                    &hit_title,
                    &hit_artist,
                    &hit_album,
                    cand_dur,
                    hit_match,
                    &qt,
                    &qa,
                    target_duration_ms,
                    prefer_karaoke,
                )
                .await
            };

            let (mut plat_cand, ttml_cand) = tokio::join!(fetch_fut, ttml_fut);

            // NetEase YRC fallback if lyrics-helper returned only plain LRC or nothing
            if id_prefix == "ncm"
                && prefer_karaoke
                && plat_cand.as_ref().map_or(true, |c| !c.has_karaoke)
            {
                let ncm_id = hit_id.clone();
                if let Ok(Some(mut yrc_doc)) =
                    tokio::task::spawn_blocking(move || fetch_netease_yrc_by_id(&ncm_id)).await
                {
                    if let Some(ref prev) = plat_cand {
                        if yrc_doc.lines.iter().all(|l| l.translation.is_none()) {
                            attach_secondary_lrc_to_doc(&mut yrc_doc, &prev.doc.lines, false);
                        }
                        if yrc_doc.lines.iter().all(|l| l.romanization.is_none()) {
                            attach_secondary_lrc_to_doc(&mut yrc_doc, &prev.doc.lines, true);
                        }
                    }
                    if yrc_doc.title.is_empty() {
                        yrc_doc.title = hit_title.clone();
                    }
                    if yrc_doc.artist.is_empty() {
                        yrc_doc.artist = hit_artist.clone();
                    }
                    if yrc_doc.album.is_empty() {
                        yrc_doc.album = hit_album.clone();
                    }
                    yrc_doc.raw_lrc = serialize_merged_lrc(&yrc_doc);
                    let has_trans = yrc_doc.lines.iter().any(|l| l.translation.is_some());
                    let has_roma = yrc_doc.lines.iter().any(|l| l.romanization.is_some());
                    let mut score = score_candidate_with_pref(
                        &qt,
                        &qa,
                        target_duration_ms,
                        &hit_title,
                        &hit_artist,
                        cand_dur,
                        has_trans,
                        yrc_doc.has_karaoke,
                        yrc_doc.is_synced,
                        yrc_doc.is_instrumental,
                        Some(&LyricSourceKind::Netease),
                        prefer_karaoke,
                    );
                    score += match_bonus(hit_match) + 4;
                    let raw_lrc = yrc_doc.raw_lrc.clone();
                    plat_cand = Some(LyricCandidate {
                        id: format!("ncm:{}", hit_id),
                        source: LyricSourceKind::Netease,
                        title: hit_title.clone(),
                        artist: hit_artist.clone(),
                        album: hit_album.clone(),
                        duration_ms: cand_dur,
                        score,
                        has_translation: has_trans,
                        has_romanization: has_roma,
                        has_karaoke: yrc_doc.has_karaoke,
                        raw_lrc,
                        doc: yrc_doc,
                    });
                }
            }

            let mut batch = Vec::new();
            if let Some(t) = ttml_cand {
                batch.push(t);
            }
            if let Some(p) = plat_cand {
                batch.push(p);
            }
            batch
        });
    }

    let mut out = Vec::new();
    while let Some(res) = set.join_next().await {
        if let Ok(batch) = res {
            out.extend(batch);
        }
    }
    out
}

pub(crate) fn sort_candidates_by_preference(cands: &mut [LyricCandidate], prefer_karaoke: bool) {
    if prefer_karaoke {
        cands.sort_by(|a, b| {
            let tier_key = |c: &LyricCandidate| -> (bool, bool, bool, i32) {
                let tier1 = c.has_karaoke && c.score >= 70;
                let is_ttml = tier1
                    && matches!(c.source, LyricSourceKind::Ttml | LyricSourceKind::AmllDb);
                let has_trans = tier1 && c.has_translation;
                (tier1, is_ttml, has_trans, c.score)
            };
            tier_key(b).cmp(&tier_key(a))
        });
    } else {
        cands.sort_by(|a, b| {
            (b.score, b.has_translation, b.has_karaoke)
                .cmp(&(a.score, a.has_translation, a.has_karaoke))
        });
    }
}

/// Multi-source aggregator using `lyrics-helper` (AMLL DB, QQ QRC, NetEase YRC, LRCLIB) + Kugou KRC.
pub fn search_aggregated_cancellable(
    title: &str,
    artist: &str,
    duration_ms: i64,
    max_per_source: usize,
    cancel_gen: &AtomicU64,
    expected_gen: u64,
) -> Vec<LyricCandidate> {
    search_aggregated_cancellable_pref(
        title,
        artist,
        duration_ms,
        max_per_source,
        cancel_gen,
        expected_gen,
        true,
    )
}

pub fn search_aggregated_cancellable_pref(
    title: &str,
    artist: &str,
    duration_ms: i64,
    max_per_source: usize,
    cancel_gen: &AtomicU64,
    expected_gen: u64,
    prefer_karaoke: bool,
) -> Vec<LyricCandidate> {
    let q_title = title.trim().to_string();
    let q_artist = artist.trim().to_string();
    if q_title.is_empty() && q_artist.is_empty() {
        return Vec::new();
    }
    ensure_amll_mirror();
    let cancelled = || cancel_gen.load(Ordering::Relaxed) != expected_gen;
    if cancelled() {
        return Vec::new();
    }

    let clean_t = normalize_query_text(&q_title);
    let clean_a = normalize_query_text(&q_artist);
    let mut track = TrackMetadata::new();
    if !clean_t.is_empty() {
        track.title = Some(clean_t);
    } else if !q_title.is_empty() {
        track.title = Some(q_title.clone());
    }
    if !clean_a.is_empty() {
        track.artist = Some(clean_a);
    } else if !q_artist.is_empty() {
        track.artist = Some(q_artist.clone());
    }
    if duration_ms > 0 {
        track.duration_ms = Some(duration_ms.min(i32::MAX as i64) as i32);
    }
    track.ensure_artists();

    let fetch_lim = if prefer_karaoke {
        max_per_source.clamp(3, 5)
    } else {
        max_per_source.clamp(1, 3)
    };
    let Some(rt) = runtime() else {
        return Vec::new();
    };

    let (mut helper_cands, mut kugou_cands) = std::thread::scope(|s| {
        let h_kugou = s.spawn(|| {
            search_kugou_pref(&q_title, &q_artist, duration_ms, fetch_lim, &cancelled, prefer_karaoke)
        });
        let h_helper = s.spawn(|| {
            rt.block_on(async {
                let (c_amll, c_qq, c_ne, c_lrc) = tokio::join!(
                    search_one_platform(
                        &AmllTtmlDbSearcher,
                        LyricSourceKind::AmllDb,
                        "amlldb",
                        &track,
                        &q_title,
                        &q_artist,
                        duration_ms,
                        fetch_lim,
                        prefer_karaoke,
                    ),
                    search_one_platform(
                        &QQMusicSearcher,
                        LyricSourceKind::QQMusic,
                        "qq",
                        &track,
                        &q_title,
                        &q_artist,
                        duration_ms,
                        fetch_lim,
                        prefer_karaoke,
                    ),
                    search_one_platform(
                        &NeteaseSearcher,
                        LyricSourceKind::Netease,
                        "ncm",
                        &track,
                        &q_title,
                        &q_artist,
                        duration_ms,
                        fetch_lim,
                        prefer_karaoke,
                    ),
                    search_one_platform(
                        &LRCLIBSearcher,
                        LyricSourceKind::Lrclib,
                        "lrclib",
                        &track,
                        &q_title,
                        &q_artist,
                        duration_ms,
                        fetch_lim,
                        prefer_karaoke,
                    ),
                );
                let mut combined = Vec::new();
                combined.extend(c_amll);
                combined.extend(c_qq);
                combined.extend(c_ne);
                combined.extend(c_lrc);
                combined
            })
        });
        (
            h_helper.join().unwrap_or_default(),
            h_kugou.join().unwrap_or_default(),
        )
    });

    if cancelled() {
        return Vec::new();
    }

    helper_cands.append(&mut kugou_cands);
    sort_candidates_by_preference(&mut helper_cands, prefer_karaoke);
    helper_cands
}

#[cfg(test)]
mod tests {
    use super::*;
    use lyrics_helper::models::SyllableInfo;

    #[test]
    fn test_convert_doc_to_simplified_and_model_mapping() {
        let mut sub_map = std::collections::HashMap::new();
        sub_map.insert("zh-Hans".to_string(), "晴天的故事".to_string());
        let data = LyricsData {
            file: None,
            lines: Some(vec![LineInfo::FullSyllable {
                syllables: vec![
                    SyllableItem::Syllable(SyllableInfo::new("故".into(), 1000, 1300)),
                    SyllableItem::Syllable(SyllableInfo::new("事".into(), 1300, 1600)),
                    SyllableItem::Syllable(SyllableInfo::new("的小".into(), 1600, 2000)),
                    SyllableItem::Syllable(SyllableInfo::new("黃花".into(), 2000, 2600)),
                ],
                start_time: Some(1000),
                end_time: Some(2600),
                alignment: LyricsAlignment::Right,
                sub_line: Some(Box::new(LineInfo::new_line(
                    "從出生那年".into(),
                    Some(1200),
                    Some(2500),
                ))),
                translations: sub_map,
                pronunciation: Some("gu shi de xiao huang hua".into()),
            }]),
            writers: None,
            track_metadata: None,
        };

        let doc = data_to_document(data, LyricSourceKind::QQMusic, "晴天", "周傑倫", "葉惠美")
            .expect("mapped document");
        assert!(doc.has_karaoke);
        assert_eq!(doc.lines.len(), 2);
        assert!(doc.lines[0].is_duet);
        assert!(!doc.lines[0].is_bg);
        assert!(doc.lines[1].is_bg);

        let sc = convert_doc_to_simplified(&doc);
        assert_eq!(sc.artist, "周杰伦");
        assert_eq!(sc.album, "叶惠美");
        assert_eq!(sc.lines[0].text, "故事的小黄花");
        assert_eq!(sc.lines[0].words.last().unwrap().text, "黄花");
        assert_eq!(sc.lines[0].romanization.as_deref(), Some("gu shi de xiao huang hua"));
        assert_eq!(sc.lines[1].text, "从出生那年");
    }

    #[test]
    fn test_amll_ttml_candidate_urls_and_parse_badge() {
        let ncm_urls = amll_ttml_candidate_urls("ncm", "186016");
        assert_eq!(ncm_urls.len(), 2);
        assert!(ncm_urls[0].ends_with("/ncm-lyrics/186016.ttml"));
        assert!(!ncm_urls[0].contains("jsdelivr"));
        assert_eq!(
            ncm_urls[1],
            "https://raw.githubusercontent.com/amll-dev/amll-ttml-db/main/ncm-lyrics/186016.ttml"
        );
        let qq_urls = amll_ttml_candidate_urls("qq", "0039MnYb0qxYhV");
        assert_eq!(
            qq_urls[1],
            "https://raw.githubusercontent.com/amll-dev/amll-ttml-db/main/qq-lyrics/0039MnYb0qxYhV.ttml"
        );
        assert!(amll_ttml_candidate_urls("ncm", "../bad").is_empty());
        assert!(amll_ttml_candidate_urls("kugou", "123").is_empty());

        let ttml = r#"<tt xmlns="http://www.w3.org/ns/ttml"><body><div>
            <p begin="00:01.000" end="00:03.000"><span begin="00:01.000" end="00:01.500">故</span><span begin="00:01.500" end="00:02.000">事</span></p>
        </div></body></tt>"#;
        let doc = parse_ttml(ttml, LyricSourceKind::Ttml);
        assert!(doc.has_karaoke);
        assert_eq!(doc.source.badge(), "TTML逐字");
        assert_eq!(doc.lines[0].words.len(), 2);
    }

    #[test]
    fn test_fetched_to_document_prefers_karaoke_over_first_lrc() {
        use lyrics_helper::searchers::Searchers;
        use lyrics_helper::RawLyric;

        let fetched = FetchedLyrics {
            source: Searchers::Netease,
            originals: vec![
                RawLyric {
                    raw_type: LyricsRawTypes::Lrc,
                    text: "[00:01.00]故事的小黄花".to_string(),
                },
                RawLyric {
                    raw_type: LyricsRawTypes::Yrc,
                    text: "[1000,1600](1000,300,0)故(1300,300,0)事(1600,400,0)的(2000,600,0)小黄花".to_string(),
                },
            ],
            translations: vec![RawLyric {
                raw_type: LyricsRawTypes::Lrc,
                text: "[00:01.00]Little yellow flower of the story".to_string(),
            }],
            romanizations: Vec::new(),
        };

        let doc = fetched_to_document(&fetched, LyricSourceKind::Netease, "晴天", "周杰伦", "叶惠美")
            .expect("should parse fetched lyrics");
        assert!(doc.has_karaoke);
        assert_eq!(doc.lines[0].words.len(), 4);
        assert_eq!(
            doc.lines[0].translation.as_deref(),
            Some("Little yellow flower of the story")
        );
    }

    #[test]
    fn test_two_tier_sort_prefers_qualified_karaoke() {
        let mk = |id: &str, src: LyricSourceKind, score: i32, has_k: bool, has_t: bool| LyricCandidate {
            id: id.into(),
            source: src,
            title: "晴天".into(),
            artist: "周杰伦".into(),
            album: String::new(),
            duration_ms: 269000,
            score,
            has_translation: has_t,
            has_romanization: false,
            has_karaoke: has_k,
            raw_lrc: String::new(),
            doc: LyricDocument::default(),
        };

        let mut list = vec![
            mk("wrong-karaoke", LyricSourceKind::Kugou, 52, true, true),
            mk("plain-lrc", LyricSourceKind::Netease, 128, false, true),
            mk("good-qq", LyricSourceKind::QQMusic, 108, true, false),
            mk("good-ttml", LyricSourceKind::Ttml, 102, true, false),
        ];
        sort_candidates_by_preference(&mut list, true);
        assert_eq!(list[0].id, "good-ttml");
        assert_eq!(list[1].id, "good-qq");
        assert_eq!(list[2].id, "plain-lrc");
        assert_eq!(list[3].id, "wrong-karaoke");
    }
}

