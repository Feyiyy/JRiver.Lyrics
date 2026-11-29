use crate::http::{http_get, http_post_form};
use crate::parser::{
    decode_html_entities, decode_kugou_krc, merge_lrc_and_translation, merge_lrc_multi,
    parse_auto_text, parse_lrc, parse_netease_yrc_multi,
};
use crate::types::{LyricCandidate, LyricDocument, LyricSourceKind, TrackMeta};
use aes::Aes128;
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use ecb::cipher::{block_padding::Pkcs7, BlockEncryptMut, KeyInit};
use percent_encoding::{utf8_percent_encode, NON_ALPHANUMERIC};
use quick_xml::events::Event;
use quick_xml::Reader;
use std::fs;
use std::path::Path;
use std::sync::atomic::AtomicU64;

type Aes128EcbEnc = ecb::Encryptor<Aes128>;

const NETEASE_LINUXAPI_KEY: &[u8; 16] = b"rFgB&h#%2?^eDg:Q";

fn url_encode(s: &str) -> String {
    utf8_percent_encode(s, NON_ALPHANUMERIC).to_string()
}

/// Convert Traditional Chinese characters into Simplified Chinese via Windows NLS for fairer scoring.
pub fn to_simplified_chinese(s: &str) -> String {
    use windows::Win32::Foundation::LPARAM;
    use windows::Win32::Globalization::{LCMapStringEx, LCMAP_SIMPLIFIED_CHINESE, LOCALE_NAME_INVARIANT};

    if s.is_ascii() || s.is_empty() {
        return s.to_string();
    }
    let src: Vec<u16> = s.encode_utf16().collect();
    if src.is_empty() {
        return String::new();
    }
    unsafe {
        let req_len = LCMapStringEx(
            LOCALE_NAME_INVARIANT,
            LCMAP_SIMPLIFIED_CHINESE,
            &src,
            None,
            None,
            None,
            LPARAM(0),
        );
        if req_len <= 0 {
            return s.to_string();
        }
        let mut dst = vec![0u16; req_len as usize];
        let written = LCMapStringEx(
            LOCALE_NAME_INVARIANT,
            LCMAP_SIMPLIFIED_CHINESE,
            &src,
            Some(&mut dst),
            None,
            None,
            LPARAM(0),
        );
        if written <= 0 {
            return s.to_string();
        }
        String::from_utf16_lossy(&dst[..written as usize])
    }
}

/// Strip `(Live)`, `(feat. ...)`, `[Remix]` and punctuation noise; preserve pure-bracket titles cleanly.
pub fn normalize_query_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut paren_depth = 0usize;
    let mut bracket_depth = 0usize;
    for ch in s.chars() {
        match ch {
            '(' | '（' => paren_depth += 1,
            ')' | '）' => {
                paren_depth = paren_depth.saturating_sub(1);
                out.push(' ');
            }
            '[' | '【' => bracket_depth += 1,
            ']' | '】' => {
                bracket_depth = bracket_depth.saturating_sub(1);
                out.push(' ');
            }
            _ if paren_depth > 0 || bracket_depth > 0 => {}
            '-' | '/' | '·' | '&' | '$' | '\'' | '"' => out.push(' '),
            _ => out.push(ch),
        }
    }
    let collapsed = out.split_whitespace().collect::<Vec<_>>().join(" ");
    if !collapsed.is_empty() {
        return collapsed;
    }

    // Fallback for titles wrapped entirely in brackets like `[Intro]` or `（无人区玫瑰）`
    let fallback: String = s
        .chars()
        .map(|ch| match ch {
            '(' | '（' | ')' | '）' | '[' | '【' | ']' | '】' | '-' | '/' | '·' | '&' | '$' | '\'' | '"' => ' ',
            _ => ch,
        })
        .collect();
    fallback.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Check sidecar `.lrc` / `.txt` next to audio file, then embedded Lyrics tag.
pub fn load_local_lyrics(meta: &TrackMeta) -> Option<LyricDocument> {
    if !meta.file_path.trim().is_empty() {
        let audio = Path::new(&meta.file_path);
        for ext in ["ttml", "TTML", "lrc", "LRC", "txt"] {
            let sidecar = audio.with_extension(ext);
            if sidecar.exists() {
                if let Ok(bytes) = fs::read(&sidecar) {
                    let text = decode_text_auto(&bytes);
                    if !text.trim().is_empty() {
                        let src = if ext.eq_ignore_ascii_case("ttml") {
                            LyricSourceKind::Ttml
                        } else {
                            LyricSourceKind::LocalSidecar
                        };
                        let doc = parse_auto_text(&text, src);
                        if !doc.lines.is_empty() {
                            return Some(doc);
                        }
                    }
                }
            }
        }
    }

    if !meta.embedded_lyrics.trim().is_empty() {
        let doc = parse_auto_text(&meta.embedded_lyrics, LyricSourceKind::EmbeddedTag);
        if !doc.lines.is_empty() {
            return Some(doc);
        }
    }

    None
}

