use crate::types::{LyricDocument, LyricLine, LyricSourceKind, WordSpan};
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use flate2::read::ZlibDecoder;
use quick_xml::events::Event;
use quick_xml::Reader;
use std::io::Read;

const KRC_MAGIC: &[u8; 4] = b"krc1";
const KRC_XOR_KEY: [u8; 16] = [
    0x40, 0x47, 0x61, 0x77, 0x5e, 0x32, 0x74, 0x47,
    0x51, 0x36, 0x31, 0x2d, 0xce, 0xd2, 0x6e, 0x69,
];

/// Decode HTML named and numeric entities commonly returned by QQ Music lyrics.
pub fn decode_html_entities(input: &str) -> String {
    if !input.contains('&') {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp..];
        if let Some(semi) = after[..after.len().min(12)].find(';') {
            let entity = &after[1..semi];
            let replacement = if let Some(hex) = entity.strip_prefix("#x").or_else(|| entity.strip_prefix("#X")) {
                u32::from_str_radix(hex, 16).ok().and_then(char::from_u32)
            } else if let Some(dec) = entity.strip_prefix('#') {
                dec.parse::<u32>().ok().and_then(char::from_u32)
            } else {
                match entity {
                    "apos" => Some('\''),
                    "quot" => Some('"'),
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "nbsp" => Some(' '),
                    _ => None,
                }
            };
            if let Some(ch) = replacement {
                out.push(ch);
                rest = &after[semi + 1..];
                continue;
            }
        }
        out.push('&');
        rest = &after[1..];
    }
    out.push_str(rest);
    out
}

/// Extract clean text from Netease inline JSON credit rows such as `{"c":[{"tx":"作词 : ..."}]}`.
fn extract_netease_json_text(line: &str) -> Option<String> {
    let t = line.trim();
    if !t.starts_with('{') || !t.ends_with('}') {
        return None;
    }
    let Ok(val) = serde_json::from_str::<serde_json::Value>(t) else {
        return None;
    };
    let arr = val.get("c").and_then(|v| v.as_array())?;
    let mut joined = String::new();
    for item in arr {
        if let Some(tx) = item.get("tx").and_then(|s| s.as_str()) {
            joined.push_str(tx);
        }
    }
    Some(joined.trim().to_string())
}

/// Parse `[mm:ss.xx]` or `[hh:mm:ss.xxx]` or `[mm:ss]` into milliseconds.
pub fn parse_timestamp_str(s: &str) -> Option<i64> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }

    let parts: Vec<&str> = s.split(':').collect();
    match parts.len() {
        2 => {
            let mins: i64 = parts[0].trim().parse().ok()?;
            let (sec_str, frac_str) = split_sec_frac(parts[1])?;
            let secs: i64 = sec_str.parse().ok()?;
            let ms = parse_frac_ms(frac_str)?;
            Some(mins * 60_000 + secs * 1_000 + ms)
        }
        3 => {
            let a: i64 = parts[0].trim().parse().ok()?;
            let b: i64 = parts[1].trim().parse().ok()?;
            if let Some(dot_pos) = parts[2].find('.') {
                let secs: i64 = parts[2][..dot_pos].trim().parse().ok()?;
                let ms = parse_frac_ms(&parts[2][dot_pos + 1..])?;
                Some(a * 3_600_000 + b * 60_000 + secs * 1_000 + ms)
            } else {
                let cs = parse_frac_ms(parts[2].trim())?;
                Some(a * 60_000 + b * 1_000 + cs)
            }
        }
        _ => None,
    }
}

fn split_sec_frac(s: &str) -> Option<(&str, &str)> {
    let s = s.trim();
    if let Some(dot) = s.find('.') {
        Some((&s[..dot], &s[dot + 1..]))
    } else {
        Some((s, ""))
    }
}

fn parse_frac_ms(frac: &str) -> Option<i64> {
    let f = frac.trim();
    if f.is_empty() {
        return Some(0);
    }
    let digits: String = f.chars().take(3).collect();
    if !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let val: i64 = digits.parse().ok()?;
    match digits.len() {
        1 => Some(val * 100),
        2 => Some(val * 10),
        3 => Some(val),
        _ => Some(0),
    }
}

pub fn format_lrc_time(ms: i64) -> String {
    let ms = ms.max(0);
    let mins = ms / 60_000;
    let secs = (ms % 60_000) / 1_000;
    let cs = (ms % 1_000) / 10;
    format!("{:02}:{:02}.{:02}", mins, secs, cs)
}

#[derive(Clone)]
struct RawEntry {
    ts: i64,
    text: Option<String>, // None = explicit empty timestamp delimiter
    words: Vec<WordSpan>,
}

