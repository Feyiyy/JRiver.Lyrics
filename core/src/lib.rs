pub mod cache;
pub mod d2d_util;
pub mod desktop_wnd;
pub mod helper_sources;
pub mod http;
pub mod parser;
pub mod smtc;
pub mod sources;
pub mod state;
pub mod types;
pub mod ui_bridge;

use crate::desktop_wnd::{set_desktop_locked, set_desktop_visible};
use crate::state::{set_plugin_enabled, set_smtc_only, set_track_and_fetch, SharedCore};
use crate::types::{PlaybackState, ThemeColors, TrackMeta, HOST_ACTION_OPEN_PANEL};
use crate::ui_bridge::{build_search_results_json, build_ui_snapshot_json, handle_ui_command_json};
use std::ffi::CString;
use std::os::raw::c_char;
use std::sync::{Arc, Mutex};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{DestroyWindow, IsWindow};

pub struct EngineHandle {
    core: Arc<Mutex<SharedCore>>,
}

fn to_c_string_ptr(s: String) -> *mut c_char {
    let cleaned = s.replace('\0', "");
    match CString::new(cleaned) {
        Ok(cs) => cs.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn jl_create(host_hwnd: isize, _width: i32, _height: i32) -> *mut EngineHandle {
    let core = SharedCore::new(host_hwnd);
    let (plugin_on, desktop_on, smtc_only) = {
        let g = core.lock().unwrap();
        (g.config.plugin_enabled, g.config.desktop_enabled, g.config.smtc_only)
    };
    if plugin_on && desktop_on && !smtc_only {
        set_desktop_visible(&core, true);
    }
    Box::into_raw(Box::new(EngineHandle { core }))
}

#[no_mangle]
pub unsafe extern "C" fn jl_destroy(handle: *mut EngineHandle) {
    if handle.is_null() {
        return;
    }
    let eng = Box::from_raw(handle);
    let d = {
        let mut g = eng.core.lock().unwrap();
        let d = g.desktop_hwnd;
        g.host_hwnd = 0;
        g.track_generation.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        g.search_generation.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        g.smtc.shutdown();
        d
    };
    if d != 0 {
        let h = HWND(d as *mut core::ffi::c_void);
        if IsWindow(Some(h)).as_bool() {
            let _ = DestroyWindow(h);
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn jl_resize(_handle: *mut EngineHandle, _width: i32, _height: i32) {}

#[no_mangle]
pub unsafe extern "C" fn jl_set_track(handle: *mut EngineHandle, json_ptr: *const u8, len: i32) {
    if handle.is_null() || json_ptr.is_null() || len <= 0 {
        return;
    }
    let slice = std::slice::from_raw_parts(json_ptr, len as usize);
    let Ok(json_str) = std::str::from_utf8(slice) else {
        return;
    };
    let Ok(meta) = serde_json::from_str::<TrackMeta>(json_str) else {
        return;
    };
    let eng = &*handle;
    set_track_and_fetch(&eng.core, meta, false);
}

#[no_mangle]
pub unsafe extern "C" fn jl_sync_playback(
    handle: *mut EngineHandle,
    state: i32,
    pos_ms: i64,
    duration_ms: i64,
) {
    if handle.is_null() {
        return;
    }
    let eng = &*handle;
    let st = PlaybackState::from_i32(state);
    let mut g = eng.core.lock().unwrap();
    let calibrated = g.clock.calibrate(st, pos_ms, duration_ms);
    let eff_dur = duration_ms.max(g.clock.duration_ms).max(g.track.duration_ms);
    if g.config.plugin_enabled && (g.config.smtc_enabled || g.config.smtc_only) {
        let synced_pos = g.clock.current_ms();
        g.smtc.update_playback(st, synced_pos, eff_dur);
    }
    if calibrated {
        g.notify_desktop_redraw(0);
    }
}

#[no_mangle]
pub unsafe extern "C" fn jl_set_theme(
    handle: *mut EngineHandle,
    bg_rgb: u32,
    fg_rgb: u32,
    accent_rgb: u32,
) {
    if handle.is_null() {
        return;
    }
    let eng = &*handle;
    let mut g = eng.core.lock().unwrap();
    g.theme = ThemeColors {
        bg_rgb,
        fg_rgb,
        accent_rgb,
    };
    g.notify_windows_redraw();
}

#[no_mangle]
pub unsafe extern "C" fn jl_toggle_desktop(handle: *mut EngineHandle) {
    if handle.is_null() {
        return;
    }
    let eng = &*handle;
    let cur = { eng.core.lock().unwrap().config.desktop_enabled };
    set_desktop_visible(&eng.core, !cur);
    eng.core.lock().unwrap().notify_windows_redraw();
}

#[no_mangle]
pub unsafe extern "C" fn jl_set_desktop_visible(handle: *mut EngineHandle, visible: i32) {
    if handle.is_null() {
        return;
    }
    let eng = &*handle;
    set_desktop_visible(&eng.core, visible != 0);
    eng.core.lock().unwrap().notify_windows_redraw();
}

#[no_mangle]
pub unsafe extern "C" fn jl_set_desktop_locked(handle: *mut EngineHandle, locked: i32) {
    if handle.is_null() {
        return;
    }
    let eng = &*handle;
    set_desktop_locked(&eng.core, locked != 0);
    eng.core.lock().unwrap().notify_windows_redraw();
}

#[no_mangle]
pub unsafe extern "C" fn jl_get_desktop_state(
    handle: *mut EngineHandle,
    out_visible: *mut i32,
    out_locked: *mut i32,
) {
    if handle.is_null() {
        return;
    }
    let eng = &*handle;
    let g = eng.core.lock().unwrap();
    if !out_visible.is_null() {
        *out_visible = if g.config.desktop_enabled { 1 } else { 0 };
    }
    if !out_locked.is_null() {
        *out_locked = if g.config.desktop_locked { 1 } else { 0 };
    }
}

#[no_mangle]
pub unsafe extern "C" fn jl_take_pending_tag_save(
    handle: *mut EngineHandle,
    out_file_key: *mut i32,
) -> *mut c_char {
    if handle.is_null() {
        return std::ptr::null_mut();
    }
    let eng = &*handle;
    let item = { eng.core.lock().unwrap().pending_tag_saves.pop_front() };
    let Some(save) = item else {
        return std::ptr::null_mut();
    };
    if !out_file_key.is_null() {
        *out_file_key = save.file_key;
    }
    to_c_string_ptr(save.lyrics_text)
}

#[no_mangle]
pub unsafe extern "C" fn jl_open_panel(handle: *mut EngineHandle) {
    if handle.is_null() {
        return;
    }
    let eng = &*handle;
    eng.core.lock().unwrap().post_host_action(HOST_ACTION_OPEN_PANEL, 0);
}

#[no_mangle]
pub unsafe extern "C" fn jl_get_ui_snapshot_json(handle: *mut EngineHandle) -> *mut c_char {
    if handle.is_null() {
        return std::ptr::null_mut();
    }
    let eng = &*handle;
    to_c_string_ptr(build_ui_snapshot_json(&eng.core))
}

#[no_mangle]
pub unsafe extern "C" fn jl_get_search_results_json(handle: *mut EngineHandle) -> *mut c_char {
    if handle.is_null() {
        return std::ptr::null_mut();
    }
    let eng = &*handle;
    to_c_string_ptr(build_search_results_json(&eng.core))
}

#[no_mangle]
pub unsafe extern "C" fn jl_handle_ui_command(
    handle: *mut EngineHandle,
    json_ptr: *const u8,
    len: i32,
) {
    if handle.is_null() || json_ptr.is_null() || len <= 0 {
        return;
    }
    let slice = std::slice::from_raw_parts(json_ptr, len as usize);
    let Ok(json_str) = std::str::from_utf8(slice) else {
        return;
    };
    let eng = &*handle;
    handle_ui_command_json(&eng.core, json_str);
}

#[no_mangle]
pub unsafe extern "C" fn jl_import_local_file(
    handle: *mut EngineHandle,
    path_ptr: *const u8,
    len: i32,
) {
    if handle.is_null() || path_ptr.is_null() || len <= 0 {
        return;
    }
    let slice = std::slice::from_raw_parts(path_ptr, len as usize);
    let Ok(path_str) = std::str::from_utf8(slice) else {
        return;
    };
    let eng = &*handle;
    eng.core.lock().unwrap().import_local_file(path_str);
}

#[no_mangle]
pub unsafe extern "C" fn jl_get_standalone_topmost(handle: *mut EngineHandle) -> i32 {
    if handle.is_null() {
        return 0;
    }
    let eng = &*handle;
    let g = eng.core.lock().unwrap();
    if g.config.standalone_topmost { 1 } else { 0 }
}

#[no_mangle]
pub unsafe extern "C" fn jl_set_plugin_enabled(handle: *mut EngineHandle, enabled: i32) {
    if handle.is_null() {
        return;
    }
    let eng = &*handle;
    set_plugin_enabled(&eng.core, enabled != 0);
}

#[no_mangle]
pub unsafe extern "C" fn jl_get_plugin_enabled(handle: *mut EngineHandle) -> i32 {
    if handle.is_null() {
        return 1;
    }
    let eng = &*handle;
    let g = eng.core.lock().unwrap();
    if g.config.plugin_enabled { 1 } else { 0 }
}

#[no_mangle]
pub unsafe extern "C" fn jl_set_smtc_only(handle: *mut EngineHandle, smtc_only: i32) {
    if handle.is_null() {
        return;
    }
    let eng = &*handle;
    set_smtc_only(&eng.core, smtc_only != 0);
}

#[no_mangle]
pub unsafe extern "C" fn jl_get_smtc_only(handle: *mut EngineHandle) -> i32 {
    if handle.is_null() {
        return 0;
    }
    let eng = &*handle;
    let g = eng.core.lock().unwrap();
    if g.config.smtc_only { 1 } else { 0 }
}

#[no_mangle]
pub unsafe extern "C" fn jl_free_string(ptr: *mut c_char) {
    if !ptr.is_null() {
        drop(CString::from_raw(ptr));
    }
}