pub fn load_lrc_file_path(path: &str) -> Option<LyricDocument> {
    let bytes = fs::read(path).ok()?;
    let text = decode_text_auto(&bytes);
    if text.trim().is_empty() {
        return None;
    }
    let doc = parse_auto_text(&text, LyricSourceKind::LocalSidecar);
    if doc.lines.is_empty() { None } else { Some(doc) }
}

fn decode_text_auto(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(&bytes[3..]).into_owned();
    }
    if bytes.starts_with(&[0xFF, 0xFE]) && bytes.len() >= 2 {
        let u16s: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&u16s);
    }
    if bytes.starts_with(&[0xFE, 0xFF]) && bytes.len() >= 2 {
        let u16s: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&u16s);
    }
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.to_string();
    }
    decode_codepage(bytes, 936).unwrap_or_else(|| String::from_utf8_lossy(bytes).into_owned())
}

fn decode_codepage(bytes: &[u8], codepage: u32) -> Option<String> {
    use windows::Win32::Globalization::{MultiByteToWideChar, MULTI_BYTE_TO_WIDE_CHAR_FLAGS};
    if bytes.is_empty() {
        return Some(String::new());
    }
    unsafe {
        let len = MultiByteToWideChar(
            codepage,
            MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0),
            bytes,
            None,
        );
        if len <= 0 {
            return None;
        }
        let mut wide = vec![0u16; len as usize];
        let written = MultiByteToWideChar(
            codepage,
            MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0),
            bytes,
            Some(&mut wide),
        );
        if written <= 0 {
            return None;
        }
        Some(String::from_utf16_lossy(&wide[..written as usize]))
    }
}

pub fn score_candidate(
    query_title: &str,
    query_artist: &str,
    target_duration_ms: i64,
    cand_title: &str,
    cand_artist: &str,
    cand_duration_ms: i64,
    has_translation: bool,
    has_karaoke: bool,
    is_synced: bool,
    is_instrumental: bool,
) -> i32 {
    score_candidate_with_pref(
        query_title,
        query_artist,
        target_duration_ms,
        cand_title,
        cand_artist,
        cand_duration_ms,
        has_translation,
        has_karaoke,
        is_synced,
        is_instrumental,
        None,
        true,
    )
}

pub fn score_candidate_with_pref(
    query_title: &str,
    query_artist: &str,
    target_duration_ms: i64,
    cand_title: &str,
    cand_artist: &str,
    cand_duration_ms: i64,
    has_translation: bool,
    has_karaoke: bool,
    is_synced: bool,
    is_instrumental: bool,
    cand_source: Option<&LyricSourceKind>,
    prefer_karaoke: bool,
) -> i32 {
    let mut score = 0i32;
    let qt = to_simplified_chinese(&normalize_query_text(query_title)).to_lowercase();
    let qa = to_simplified_chinese(&normalize_query_text(query_artist)).to_lowercase();
    let ct = to_simplified_chinese(&normalize_query_text(cand_title)).to_lowercase();
    let ca = to_simplified_chinese(&normalize_query_text(cand_artist)).to_lowercase();

    let mut title_matched = false;
    let mut artist_matched = false;

    if !qt.is_empty() && !ct.is_empty() {
        if qt == ct {
            score += 45;
            title_matched = true;
        } else if ct.contains(&qt) || qt.contains(&ct) {
            score += 25;
            title_matched = true;
        }
    }

    if !qa.is_empty() && !ca.is_empty() {
        if qa == ca {
            score += 35;
            artist_matched = true;
        } else if ca.contains(&qa) || qa.contains(&ca) {
            score += 22;
            artist_matched = true;
        }
    }

    // Penalize candidates whose title has zero similarity even when duration/sync happen to line up
    if !qt.is_empty() && !title_matched {
        score -= if artist_matched { 15 } else { 55 };
    }

    if target_duration_ms > 0 && cand_duration_ms > 0 {
        let diff = (target_duration_ms - cand_duration_ms).abs();
        if diff <= 1_500 {
            score += 25;
        } else if diff <= 3_500 {
            score += 15;
        } else if diff <= 8_000 {
            score += 5;
        } else if diff > 20_000 {
            score -= 25;
        }
    }

    if is_synced {
        score += 20;
    } else if !is_instrumental {
        score -= 40;
    }
    if has_translation {
        score += 14;
    }

    let rel_score = score;
    if (title_matched || qt.is_empty()) && rel_score >= 30 {
        if prefer_karaoke && has_karaoke {
            score += 38;
        } else if has_karaoke {
            score += 8;
        }
        if prefer_karaoke
            && matches!(
                cand_source,
                Some(LyricSourceKind::Ttml) | Some(LyricSourceKind::AmllDb)
            )
        {
            score += 12;
        }
    }

    score
}