/// Parse LRC (including Enhanced LRC `<mm:ss.xx>`) and merge stacked/same-timestamp translations.
pub fn parse_lrc(raw: &str, source: LyricSourceKind) -> LyricDocument {
    let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
    let mut doc = LyricDocument {
        source,
        raw_lrc: raw.to_string(),
        ..Default::default()
    };

    let mut entries: Vec<RawEntry> = Vec::new();
    let mut plain_lines: Vec<String> = Vec::new();

    for line in normalized.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        // Bare Netease JSON metadata object without [mm:ss.xx]
        if trimmed.starts_with('{') && trimmed.ends_with('}') {
            if let Some(extracted) = extract_netease_json_text(trimmed) {
                if !extracted.is_empty() {
                    plain_lines.push(extracted);
                }
            }
            continue;
        }

        let mut cursor = 0usize;
        let mut timestamps: Vec<i64> = Vec::new();
        let bytes = trimmed.as_bytes();
        let mut is_meta = false;

        loop {
            while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
                cursor += 1;
            }
            if cursor >= bytes.len() || bytes[cursor] != b'[' {
                break;
            }
            if let Some(rel_end) = trimmed[cursor + 1..].find(']') {
                let tag = &trimmed[cursor + 1..cursor + 1 + rel_end];
                if let Some(ts) = parse_timestamp_str(tag) {
                    timestamps.push(ts);
                    cursor = cursor + 1 + rel_end + 1;
                    continue;
                } else if timestamps.is_empty() {
                    if let Some((k, v)) = tag.split_once(':') {
                        let key_l = k.trim().to_ascii_lowercase();
                        let val = v.trim();
                        match key_l.as_str() {
                            "ti" => doc.title = val.to_string(),
                            "ar" => doc.artist = val.to_string(),
                            "al" => doc.album = val.to_string(),
                            "offset" => {
                                if let Ok(off) = val.parse::<i64>() {
                                    doc.file_offset_ms = off;
                                }
                            }
                            _ => {}
                        }
                        is_meta = true;
                    }
                    break;
                } else {
                    break;
                }
            } else {
                break;
            }
        }

        if is_meta && timestamps.is_empty() {
            continue;
        }

        if timestamps.is_empty() {
            plain_lines.push(trimmed.to_string());
            continue;
        }

        let raw_body = trimmed[cursor..].trim();
        // Convert or drop Netease inline JSON line inside timed LRC
        if raw_body.starts_with('{') && raw_body.ends_with('}') {
            if let Some(extracted) = extract_netease_json_text(raw_body) {
                for ts in timestamps {
                    entries.push(RawEntry {
                        ts,
                        text: if extracted.is_empty() { None } else { Some(extracted.clone()) },
                        words: Vec::new(),
                    });
                }
            }
            continue;
        }

        if raw_body.is_empty() || raw_body == "//" {
            for ts in timestamps {
                entries.push(RawEntry {
                    ts,
                    text: None,
                    words: Vec::new(),
                });
            }
            continue;
        }

        for ts in timestamps {
            let (plain_text, words) = parse_inline_karaoke(raw_body, ts);
            if plain_text.trim().is_empty() || plain_text.trim() == "//" {
                entries.push(RawEntry {
                    ts,
                    text: None,
                    words: Vec::new(),
                });
            } else {
                entries.push(RawEntry {
                    ts,
                    text: Some(plain_text),
                    words,
                });
            }
        }
    }

    let has_text_entries = entries.iter().any(|e| e.text.is_some());
    if has_text_entries {
        // Real lyrics sort strictly before empty clear delimiters at equal timestamps
        entries.sort_by_key(|e| (e.ts, e.text.is_none()));
        let (mut lines, clear_caps) = merge_bilingual_entries_with_clears(entries);
        finalize_line_endings_with_caps(&mut lines, &clear_caps);
        doc.lines = lines;
        doc.is_synced = true;
        doc.has_karaoke = doc.lines.iter().any(|l| !l.words.is_empty());
        doc.is_instrumental = detect_instrumental(&doc.lines);
        return doc;
    }

    if !plain_lines.is_empty() {
        doc.source = if doc.source == LyricSourceKind::None {
            LyricSourceKind::PlainText
        } else {
            doc.source
        };
        doc.is_synced = false;
        doc.lines = plain_lines
            .into_iter()
            .map(|text| LyricLine {
                time_ms: 0,
                end_ms: 0,
                text,
                translation: None,
                romanization: None,
                words: Vec::new(),
                is_bg: false,
                is_duet: false,
            })
            .collect();
        doc.is_instrumental = detect_instrumental(&doc.lines);
    }

    doc
}

pub fn detect_instrumental(lines: &[LyricLine]) -> bool {
    if lines.is_empty() || lines.len() > 3 {
        return false;
    }
    let joined: String = lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join(" ");
    let lower = joined.to_lowercase();
    lower.contains("纯音乐") || lower.contains("没有填词") || lower.contains("instrumental")
}

/// Merge separate original LRC, optional translation LRC, and optional romanization LRC.
pub fn merge_lrc_multi(
    orig_lrc: &str,
    trans_lrc: Option<&str>,
    roma_lrc: Option<&str>,
    source: LyricSourceKind,
) -> LyricDocument {
    let mut doc = parse_lrc(orig_lrc, source);
    if !doc.is_synced {
        return doc;
    }

    let mut modified = false;
    if let Some(trans_str) = trans_lrc {
        if !trans_str.trim().is_empty() {
            let trans_doc = parse_lrc(trans_str, LyricSourceKind::None);
            if trans_doc.is_synced && !trans_doc.lines.is_empty() {
                attach_secondary_to_doc(&mut doc, &trans_doc.lines, false);
                modified = true;
            }
        }
    }
    if let Some(roma_str) = roma_lrc {
        if !roma_str.trim().is_empty() {
            let roma_doc = parse_lrc(roma_str, LyricSourceKind::None);
            if roma_doc.is_synced && !roma_doc.lines.is_empty() {
                attach_secondary_to_doc(&mut doc, &roma_doc.lines, true);
                modified = true;
            }
        }
    }
    if modified {
        doc.raw_lrc = serialize_merged_lrc(&doc);
    }
    doc
}

/// Merge separate original LRC and translation LRC strings (e.g. Netease `lrc` + `tlyric`).
pub fn merge_lrc_and_translation(
    orig_lrc: &str,
    trans_lrc: Option<&str>,
    source: LyricSourceKind,
) -> LyricDocument {
    merge_lrc_multi(orig_lrc, trans_lrc, None, source)
}

/// Attach parsed translation or romanization lines onto a document by closest timestamp.
pub fn attach_secondary_lrc_to_doc(doc: &mut LyricDocument, sec_lines: &[LyricLine], is_roma: bool) {
    attach_secondary_to_doc(doc, sec_lines, is_roma);
}

fn attach_secondary_to_doc(doc: &mut LyricDocument, sec_lines: &[LyricLine], is_roma: bool) {
    for line in &mut doc.lines {
        if (!is_roma && line.translation.is_some()) || (is_roma && line.romanization.is_some()) {
            continue;
        }
        let mut best: Option<(i64, &str)> = None;
        for sl in sec_lines {
            let txt = sl.text.trim();
            if txt.is_empty() || txt == "//" {
                continue;
            }
            let diff = (sl.time_ms - line.time_ms).abs();
            if diff <= 65 && best.map_or(true, |(bd, _)| diff < bd) {
                best = Some((diff, txt));
            }
        }
        if let Some((_, txt)) = best {
            if txt != line.text.trim() {
                if is_roma {
                    line.romanization = Some(txt.to_string());
                } else {
                    line.translation = Some(txt.to_string());
                }
            }
        }
    }
}