pub fn search_online_lyrics(
    title: &str,
    artist: &str,
    duration_ms: i64,
    max_per_source: usize,
) -> Vec<LyricCandidate> {
    let never_cancel = AtomicU64::new(0);
    search_online_lyrics_cancellable_pref(title, artist, duration_ms, max_per_source, &never_cancel, 0, true)
}

/// Search AMLL DB, QQ Music (QRC), Netease (YRC), Kugou (KRC), and LRCLIB concurrently.
pub fn search_online_lyrics_cancellable(
    title: &str,
    artist: &str,
    duration_ms: i64,
    max_per_source: usize,
    cancel_gen: &AtomicU64,
    expected_gen: u64,
) -> Vec<LyricCandidate> {
    search_online_lyrics_cancellable_pref(
        title,
        artist,
        duration_ms,
        max_per_source,
        cancel_gen,
        expected_gen,
        true,
    )
}

pub fn search_online_lyrics_cancellable_pref(
    title: &str,
    artist: &str,
    duration_ms: i64,
    max_per_source: usize,
    cancel_gen: &AtomicU64,
    expected_gen: u64,
    prefer_karaoke: bool,
) -> Vec<LyricCandidate> {
    crate::helper_sources::search_aggregated_cancellable_pref(
        title,
        artist,
        duration_ms,
        max_per_source,
        cancel_gen,
        expected_gen,
        prefer_karaoke,
    )
}

// ---------------------------------------------------------------------------
// Netease Cloud Music (linuxapi AES-128-ECB)
// ---------------------------------------------------------------------------

pub(crate) fn netease_linuxapi_post(inner_url: &str, params_json: serde_json::Value) -> Result<String, String> {
    let payload = serde_json::json!({
        "method": "POST",
        "url": inner_url,
        "params": params_json,
    });
    let text = payload.to_string();
    let plain = text.as_bytes();
    let mut buf = vec![0u8; plain.len() + 16];
    buf[..plain.len()].copy_from_slice(plain);
    let ct = Aes128EcbEnc::new(NETEASE_LINUXAPI_KEY.into())
        .encrypt_padded_mut::<Pkcs7>(&mut buf, plain.len())
        .map_err(|e| format!("AES encrypt failed: {:?}", e))?;

    let mut hex_str = String::with_capacity(ct.len() * 2);
    for b in ct {
        hex_str.push_str(&format!("{:02X}", b));
    }

    let body = format!("eparams={}", url_encode(&hex_str));
    let headers = [
        ("Referer", "https://music.163.com"),
        ("User-Agent", "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 Chrome/120.0.0.0 Safari/537.36"),
    ];
    http_post_form("https://music.163.com/api/linux/forward", &headers, &body)
}

pub(crate) fn fetch_netease_yrc_by_id(song_id: &str) -> Option<LyricDocument> {
    let id_num: i64 = song_id.trim().parse().ok()?;
    let resp = netease_linuxapi_post(
        "https://music.163.com/api/song/lyric",
        serde_json::json!({
            "id": id_num,
            "lv": -1,
            "kv": -1,
            "tv": -1,
            "rv": -1,
            "yv": -1,
            "ytv": -1,
            "yrv": -1,
        }),
    )
    .ok()?;
    let lval = serde_json::from_str::<serde_json::Value>(&resp).ok()?;
    let yrc = lval.pointer("/yrc/lyric").and_then(|v| v.as_str()).unwrap_or("");
    if yrc.trim().is_empty() {
        return None;
    }
    let ytlrc = lval.pointer("/ytlrc/lyric").and_then(|v| v.as_str());
    let yromalrc = lval.pointer("/yromalrc/lyric").and_then(|v| v.as_str());
    let lrc = lval.pointer("/lrc/lyric").and_then(|v| v.as_str()).unwrap_or("");
    let tlyric = lval.pointer("/tlyric/lyric").and_then(|v| v.as_str());
    let romalrc = lval.pointer("/romalrc/lyric").and_then(|v| v.as_str());
    let doc = parse_netease_yrc_multi(yrc, ytlrc, yromalrc, lrc, tlyric, romalrc);
    if doc.lines.is_empty() || !doc.has_karaoke {
        None
    } else {
        Some(doc)
    }
}

fn search_netease(
    title: &str,
    artist: &str,
    target_duration_ms: i64,
    limit: usize,
    cancelled: &dyn Fn() -> bool,
) -> Vec<LyricCandidate> {
    if cancelled() {
        return Vec::new();
    }
    let clean_t = normalize_query_text(title);
    let clean_a = normalize_query_text(artist);
    let keyword = if clean_a.is_empty() {
        clean_t.clone()
    } else {
        format!("{} {}", clean_t, clean_a)
    };

    let Ok(search_resp) = netease_linuxapi_post(
        "https://music.163.com/api/search/get",
        serde_json::json!({
            "s": keyword,
            "type": 1,
            "limit": 8,
            "offset": 0,
        }),
    ) else {
        return Vec::new();
    };
    if cancelled() {
        return Vec::new();
    }

    let Ok(val) = serde_json::from_str::<serde_json::Value>(&search_resp) else {
        return Vec::new();
    };
    let Some(songs) = val.pointer("/result/songs").and_then(|s| s.as_array()) else {
        return Vec::new();
    };

    struct Hit {
        id: i64,
        title: String,
        artist: String,
        album: String,
        duration_ms: i64,
        pre_score: i32,
    }

    let mut hits: Vec<Hit> = songs
        .iter()
        .filter_map(|s| {
            let id = s.get("id")?.as_i64()?;
            let name = s.get("name")?.as_str()?.to_string();
            let artists = s
                .get("artists")
                .and_then(|a| a.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.get("name").and_then(|n| n.as_str()))
                        .collect::<Vec<_>>()
                        .join(" / ")
                })
                .unwrap_or_default();
            let album = s
                .pointer("/album/name")
                .and_then(|a| a.as_str())
                .unwrap_or("")
                .to_string();
            let dur = s.get("duration").and_then(|d| d.as_i64()).unwrap_or(0);
            let pre_score = score_candidate(title, artist, target_duration_ms, &name, &artists, dur, false, false, true, false);
            Some(Hit {
                id,
                title: name,
                artist: artists,
                album,
                duration_ms: dur,
                pre_score,
            })
        })
        .collect();

    hits.sort_by(|a, b| b.pre_score.cmp(&a.pre_score));
    hits.truncate(limit);

    let mut results = Vec::new();
    for hit in hits {
        if cancelled() {
            break;
        }
        let Ok(lyr_resp) = netease_linuxapi_post(
            "https://music.163.com/api/song/lyric",
            serde_json::json!({
                "id": hit.id,
                "lv": -1,
                "kv": -1,
                "tv": -1,
                "rv": -1,
                "yv": -1,
                "ytv": -1,
                "yrv": -1,
            }),
        ) else {
            continue;
        };

        let Ok(lval) = serde_json::from_str::<serde_json::Value>(&lyr_resp) else {
            continue;
        };

        let pure_music = lval.get("pureMusic").and_then(|v| v.as_bool()).unwrap_or(false);
        let yrc = lval.pointer("/yrc/lyric").and_then(|v| v.as_str()).unwrap_or("");
        let ytlrc = lval.pointer("/ytlrc/lyric").and_then(|v| v.as_str());
        let yromalrc = lval.pointer("/yromalrc/lyric").and_then(|v| v.as_str());
        let lrc = lval.pointer("/lrc/lyric").and_then(|v| v.as_str()).unwrap_or("");
        let tlyric = lval.pointer("/tlyric/lyric").and_then(|v| v.as_str());
        let romalrc = lval.pointer("/romalrc/lyric").and_then(|v| v.as_str());

        let mut doc = if !yrc.trim().is_empty() {
            parse_netease_yrc_multi(yrc, ytlrc, yromalrc, lrc, tlyric, romalrc)
        } else if !lrc.trim().is_empty() {
            merge_lrc_multi(lrc, tlyric, romalrc, LyricSourceKind::Netease)
        } else if pure_music {
            LyricDocument {
                source: LyricSourceKind::Netease,
                title: hit.title.clone(),
                artist: hit.artist.clone(),
                album: hit.album.clone(),
                is_instrumental: true,
                ..Default::default()
            }
        } else {
            continue;
        };
        if pure_music {
            doc.is_instrumental = true;
        }

        if doc.lines.is_empty() && !doc.is_instrumental {
            continue;
        }

        let has_trans = doc.lines.iter().any(|l| l.translation.is_some());
        let has_roma = doc.lines.iter().any(|l| l.romanization.is_some());
        let score = score_candidate(
            title,
            artist,
            target_duration_ms,
            &hit.title,
            &hit.artist,
            hit.duration_ms,
            has_trans,
            doc.has_karaoke,
            doc.is_synced,
            doc.is_instrumental,
        );
        let raw_lrc = doc.raw_lrc.clone();
        results.push(LyricCandidate {
            id: format!("netease:{}", hit.id),
            source: LyricSourceKind::Netease,
            title: hit.title,
            artist: hit.artist,
            album: hit.album,
            duration_ms: hit.duration_ms,
            score,
            has_translation: has_trans,
            has_romanization: has_roma,
            has_karaoke: doc.has_karaoke,
            raw_lrc,
            doc,
        });
    }

    results
}