/// Trim leading and trailing whitespace consistently from both `text` and `words` so UTF-16
/// character offsets stay synchronized for karaoke clipping.
fn trim_text_and_words(raw_text: &str, mut words: Vec<WordSpan>) -> (String, Vec<WordSpan>) {
    if words.is_empty() {
        return (raw_text.trim().to_string(), words);
    }
    while let Some(first) = words.first_mut() {
        let trimmed_start = first.text.trim_start();
        if trimmed_start.is_empty() {
            words.remove(0);
        } else {
            if trimmed_start.len() != first.text.len() {
                first.text = trimmed_start.to_string();
            }
            break;
        }
    }
    while let Some(last) = words.last_mut() {
        let trimmed_end = last.text.trim_end();
        if trimmed_end.is_empty() {
            words.pop();
        } else {
            if trimmed_end.len() != last.text.len() {
                last.text = trimmed_end.to_string();
            }
            break;
        }
    }
    let rebuilt: String = words.iter().map(|w| w.text.as_str()).collect();
    (rebuilt, words)
}

fn merge_bilingual_entries_with_clears(entries: Vec<RawEntry>) -> (Vec<LyricLine>, Vec<Option<i64>>) {
    let mut out: Vec<LyricLine> = Vec::with_capacity(entries.len());
    let mut clear_caps: Vec<Option<i64>> = Vec::with_capacity(entries.len());

    for entry in entries {
        let Some(raw_text) = entry.text else {
            // Explicit blank timestamp delimiter: cap previous line unless it occurred at same timestamp
            if let Some(last) = out.last() {
                if entry.ts > last.time_ms + 25 {
                    if let Some(last_cap) = clear_caps.last_mut() {
                        if last_cap.is_none() {
                            *last_cap = Some(entry.ts);
                        }
                    }
                }
            }
            continue;
        };

        let (cleaned, words) = trim_text_and_words(&raw_text, entry.words);
        if cleaned == "//" || cleaned.is_empty() {
            continue;
        }

        if let Some(last) = out.last_mut() {
            if (entry.ts - last.time_ms).abs() <= 20 && cleaned != last.text {
                if last.translation.is_none() {
                    if !words.is_empty() && last.words.is_empty() {
                        last.translation = Some(std::mem::replace(&mut last.text, cleaned));
                        last.words = words;
                    } else {
                        last.translation = Some(cleaned);
                    }
                    continue;
                } else if last.romanization.is_none()
                    && last.translation.as_deref() != Some(cleaned.as_str())
                {
                    last.romanization = Some(cleaned);
                    continue;
                }
            }
        }

        out.push(LyricLine {
            time_ms: entry.ts,
            end_ms: entry.ts + 5_000,
            text: cleaned,
            translation: None,
            romanization: None,
            words,
            is_bg: false,
            is_duet: false,
        });
        clear_caps.push(None);
    }

    (out, clear_caps)
}

fn finalize_line_endings_with_caps(lines: &mut [LyricLine], clear_caps: &[Option<i64>]) {
    let len = lines.len();
    for i in 0..len {
        let next_start = if i + 1 < len {
            lines[i + 1].time_ms.max(lines[i].time_ms + 200)
        } else {
            lines[i].time_ms + 5_000
        };

        let explicit_cap = clear_caps
            .get(i)
            .and_then(|c| *c)
            .filter(|&c| c > lines[i].time_ms + 200 && c < next_start);

        if let Some(last_word) = lines[i].words.last_mut() {
            if last_word.end_ms <= last_word.start_ms {
                last_word.end_ms = explicit_cap.unwrap_or(next_start);
            }
            lines[i].end_ms = last_word.end_ms.max(lines[i].time_ms + 200);
        } else if let Some(cap) = explicit_cap {
            lines[i].end_ms = cap;
        } else if next_start - lines[i].time_ms > 10_000 {
            // Standard LRC without explicit blank delimiter over a long instrumental gap:
            // bound vocal window heuristically so interlude dots trigger cleanly.
            let char_count = lines[i].text.chars().count() as i64;
            let est_dur = (char_count * 320).clamp(3_500, 8_000);
            let est_end = lines[i].time_ms + est_dur;
            if next_start - est_end > 4_500 {
                lines[i].end_ms = est_end;
            } else {
                lines[i].end_ms = next_start;
            }
        } else {
            lines[i].end_ms = next_start;
        }
    }
}

fn parse_inline_karaoke(body: &str, line_start_ms: i64) -> (String, Vec<WordSpan>) {
    if !body.contains('<') {
        return (body.to_string(), Vec::new());
    }

    let mut plain = String::new();
    let mut words: Vec<WordSpan> = Vec::new();
    let mut pos = 0usize;
    let mut cur_start = line_start_ms;
    let mut found_tag = false;

    while pos < body.len() {
        if let Some(rel_open) = body[pos..].find('<') {
            let chunk = &body[pos..pos + rel_open];
            let open_idx = pos + rel_open;
            if let Some(rel_close) = body[open_idx + 1..].find('>') {
                let tag = &body[open_idx + 1..open_idx + 1 + rel_close];
                if let Some(ts) = parse_timestamp_str(tag) {
                    found_tag = true;
                    if !chunk.is_empty() {
                        plain.push_str(chunk);
                        words.push(WordSpan {
                            start_ms: cur_start,
                            end_ms: ts.max(cur_start),
                            text: chunk.to_string(),
                        });
                    }
                    cur_start = ts;
                    pos = open_idx + 1 + rel_close + 1;
                    continue;
                }
            }
            plain.push_str(&body[pos..=open_idx]);
            pos = open_idx + 1;
        } else {
            let rest = &body[pos..];
            plain.push_str(rest);
            if found_tag && !rest.is_empty() {
                words.push(WordSpan {
                    start_ms: cur_start,
                    end_ms: cur_start,
                    text: rest.to_string(),
                });
            }
            break;
        }
    }

    if !found_tag {
        return (body.to_string(), Vec::new());
    }

    (plain, words)
}