// ---------------------------------------------------------------------------
// QQ Music
// ---------------------------------------------------------------------------

fn search_qq(
    title: &str,
    artist: &str,
    target_duration_ms: i64,
    limit: usize,
    cancelled: &dyn Fn() -> bool,
) -> Vec<LyricCandidate> {
    if cancelled() {
        return Vec::new();
    }
    let clean_t = normalize_query_text(title);
    let clean_a = normalize_query_text(artist);
    let search_url = format!(
        "https://c.y.qq.com/lyric/fcgi-bin/fcg_search_pc_lrc.fcg?SONGNAME={}&SINGERNAME={}&TYPE=2&RANGE_MIN=1&RANGE_MAX=10",
        url_encode(&clean_t),
        url_encode(&clean_a),
    );
    let headers = [("Referer", "https://y.qq.com")];
    let Ok(xml_body) = http_get(&search_url, &headers) else {
        return Vec::new();
    };
    if cancelled() {
        return Vec::new();
    }

    let songs = parse_qq_search_xml(&xml_body);
    if songs.is_empty() {
        return Vec::new();
    }

    struct QqHit {
        id: String,
        title: String,
        artist: String,
        album: String,
        pre_score: i32,
    }

    let mut ranked: Vec<QqHit> = songs
        .into_iter()
        .map(|(id, t, a, al)| {
            let t = decode_html_entities(&t);
            let a = decode_html_entities(&a);
            let al = decode_html_entities(&al);
            let pre_score = score_candidate(title, artist, target_duration_ms, &t, &a, 0, false, false, true, false);
            QqHit { id, title: t, artist: a, album: al, pre_score }
        })
        .collect();
    ranked.sort_by(|a, b| b.pre_score.cmp(&a.pre_score));
    ranked.truncate(limit);

    let mut results = Vec::new();
    for hit in ranked {
        if cancelled() {
            break;
        }
        let info_url = format!(
            "https://c.y.qq.com/v8/fcg-bin/fcg_play_single_song.fcg?format=json&tpl=yqq_song_detail&songid={}",
            hit.id
        );
        let Ok(song_json) = http_get(&info_url, &[("Referer", "https://c.y.qq.com/")]) else {
            continue;
        };
        if cancelled() {
            break;
        }
        let Ok(sval) = serde_json::from_str::<serde_json::Value>(&song_json) else {
            continue;
        };
        let Some(first_song) = sval.get("data").and_then(|d| d.as_array()).and_then(|a| a.first()) else {
            continue;
        };
        let Some(songmid) = first_song.get("mid").and_then(|m| m.as_str()) else {
            continue;
        };
        let dur_ms = first_song
            .get("interval")
            .and_then(|v| v.as_i64())
            .unwrap_or(0)
            * 1000;

        let lyr_url = format!(
            "https://c.y.qq.com/lyric/fcgi-bin/fcg_query_lyric_new.fcg?songmid={}&g_tk=5381&loginUin=0&hostUin=0&inCharset=utf8&outCharset=utf8&notice=0&platform=yqq&needNewCode=1&format=json",
            url_encode(songmid)
        );
        let Ok(lyr_json) = http_get(&lyr_url, &[("Referer", "https://c.y.qq.com/")]) else {
            continue;
        };
        let Ok(lval) = serde_json::from_str::<serde_json::Value>(&lyr_json) else {
            continue;
        };

        let b64_lyr = lval.get("lyric").and_then(|v| v.as_str()).unwrap_or("");
        if b64_lyr.is_empty() {
            continue;
        }
        let Ok(lyr_bytes) = BASE64.decode(b64_lyr) else {
            continue;
        };
        let orig_lrc = decode_html_entities(&String::from_utf8_lossy(&lyr_bytes));

        let trans_lrc = lval
            .get("trans")
            .and_then(|v| v.as_str())
            .and_then(|b| BASE64.decode(b).ok())
            .map(|bytes| decode_html_entities(&String::from_utf8_lossy(&bytes)));

        let doc = merge_lrc_and_translation(&orig_lrc, trans_lrc.as_deref(), LyricSourceKind::QQMusic);
        if doc.lines.is_empty() && !doc.is_instrumental {
            continue;
        }

        let has_trans = doc.lines.iter().any(|l| l.translation.is_some());
        let has_roma = doc.lines.iter().any(|l| l.romanization.is_some());
        let score = score_candidate(
            title,
            artist,
            target_duration_ms,
            &hit.title,
            &hit.artist,
            dur_ms,
            has_trans,
            doc.has_karaoke,
            doc.is_synced,
            doc.is_instrumental,
        );
        let raw_lrc = doc.raw_lrc.clone();
        results.push(LyricCandidate {
            id: format!("qq:{}", songmid),
            source: LyricSourceKind::QQMusic,
            title: hit.title,
            artist: hit.artist,
            album: hit.album,
            duration_ms: dur_ms,
            score,
            has_translation: has_trans,
            has_romanization: has_roma,
            has_karaoke: doc.has_karaoke,
            raw_lrc,
            doc,
        });
    }

    results
}

fn parse_qq_search_xml(xml: &str) -> Vec<(String, String, String, String)> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    let mut out = Vec::new();

    let mut cur_id: Option<String> = None;
    let mut cur_name = String::new();
    let mut cur_singer = String::new();
    let mut cur_album = String::new();
    let mut active_tag: Option<String> = None;

    while let Ok(ev) = reader.read_event_into(&mut buf) {
        match ev {
            Event::Start(ref e) => {
                let tag = String::from_utf8_lossy(e.name().as_ref()).to_ascii_lowercase();
                if tag == "songinfo" {
                    cur_id = None;
                    cur_name.clear();
                    cur_singer.clear();
                    cur_album.clear();
                    for attr in e.attributes().flatten() {
                        if attr.key.as_ref() == b"id" {
                            if let Ok(v) = attr.decode_and_unescape_value(reader.decoder()) {
                                cur_id = Some(v.into_owned());
                            }
                        }
                    }
                } else if cur_id.is_some() {
                    active_tag = Some(tag);
                }
            }
            Event::CData(ref e) => {
                if let Some(ref tag) = active_tag {
                    let text = String::from_utf8_lossy(e.as_ref()).into_owned();
                    let decoded = percent_encoding::percent_decode_str(&text)
                        .decode_utf8_lossy()
                        .into_owned();
                    match tag.as_str() {
                        "name" => cur_name = decoded,
                        "singername" => cur_singer = decoded,
                        "albumname" => cur_album = decoded,
                        _ => {}
                    }
                }
            }
            Event::Text(ref e) => {
                if let Some(ref tag) = active_tag {
                    if let Ok(text) = e.unescape() {
                        let decoded = percent_encoding::percent_decode_str(&text)
                            .decode_utf8_lossy()
                            .into_owned();
                        match tag.as_str() {
                            "name" => cur_name = decoded,
                            "singername" => cur_singer = decoded,
                            "albumname" => cur_album = decoded,
                            _ => {}
                        }
                    }
                }
            }
            Event::End(ref e) => {
                let tag = String::from_utf8_lossy(e.name().as_ref()).to_ascii_lowercase();
                if tag == "songinfo" {
                    if let Some(id) = cur_id.take() {
                        if !cur_name.is_empty() {
                            out.push((id, cur_name.clone(), cur_singer.clone(), cur_album.clone()));
                        }
                    }
                } else {
                    active_tag = None;
                }
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }

    out
}

// ---------------------------------------------------------------------------
// Kugou (KRC word-by-word + translation)
// ---------------------------------------------------------------------------

pub(crate) fn search_kugou(
    title: &str,
    artist: &str,
    target_duration_ms: i64,
    limit: usize,
    cancelled: &dyn Fn() -> bool,
) -> Vec<LyricCandidate> {
    search_kugou_pref(title, artist, target_duration_ms, limit, cancelled, true)
}

pub(crate) fn search_kugou_pref(
    title: &str,
    artist: &str,
    target_duration_ms: i64,
    limit: usize,
    cancelled: &dyn Fn() -> bool,
    prefer_karaoke: bool,
) -> Vec<LyricCandidate> {
    if cancelled() {
        return Vec::new();
    }
    let clean_t = normalize_query_text(title);
    let clean_a = normalize_query_text(artist);
    let keyword = if clean_a.is_empty() {
        clean_t.clone()
    } else {
        format!("{}-{}", clean_a, clean_t)
    };
    let dur_param = if target_duration_ms > 0 {
        target_duration_ms
    } else {
        0
    };

    let search_url = format!(
        "https://lyrics.kugou.com/search?ver=1&man=yes&client=pc&keyword={}&duration={}&hash=",
        url_encode(&keyword),
        dur_param
    );
    let Ok(resp) = http_get(&search_url, &[]) else {
        return Vec::new();
    };
    if cancelled() {
        return Vec::new();
    }
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&resp) else {
        return Vec::new();
    };
    let Some(cands) = val.get("candidates").and_then(|c| c.as_array()) else {
        return Vec::new();
    };

    struct KgHit {
        id: String,
        key: String,
        title: String,
        artist: String,
        duration_ms: i64,
        pre_score: i32,
    }

    let mut hits: Vec<KgHit> = cands
        .iter()
        .filter_map(|c| {
            let id = c.get("id")?.as_str()?.to_string();
            let key = c.get("accesskey")?.as_str()?.to_string();
            let song = c.get("song").and_then(|s| s.as_str()).unwrap_or("").to_string();
            let singer = c.get("singer").and_then(|s| s.as_str()).unwrap_or("").to_string();
            let dur = c.get("duration").and_then(|d| d.as_i64()).unwrap_or(0);
            let pre_score = score_candidate(title, artist, target_duration_ms, &song, &singer, dur, false, true, true, false);
            Some(KgHit { id, key, title: song, artist: singer, duration_ms: dur, pre_score })
        })
        .collect();

    hits.sort_by(|a, b| b.pre_score.cmp(&a.pre_score));
    let fetch_lim = if prefer_karaoke { limit.max(3).min(5) } else { limit.max(1) };
    hits.truncate(fetch_lim);

    let mut results = Vec::new();
    for hit in hits {
        if cancelled() {
            break;
        }
        let dl_url = format!(
            "https://lyrics.kugou.com/download?ver=1&client=pc&id={}&accesskey={}&fmt=krc&charset=utf8",
            url_encode(&hit.id),
            url_encode(&hit.key)
        );
        let Ok(dl_resp) = http_get(&dl_url, &[]) else {
            continue;
        };
        let Ok(dval) = serde_json::from_str::<serde_json::Value>(&dl_resp) else {
            continue;
        };
        let Some(content) = dval.get("content").and_then(|c| c.as_str()) else {
            continue;
        };
        let Some(doc) = decode_kugou_krc(content) else {
            continue;
        };

        let has_trans = doc.lines.iter().any(|l| l.translation.is_some());
        let has_roma = doc.lines.iter().any(|l| l.romanization.is_some());
        let score = score_candidate_with_pref(
            title,
            artist,
            target_duration_ms,
            &hit.title,
            &hit.artist,
            hit.duration_ms,
            has_trans,
            doc.has_karaoke,
            doc.is_synced,
            doc.is_instrumental,
            Some(&LyricSourceKind::Kugou),
            prefer_karaoke,
        );
        let raw_lrc = doc.raw_lrc.clone();
        results.push(LyricCandidate {
            id: format!("kugou:{}", hit.id),
            source: LyricSourceKind::Kugou,
            title: hit.title,
            artist: hit.artist,
            album: String::new(),
            duration_ms: hit.duration_ms,
            score,
            has_translation: has_trans,
            has_romanization: has_roma,
            has_karaoke: doc.has_karaoke,
            raw_lrc,
            doc,
        });
    }

    results
}