/// Locate the next valid YRC timing tuple `(start,dur[,0])` without misparsing `(Yeah)` lyrics.
fn find_next_yrc_tuple(s: &str, start_from: usize) -> Option<(usize, usize, i64, i64)> {
    let mut pos = start_from;
    while pos < s.len() {
        let rel_open = s[pos..].find('(')?;
        let open_idx = pos + rel_open;
        let rel_close = s[open_idx + 1..].find(')')?;
        let close_idx = open_idx + 1 + rel_close;
        let inner = &s[open_idx + 1..close_idx];
        let mut parts = inner.split(',');
        if let (Some(p0), Some(p1)) = (parts.next(), parts.next()) {
            if let (Ok(ws), Ok(wd)) = (p0.trim().parse::<i64>(), p1.trim().parse::<i64>()) {
                let extra_ok = parts.all(|p| p.trim().parse::<i64>().is_ok());
                if extra_ok {
                    return Some((open_idx, close_idx + 1, ws, wd));
                }
            }
        }
        pos = open_idx + 1;
    }
    None
}

/// Parse Netease YRC format: `[start,dur](w_start,w_dur,0)word...` + optional ytlrc/yromalrc.
pub fn parse_netease_yrc_multi(
    yrc: &str,
    ytlrc: Option<&str>,
    yromalrc: Option<&str>,
    fallback_lrc: &str,
    fallback_trans: Option<&str>,
    fallback_roma: Option<&str>,
) -> LyricDocument {
    let mut lines: Vec<LyricLine> = Vec::new();

    for raw_line in yrc.replace("\r\n", "\n").lines() {
        let trimmed = raw_line.trim();
        if !trimmed.starts_with('[') || trimmed.starts_with('{') {
            continue;
        }
        let Some(end_bracket) = trimmed.find(']') else {
            continue;
        };
        let header = &trimmed[1..end_bracket];
        let Some((s_str, d_str)) = header.split_once(',') else {
            continue;
        };
        let (Ok(start_ms), Ok(dur_ms)) = (s_str.trim().parse::<i64>(), d_str.trim().parse::<i64>()) else {
            continue;
        };

        let rest = &trimmed[end_bracket + 1..];
        let mut full_text = String::new();
        let mut words: Vec<WordSpan> = Vec::new();

        let mut cur = find_next_yrc_tuple(rest, 0);
        while let Some((_open, after_tuple, ws, wd)) = cur {
            let next = find_next_yrc_tuple(rest, after_tuple);
            let word_end = next.map(|n| n.0).unwrap_or(rest.len());
            let word_text = &rest[after_tuple..word_end];
            if !word_text.is_empty() {
                full_text.push_str(word_text);
                words.push(WordSpan {
                    start_ms: ws,
                    end_ms: ws + wd.max(10),
                    text: word_text.to_string(),
                });
            }
            cur = next;
        }

        let (cleaned, cleaned_words) = trim_text_and_words(&full_text, words);
        if !cleaned.is_empty() {
            lines.push(LyricLine {
                time_ms: start_ms,
                end_ms: start_ms + dur_ms.max(200),
                text: cleaned,
                translation: None,
                romanization: None,
                words: cleaned_words,
                is_bg: false,
                is_duet: false,
            });
        }
    }

    if lines.is_empty() {
        return merge_lrc_multi(fallback_lrc, fallback_trans, fallback_roma, LyricSourceKind::Netease);
    }

    lines.sort_by_key(|l| l.time_ms);
    let is_inst = detect_instrumental(&lines);
    let mut doc = LyricDocument {
        source: LyricSourceKind::Netease,
        lines,
        is_synced: true,
        has_karaoke: true,
        is_instrumental: is_inst,
        ..Default::default()
    };

    if let Some(trans) = ytlrc.or(fallback_trans) {
        let tdoc = parse_lrc(trans, LyricSourceKind::None);
        if tdoc.is_synced {
            attach_secondary_to_doc(&mut doc, &tdoc.lines, false);
        }
    }
    if let Some(roma) = yromalrc.or(fallback_roma) {
        let rdoc = parse_lrc(roma, LyricSourceKind::None);
        if rdoc.is_synced {
            attach_secondary_to_doc(&mut doc, &rdoc.lines, true);
        }
    }
    doc.raw_lrc = serialize_merged_lrc(&doc);
    doc
}

pub fn parse_netease_yrc(yrc: &str, ytlrc: Option<&str>, fallback_lrc: &str, fallback_trans: Option<&str>) -> LyricDocument {
    parse_netease_yrc_multi(yrc, ytlrc, None, fallback_lrc, fallback_trans, None)
}