// ---------------------------------------------------------------------------
// LRCLIB (High-coverage international & lossless synced lyrics fallback)
// ---------------------------------------------------------------------------

fn search_lrclib(
    title: &str,
    artist: &str,
    target_duration_ms: i64,
    limit: usize,
    cancelled: &dyn Fn() -> bool,
) -> Vec<LyricCandidate> {
    if cancelled() {
        return Vec::new();
    }
    let clean_t = normalize_query_text(title);
    let clean_a = normalize_query_text(artist);
    if clean_t.is_empty() {
        return Vec::new();
    }
    let url = if clean_a.is_empty() {
        format!("https://lrclib.net/api/search?track_name={}", url_encode(&clean_t))
    } else {
        format!(
            "https://lrclib.net/api/search?track_name={}&artist_name={}",
            url_encode(&clean_t),
            url_encode(&clean_a)
        )
    };
    let Ok(resp) = http_get(&url, &[("Accept", "application/json")]) else {
        return Vec::new();
    };
    if cancelled() {
        return Vec::new();
    }
    let Ok(arr) = serde_json::from_str::<Vec<serde_json::Value>>(&resp) else {
        return Vec::new();
    };

    let mut results = Vec::new();
    for item in arr.into_iter().take(limit * 2) {
        let id = item.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
        let name = item.get("trackName").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let singer = item.get("artistName").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let album = item.get("albumName").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let dur_ms = item
            .get("duration")
            .and_then(|v| v.as_f64())
            .map(|s| (s * 1000.0).round() as i64)
            .unwrap_or(0);
        let instrumental = item.get("instrumental").and_then(|v| v.as_bool()).unwrap_or(false);
        let synced = item.get("syncedLyrics").and_then(|v| v.as_str()).unwrap_or("");
        let plain = item.get("plainLyrics").and_then(|v| v.as_str()).unwrap_or("");

        let mut doc = if !synced.trim().is_empty() {
            parse_lrc(synced, LyricSourceKind::Lrclib)
        } else if instrumental {
            LyricDocument {
                source: LyricSourceKind::Lrclib,
                title: name.clone(),
                artist: singer.clone(),
                album: album.clone(),
                is_instrumental: true,
                ..Default::default()
            }
        } else if !plain.trim().is_empty() {
            parse_lrc(plain, LyricSourceKind::Lrclib)
        } else {
            continue;
        };
        if instrumental {
            doc.is_instrumental = true;
        }
        if doc.lines.is_empty() && !doc.is_instrumental {
            continue;
        }
        let has_trans = doc.lines.iter().any(|l| l.translation.is_some());
        let has_roma = doc.lines.iter().any(|l| l.romanization.is_some());
        let score = score_candidate(
            title,
            artist,
            target_duration_ms,
            &name,
            &singer,
            dur_ms,
            has_trans,
            doc.has_karaoke,
            doc.is_synced,
            doc.is_instrumental,
        );
        let raw_lrc = doc.raw_lrc.clone();
        results.push(LyricCandidate {
            id: format!("lrclib:{}", id),
            source: LyricSourceKind::Lrclib,
            title: name,
            artist: singer,
            album,
            duration_ms: dur_ms,
            score,
            has_translation: has_trans,
            has_romanization: has_roma,
            has_karaoke: doc.has_karaoke,
            raw_lrc,
            doc,
        });
        if results.len() >= limit {
            break;
        }
    }
    results
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_normalize_traditional_and_scoring() {
        assert_eq!(normalize_query_text("晴天 (Live) [伴奏]"), "晴天");
        assert_eq!(normalize_query_text("Lemon（TV Size）"), "Lemon");
        assert_eq!(normalize_query_text("[Intro]"), "Intro");

        let exact = score_candidate("晴天", "周杰伦", 269000, "晴天", "周杰伦", 269000, true, true, true, false);
        let trad = score_candidate("晴天", "周杰倫", 269000, "晴天", "周杰伦", 269000, false, false, true, false);
        let wrong_same_dur = score_candidate("晴天", "周杰伦", 269000, "Totally Wrong Song", "Other Artist", 269000, true, true, true, false);
        assert!(trad >= 95);
        assert!(wrong_same_dur < 30);
        assert!(exact > wrong_same_dur + 70);

        let pure_inst = score_candidate("Intro", "Artist", 90000, "Intro", "Artist", 90000, false, false, false, true);
        assert!(pure_inst >= 95);

        // Matched karaoke should clearly beat matched line-only synced LRC with translation
        let matched_lrc = score_candidate_with_pref(
            "晴天", "周杰伦", 269000, "晴天", "周杰伦", 269000, true, false, true, false, Some(&LyricSourceKind::Netease), true,
        );
        let matched_yrc = score_candidate_with_pref(
            "晴天", "周杰伦", 269000, "晴天", "周杰伦", 269000, false, true, true, false, Some(&LyricSourceKind::Netease), true,
        );
        let matched_ttml = score_candidate_with_pref(
            "晴天", "周杰伦", 269000, "晴天", "周杰伦", 269000, false, true, true, false, Some(&LyricSourceKind::Ttml), true,
        );
        assert!(matched_yrc > matched_lrc);
        assert!(matched_ttml > matched_yrc);

        // Wrong-title karaoke must NOT receive karaoke bonus and must stay below genuine LRC
        let wrong_karaoke = score_candidate_with_pref(
            "晴天", "周杰伦", 269000, "完全无关的歌", "周杰伦", 269000, true, true, true, false, Some(&LyricSourceKind::Ttml), true,
        );
        assert!(wrong_karaoke < matched_lrc);
    }

    #[test]
    fn test_parse_qq_search_xml() {
        let xml = r#"<?xml version="1.0" encoding="utf-8"?><root><songinfo id="12345"><name><![CDATA[%E6%99%B4%E5%A4%A9]]></name><singername><![CDATA[%E5%91%A8%E6%9D%B0%E4%BC%A6]]></singername><albumname><![CDATA[%E5%8F%B6%E6%83%A0%E7%BE%8E]]></albumname></songinfo></root>"#;
        let parsed = parse_qq_search_xml(xml);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].0, "12345");
        assert_eq!(parsed[0].1, "晴天");
        assert_eq!(parsed[0].2, "周杰伦");
        assert_eq!(parsed[0].3, "叶惠美");
    }
}