/// Decode Kugou base64 `.krc` payload (krc1 + XOR + zlib) including translation & romanization layers.
pub fn decode_kugou_krc(b64_content: &str) -> Option<LyricDocument> {
    let raw = BASE64.decode(b64_content.trim()).ok()?;
    if raw.len() <= KRC_MAGIC.len() || &raw[..4] != KRC_MAGIC {
        return None;
    }

    let decrypted: Vec<u8> = raw[4..]
        .iter()
        .enumerate()
        .map(|(i, b)| b ^ KRC_XOR_KEY[i % KRC_XOR_KEY.len()])
        .collect();

    let mut decoder = ZlibDecoder::new(&decrypted[..]);
    let mut krc_text = String::new();
    decoder.read_to_string(&mut krc_text).ok()?;
    let krc_text = krc_text.trim_start_matches('\u{feff}');

    let mut doc = LyricDocument {
        source: LyricSourceKind::Kugou,
        ..Default::default()
    };
    let mut trans_lines: Vec<String> = Vec::new();
    let mut roma_lines: Vec<String> = Vec::new();
    // Keep 1:1 row index correspondence with `lyricContent` even when blank timed lines exist
    let mut timed_rows: Vec<(i64, Option<LyricLine>)> = Vec::new();

    for raw_line in krc_text.replace("\r\n", "\n").lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || !trimmed.starts_with('[') {
            continue;
        }
        if let Some(inner) = trimmed.strip_prefix("[language:").and_then(|s| s.strip_suffix(']')) {
            if let Ok(lang_bytes) = BASE64.decode(inner.trim()) {
                if let Ok(val) = serde_json::from_slice::<serde_json::Value>(&lang_bytes) {
                    if let Some(arr) = val.get("content").and_then(|c| c.as_array()) {
                        for item in arr {
                            let ltype = item.get("type").and_then(|t| t.as_i64());
                            if ltype != Some(0) && ltype != Some(1) {
                                continue;
                            }
                            if let Some(larr) = item.get("lyricContent").and_then(|x| x.as_array()) {
                                let target = if ltype == Some(1) {
                                    &mut trans_lines
                                } else {
                                    &mut roma_lines
                                };
                                if !target.is_empty() {
                                    continue;
                                }
                                for row in larr {
                                    let joined = row
                                        .as_array()
                                        .map(|parts| {
                                            parts
                                                .iter()
                                                .filter_map(|p| p.as_str())
                                                .collect::<Vec<_>>()
                                                .join(" ")
                                        })
                                        .unwrap_or_default();
                                    target.push(joined.trim().to_string());
                                }
                            }
                        }
                    }
                }
            }
            continue;
        }

        if let Some(end_b) = trimmed.find(']') {
            if end_b <= 1 {
                continue;
            }
            let head = &trimmed[1..end_b];
            if let Some((s_str, d_str)) = head.split_once(',') {
                if let (Ok(start_ms), Ok(dur_ms)) = (s_str.trim().parse::<i64>(), d_str.trim().parse::<i64>()) {
                    let body = &trimmed[end_b + 1..];
                    let (raw_text, words) = parse_krc_words(body, start_ms);
                    let (line_text, cleaned_words) = trim_text_and_words(&raw_text, words);
                    if line_text.is_empty() {
                        timed_rows.push((start_ms, None));
                    } else {
                        timed_rows.push((
                            start_ms,
                            Some(LyricLine {
                                time_ms: start_ms,
                                end_ms: start_ms + dur_ms.max(200),
                                text: line_text,
                                translation: None,
                                romanization: None,
                                words: cleaned_words,
                                is_bg: false,
                                is_duet: false,
                            }),
                        ));
                    }
                    continue;
                }
            } else if let Some((k, v)) = head.split_once(':') {
                match k.trim().to_ascii_lowercase().as_str() {
                    "ti" => doc.title = v.trim().to_string(),
                    "ar" => doc.artist = v.trim().to_string(),
                    "al" => doc.album = v.trim().to_string(),
                    "offset" => {
                        if let Ok(off) = v.trim().parse::<i64>() {
                            doc.file_offset_ms = off;
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    for (idx, (row_ts, row_opt)) in timed_rows.into_iter().enumerate() {
        let Some(mut line) = row_opt else {
            if let Some(prev) = doc.lines.last_mut() {
                if row_ts > prev.time_ms + 200 && row_ts < prev.end_ms {
                    prev.end_ms = row_ts;
                }
            }
            continue;
        };
        if let Some(tr) = trans_lines.get(idx) {
            let t = tr.trim();
            if !t.is_empty() && t != "//" && t != line.text.trim() {
                line.translation = Some(t.to_string());
            }
        }
        if let Some(rm) = roma_lines.get(idx) {
            let r = rm.trim();
            if !r.is_empty() && r != "//" && r != line.text.trim() {
                line.romanization = Some(r.to_string());
            }
        }
        doc.lines.push(line);
    }

    if doc.lines.is_empty() {
        return None;
    }

    doc.is_synced = true;
    doc.has_karaoke = doc.lines.iter().any(|l| !l.words.is_empty());
    doc.is_instrumental = detect_instrumental(&doc.lines);
    doc.raw_lrc = serialize_merged_lrc(&doc);
    Some(doc)
}

fn parse_krc_words(body: &str, line_start_ms: i64) -> (String, Vec<WordSpan>) {
    let mut text = String::new();
    let mut words = Vec::new();
    let mut pos = 0usize;

    while let Some(rel_open) = body[pos..].find('<') {
        let open_idx = pos + rel_open;
        let Some(rel_close) = body[open_idx + 1..].find('>') else {
            break;
        };
        let close_idx = open_idx + 1 + rel_close;
        let tag = &body[open_idx + 1..close_idx];
        let after = &body[close_idx + 1..];
        let next_open = after.find('<').unwrap_or(after.len());
        let word_text = &after[..next_open];

        let parts: Vec<&str> = tag.split(',').collect();
        if parts.len() >= 2 {
            if let (Ok(off), Ok(dur)) = (parts[0].trim().parse::<i64>(), parts[1].trim().parse::<i64>()) {
                if !word_text.is_empty() {
                    text.push_str(word_text);
                    words.push(WordSpan {
                        start_ms: line_start_ms + off,
                        end_ms: line_start_ms + off + dur.max(10),
                        text: word_text.to_string(),
                    });
                }
            }
        }
        pos = close_idx + 1 + next_open;
    }

    if text.is_empty() && !body.contains('<') {
        text = body.to_string();
    }
    (text, words)
}

/// Produce a time-baked clone of `doc` (applying `total_offset = doc.file_offset_ms + user_offset_ms`).
pub fn bake_document_offset(doc: &LyricDocument, user_offset_ms: i64) -> LyricDocument {
    let total_offset = doc.file_offset_ms.saturating_add(user_offset_ms);
    if total_offset == 0 {
        return doc.clone();
    }
    let mut out = doc.clone();
    out.file_offset_ms = 0;
    for line in &mut out.lines {
        if out.is_synced {
            line.time_ms = (line.time_ms - total_offset).max(0);
            line.end_ms = (line.end_ms - total_offset).max(line.time_ms + 200);
            for w in &mut line.words {
                w.start_ms = (w.start_ms - total_offset).max(0);
                w.end_ms = (w.end_ms - total_offset).max(w.start_ms);
            }
        }
    }
    out.raw_lrc = serialize_merged_lrc(&out);
    out
}

/// Serialize `LyricDocument` into LRC (preserving translations, romanizations, and word tags).
pub fn serialize_merged_lrc(doc: &LyricDocument) -> String {
    serialize_lrc_options(doc, true)
}

/// Serialize `LyricDocument` into universal standard LRC without inline `<mm:ss.xx>` karaoke tags.
pub fn serialize_standard_lrc(doc: &LyricDocument) -> String {
    serialize_lrc_options(doc, false)
}

/// Export LRC with user + file offset baked directly into every timestamp so all players stay synced.
pub fn export_lrc_with_offset(doc: &LyricDocument, include_word_tags: bool, user_offset_ms: i64) -> String {
    let baked = bake_document_offset(doc, user_offset_ms);
    serialize_lrc_options(&baked, include_word_tags)
}

fn serialize_lrc_options(doc: &LyricDocument, include_word_tags: bool) -> String {
    let mut out = String::new();
    if !doc.title.is_empty() {
        out.push_str(&format!("[ti:{}]\r\n", doc.title));
    }
    if !doc.artist.is_empty() {
        out.push_str(&format!("[ar:{}]\r\n", doc.artist));
    }
    if !doc.album.is_empty() {
        out.push_str(&format!("[al:{}]\r\n", doc.album));
    }
    if doc.file_offset_ms != 0 {
        out.push_str(&format!("[offset:{}]\r\n", doc.file_offset_ms));
    }
    for line in &doc.lines {
        if !doc.is_synced {
            out.push_str(&line.text);
            out.push_str("\r\n");
            continue;
        }
        let ts = format_lrc_time(line.time_ms);
        if include_word_tags && !line.words.is_empty() {
            out.push_str(&format!("[{}]", ts));
            for w in &line.words {
                out.push_str(&format!("<{}>{}", format_lrc_time(w.start_ms), w.text));
            }
            if let Some(last) = line.words.last() {
                out.push_str(&format!("<{}>", format_lrc_time(last.end_ms)));
            }
            out.push_str("\r\n");
        } else {
            out.push_str(&format!("[{}]{}\r\n", ts, line.text));
        }
        if let Some(ref tr) = line.translation {
            out.push_str(&format!("[{}]{}\r\n", ts, tr));
        }
        if let Some(ref rm) = line.romanization {
            out.push_str(&format!("[{}]{}\r\n", ts, rm));
        }
    }
    out
}

/// Auto-detect TTML vs LRC and parse cleanly.
pub fn parse_auto_text(raw: &str, source: LyricSourceKind) -> LyricDocument {
    let trimmed = raw.trim_start_matches('\u{feff}').trim_start();
    if trimmed.starts_with('<') && (trimmed.contains("<tt") || trimmed.contains("<body")) {
        let doc = parse_ttml(trimmed, source.clone());
        if !doc.lines.is_empty() {
            return doc;
        }
    }
    parse_lrc(raw, source)
}

fn parse_ttml_time(s: &str) -> Option<i64> {
    let t = s.trim();
    if t.is_empty() {
        return None;
    }
    if let Some(ms_str) = t.strip_suffix("ms") {
        return ms_str.trim().parse::<f64>().ok().map(|v| v.round() as i64);
    }
    if let Some(sec_str) = t.strip_suffix('s') {
        return sec_str.trim().parse::<f64>().ok().map(|v| (v * 1000.0).round() as i64);
    }
    let parts: Vec<&str> = t.split(':').collect();
    match parts.len() {
        3 => {
            let h: f64 = parts[0].trim().parse().ok()?;
            let m: f64 = parts[1].trim().parse().ok()?;
            let sec: f64 = parts[2].trim().parse().ok()?;
            Some(((h * 3600.0 + m * 60.0 + sec) * 1000.0).round() as i64)
        }
        2 => {
            let m: f64 = parts[0].trim().parse().ok()?;
            let sec: f64 = parts[1].trim().parse().ok()?;
            Some(((m * 60.0 + sec) * 1000.0).round() as i64)
        }
        1 => parts[0].trim().parse::<f64>().ok().map(|v| (v * 1000.0).round() as i64),
        _ => None,
    }
}

/// Parse Apple Music / AMLL TTML lyrics (syllable spans, duet `ttm:agent`, bg vocals, translation, romanization).
pub fn parse_ttml(xml: &str, source: LyricSourceKind) -> LyricDocument {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);
    let mut buf = Vec::new();
    let mut lines: Vec<LyricLine> = Vec::new();

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum SpanRole {
        Word,
        Translation,
        Romanization,
        BgContainer,
        Other,
    }

    let mut in_p = false;
    let mut p_begin: i64 = 0;
    let mut p_end: i64 = 0;
    let mut p_duet = false;
    let mut main_text = String::new();
    let mut main_words: Vec<WordSpan> = Vec::new();
    let mut main_trans: Option<String> = None;
    let mut main_roma: Option<String> = None;
    let mut bg_text = String::new();
    let mut bg_words: Vec<WordSpan> = Vec::new();
    let mut bg_trans: Option<String> = None;
    let mut bg_roma: Option<String> = None;
    let mut bg_begin: Option<i64> = None;
    let mut bg_end: Option<i64> = None;

    struct SpanCtx {
        role: SpanRole,
        begin: Option<i64>,
        end: Option<i64>,
        text: String,
    }
    let mut stack: Vec<SpanCtx> = Vec::new();

    while let Ok(ev) = reader.read_event_into(&mut buf) {
        match ev {
            Event::Start(ref e) => {
                let name = String::from_utf8_lossy(e.local_name().as_ref()).to_ascii_lowercase();
                if name == "p" {
                    in_p = true;
                    p_begin = 0;
                    p_end = 0;
                    p_duet = false;
                    main_text.clear();
                    main_words.clear();
                    main_trans = None;
                    main_roma = None;
                    bg_text.clear();
                    bg_words.clear();
                    bg_trans = None;
                    bg_roma = None;
                    bg_begin = None;
                    bg_end = None;
                    stack.clear();
                    for attr in e.attributes().flatten() {
                        let k = String::from_utf8_lossy(attr.key.local_name().as_ref()).to_ascii_lowercase();
                        let v = attr.decode_and_unescape_value(reader.decoder()).unwrap_or_default();
                        match k.as_str() {
                            "begin" => p_begin = parse_ttml_time(&v).unwrap_or(0),
                            "end" => p_end = parse_ttml_time(&v).unwrap_or(0),
                            "agent" => {
                                let vl = v.to_ascii_lowercase();
                                if vl == "v2" || vl == "v2000" || vl.ends_with('2') {
                                    p_duet = true;
                                }
                            }
                            _ => {}
                        }
                    }
                } else if in_p && name == "span" {
                    let mut role_str = String::new();
                    let mut begin = None;
                    let mut end = None;
                    for attr in e.attributes().flatten() {
                        let k = String::from_utf8_lossy(attr.key.local_name().as_ref()).to_ascii_lowercase();
                        let v = attr.decode_and_unescape_value(reader.decoder()).unwrap_or_default();
                        match k.as_str() {
                            "role" => role_str = v.to_ascii_lowercase(),
                            "begin" => begin = parse_ttml_time(&v),
                            "end" => end = parse_ttml_time(&v),
                            _ => {}
                        }
                    }
                    let role = match role_str.as_str() {
                        "x-translation" => SpanRole::Translation,
                        "x-roman" => SpanRole::Romanization,
                        "x-bg" => SpanRole::BgContainer,
                        _ if begin.is_some() => SpanRole::Word,
                        _ => SpanRole::Other,
                    };
                    if role == SpanRole::BgContainer {
                        bg_begin = begin;
                        bg_end = end;
                    }
                    stack.push(SpanCtx { role, begin, end, text: String::new() });
                }
            }
            Event::Text(ref e) if in_p => {
                if let Ok(t) = e.unescape() {
                    let s = t.as_ref();
                    if let Some(top) = stack.last_mut() {
                        top.text.push_str(s);
                    } else if !s.trim().is_empty() || (!main_text.is_empty() && s.contains(' ')) {
                        if let Some(last_w) = main_words.last_mut() {
                            if s.chars().all(|c| c.is_whitespace()) {
                                last_w.text.push(' ');
                                main_text.push(' ');
                                buf.clear();
                                continue;
                            }
                        }
                        main_text.push_str(s);
                    }
                }
            }
            Event::End(ref e) => {
                let name = String::from_utf8_lossy(e.local_name().as_ref()).to_ascii_lowercase();
                if in_p && name == "span" {
                    if let Some(ctx) = stack.pop() {
                        let in_bg = stack.iter().any(|s| s.role == SpanRole::BgContainer);
                        match ctx.role {
                            SpanRole::Translation => {
                                let t = ctx.text.trim().to_string();
                                if !t.is_empty() {
                                    if in_bg { bg_trans = Some(t); } else { main_trans = Some(t); }
                                }
                            }
                            SpanRole::Romanization => {
                                let r = ctx.text.trim().to_string();
                                if !r.is_empty() {
                                    if in_bg { bg_roma = Some(r); } else { main_roma = Some(r); }
                                }
                            }
                            SpanRole::Word => {
                                if !ctx.text.is_empty() {
                                    let ws = ctx.begin.unwrap_or(p_begin);
                                    let we = ctx.end.unwrap_or(ws + 200).max(ws);
                                    let span = WordSpan { start_ms: ws, end_ms: we, text: ctx.text.clone() };
                                    if in_bg {
                                        bg_text.push_str(&ctx.text);
                                        bg_words.push(span);
                                    } else {
                                        main_text.push_str(&ctx.text);
                                        main_words.push(span);
                                    }
                                }
                            }
                            SpanRole::BgContainer => {
                                if bg_text.trim().is_empty() && !ctx.text.trim().is_empty() {
                                    bg_text.push_str(ctx.text.trim());
                                }
                            }
                            SpanRole::Other => {
                                if !ctx.text.is_empty() {
                                    if in_bg { bg_text.push_str(&ctx.text); } else { main_text.push_str(&ctx.text); }
                                }
                            }
                        }
                    }
                } else if in_p && name == "p" {
                    in_p = false;
                    let (cleaned, cwords) = trim_text_and_words(&main_text, std::mem::take(&mut main_words));
                    if !cleaned.is_empty() {
                        let end_ms = if p_end > p_begin {
                            p_end
                        } else {
                            cwords.last().map(|w| w.end_ms).unwrap_or(p_begin + 3000)
                        };
                        lines.push(LyricLine {
                            time_ms: p_begin,
                            end_ms: end_ms.max(p_begin + 200),
                            text: cleaned,
                            translation: main_trans.take(),
                            romanization: main_roma.take(),
                            words: cwords,
                            is_bg: false,
                            is_duet: p_duet,
                        });
                    }
                    let (bg_cleaned, bg_cwords) = trim_text_and_words(&bg_text, std::mem::take(&mut bg_words));
                    if !bg_cleaned.is_empty() {
                        let bs = bg_begin.or_else(|| bg_cwords.first().map(|w| w.start_ms)).unwrap_or(p_begin);
                        let be = bg_end.or_else(|| bg_cwords.last().map(|w| w.end_ms)).unwrap_or(p_end.max(bs + 1000));
                        lines.push(LyricLine {
                            time_ms: bs,
                            end_ms: be.max(bs + 200),
                            text: bg_cleaned,
                            translation: bg_trans.take(),
                            romanization: bg_roma.take(),
                            words: bg_cwords,
                            is_bg: true,
                            is_duet: p_duet,
                        });
                    }
                }
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }

    let has_karaoke = lines.iter().any(|l| !l.words.is_empty());
    let is_inst = detect_instrumental(&lines);
    let mut doc = LyricDocument {
        source,
        lines,
        is_synced: true,
        has_karaoke,
        is_instrumental: is_inst,
        ..Default::default()
    };
    if !doc.lines.is_empty() {
        doc.raw_lrc = serialize_merged_lrc(&doc);
    }
    doc
}

/// Find active lyric line index for effective playback time (binary search).
pub fn find_active_line(lines: &[LyricLine], effective_ms: i64) -> Option<usize> {
    if lines.is_empty() {
        return None;
    }
    let idx = lines.partition_point(|l| l.time_ms <= effective_ms);
    if idx == 0 {
        None
    } else {
        Some(idx - 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::ZlibEncoder;
    use flate2::Compression;
    use std::io::Write;

    #[test]
    fn test_standard_and_bilingual_lrc() {
        let raw = "[ti:Test Song]\n[ar:Artist]\n[00:01.50]Hello world\n[00:01.50]你好世界\n[00:05.00] [00:10.00] Repeat line\n[00:20.00]\n[00:40.00]Next section\n";
        let doc = parse_lrc(raw, LyricSourceKind::LocalSidecar);
        assert!(doc.is_synced);
        assert_eq!(doc.title, "Test Song");
        assert_eq!(doc.lines.len(), 4);
        assert_eq!(doc.lines[0].time_ms, 1500);
        assert_eq!(doc.lines[0].text, "Hello world");
        assert_eq!(doc.lines[0].translation.as_deref(), Some("你好世界"));
        assert_eq!(doc.lines[1].time_ms, 5000);
        assert_eq!(doc.lines[2].time_ms, 10000);
        // Empty [00:20.00] tag caps line[2].end_ms at 20_000 for interlude detection!
        assert_eq!(doc.lines[2].end_ms, 20_000);
        assert_eq!(find_active_line(&doc.lines, 1499), None);
        assert_eq!(find_active_line(&doc.lines, 1500), Some(0));
        assert_eq!(find_active_line(&doc.lines, 7000), Some(1));
    }

    #[test]
    fn test_enhanced_karaoke_lrc_and_trim_alignment() {
        let raw = "[00:02.00]<00:02.00> 你<00:02.40>好 <00:02.90>\n[00:05.00]下一句";
        let doc = parse_lrc(raw, LyricSourceKind::LocalSidecar);
        assert!(doc.has_karaoke);
        assert_eq!(doc.lines[0].text, "你好");
        let u16_sum: usize = doc.lines[0].words.iter().map(|w| w.text.encode_utf16().count()).sum();
        assert_eq!(u16_sum, doc.lines[0].text.encode_utf16().count());
    }

    #[test]
    fn test_netease_yrc_with_translation_and_parens() {
        let yrc = "[1000,2000](1000,500,0)Hey (1500,500,0)(Yeah)\n[4000,1500](4000,1500,0)Star";
        let trans = "[00:01.00]嘿(是啊)\n[00:04.00]星星";
        let doc = parse_netease_yrc(yrc, Some(trans), "", None);
        assert!(doc.has_karaoke);
        assert_eq!(doc.lines.len(), 2);
        assert_eq!(doc.lines[0].text, "Hey (Yeah)");
        assert_eq!(doc.lines[0].translation.as_deref(), Some("嘿(是啊)"));
        assert_eq!(doc.lines[0].words.len(), 2);
        assert_eq!(doc.lines[1].translation.as_deref(), Some("星星"));
    }

    #[test]
    fn test_kugou_krc_decode_non_bracket_and_blank_alignment() {
        let lang_json = r#"{"content":[{"type":0,"lyricContent":[["ce","shi"],[],["di","er"]]},{"type":1,"lyricContent":[["第一句翻译"],[],["第二句翻译"]]}]}"#;
        let lang_b64 = BASE64.encode(lang_json.as_bytes());
        // Include a CJK line containing `]` without leading `[` + an empty timed line in row 1
        let plain_krc = format!(
            "[ti:Demo]\n[language:{}]\n中文注释带右括号]\n[1000,2000]<0,500,0>测<500,500,0>试\n[4000,1000]<0,500,0>   \n[6000,2000]<0,600,0>第<600,600,0>二\n",
            lang_b64
        );

        let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
        enc.write_all(plain_krc.as_bytes()).unwrap();
        let compressed = enc.finish().unwrap();

        let mut payload = KRC_MAGIC.to_vec();
        for (i, b) in compressed.iter().enumerate() {
            payload.push(b ^ KRC_XOR_KEY[i % KRC_XOR_KEY.len()]);
        }
        let b64 = BASE64.encode(&payload);
        let doc = decode_kugou_krc(&b64).expect("krc decode failed");
        assert_eq!(doc.title, "Demo");
        assert_eq!(doc.lines.len(), 2);
        assert_eq!(doc.lines[0].text, "测试");
        assert_eq!(doc.lines[0].translation.as_deref(), Some("第一句翻译"));
        assert_eq!(doc.lines[0].romanization.as_deref(), Some("ce shi"));
        assert_eq!(doc.lines[1].text, "第二");
        assert_eq!(doc.lines[1].translation.as_deref(), Some("第二句翻译"));
        assert_eq!(doc.lines[1].romanization.as_deref(), Some("di er"));

        let baked = export_lrc_with_offset(&doc, false, 500);
        assert!(!baked.contains('<'));
        assert!(baked.contains("[00:00.50]测试"));
        assert!(baked.contains("[00:05.50]第二"));
    }

    #[test]
    fn test_html_entities_and_instrumental() {
        assert_eq!(decode_html_entities("Don&#39;t &amp; I&apos;m &quot;OK&quot;"), "Don't & I'm \"OK\"");
        let doc = parse_lrc("[00:00.00]纯音乐，请欣赏", LyricSourceKind::Netease);
        assert!(doc.is_instrumental);
        let json_doc = parse_lrc("[00:00.00]{\"c\":[{\"tx\":\"作词 : 方文山\"}]}\n[00:10.00]天青色等烟雨", LyricSourceKind::Netease);
        assert_eq!(json_doc.lines[0].text, "作词 : 方文山");
    }
}
