use crate::types::{
    PlaybackState, TrackMeta, HOST_ACTION_NEXT, HOST_ACTION_PAUSE, HOST_ACTION_PLAY,
    HOST_ACTION_PREV, HOST_ACTION_SEEK_MS, HOST_ACTION_STOP, WM_LYRICS_HOST_ACTION,
};
use std::ffi::c_void;
use std::fs;
use std::sync::atomic::{AtomicIsize, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
use windows::core::{w, HSTRING};
use windows::Foundation::{TimeSpan, TypedEventHandler};
use windows::Media::{
    MediaPlaybackStatus, MediaPlaybackType, PlaybackPositionChangeRequestedEventArgs,
    SystemMediaTransportControls, SystemMediaTransportControlsButton,
    SystemMediaTransportControlsButtonPressedEventArgs,
    SystemMediaTransportControlsTimelineProperties,
};
use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream, RandomAccessStreamReference};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WinRT::{
    ISystemMediaTransportControlsInterop, RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED,
    RO_INIT_SINGLETHREADED,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    GetWindowLongPtrW, PostMessageW, PostQuitMessage, RegisterClassExW, SetWindowLongPtrW,
    TranslateMessage, GWLP_USERDATA, MSG, WINDOW_EX_STYLE, WM_APP, WM_DESTROY, WNDCLASSEXW,
    WS_OVERLAPPEDWINDOW,
};

const WM_APP_SMTC_MSG: u32 = WM_APP + 11;
const WM_APP_SMTC_COVER: u32 = WM_APP + 12;

#[derive(Clone, Default)]
pub struct SmtcTrackSnapshot {
    pub identity: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub genre: String,
    pub track_number: u32,
    pub album_track_count: u32,
    pub cover_path: String,
    pub duration_ms: i64,
    pub position_ms: i64,
    pub state: PlaybackState,
}

impl Default for PlaybackState {
    fn default() -> Self {
        PlaybackState::Stopped
    }
}

impl SmtcTrackSnapshot {
    pub fn from_track(track: &TrackMeta, state: PlaybackState, pos_ms: i64, dur_ms: i64) -> Self {
        Self {
            identity: track.identity_key(),
            title: track.title.clone(),
            artist: track.artist.clone(),
            album: track.album.clone(),
            album_artist: track.album_artist.clone(),
            genre: track.genre.clone(),
            track_number: track.track_number,
            album_track_count: track.album_track_count,
            cover_path: track.cover_path.clone(),
            duration_ms: dur_ms.max(track.duration_ms),
            position_ms: pos_ms.max(0),
            state,
        }
    }
}

enum SmtcMsg {
    SetEnabled(bool),
    TrackUpdate(SmtcTrackSnapshot),
    PlaybackUpdate {
        state: PlaybackState,
        position_ms: i64,
        duration_ms: i64,
    },
    Shutdown,
}

struct CoverReady {
    gen: u64,
    stream: InMemoryRandomAccessStream,
}

struct CoverJob {
    gen: u64,
    cover_path: String,
}

pub struct SmtcBridge {
    hwnd_val: Arc<AtomicIsize>,
    tx: Option<Sender<SmtcMsg>>,
    done: Arc<(Mutex<bool>, Condvar)>,
}

impl SmtcBridge {
    pub fn start(host_hwnd: isize, initial_enabled: bool) -> Self {
        let (tx, rx) = channel::<SmtcMsg>();
        let hwnd_val = Arc::new(AtomicIsize::new(0));
        let hwnd_bg = Arc::clone(&hwnd_val);
        let done = Arc::new((Mutex::new(false), Condvar::new()));
        let done_bg = Arc::clone(&done);

        let _ = std::thread::Builder::new()
            .name("jriver-lyrics-smtc".to_string())
            .spawn(move || {
                run_smtc_loop(host_hwnd, initial_enabled, hwnd_bg, rx, done_bg);
            });

        Self {
            hwnd_val,
            tx: Some(tx),
            done,
        }
    }

    fn post_wake(&self) {
        let h = self.hwnd_val.load(Ordering::Acquire);
        if h != 0 {
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(h as *mut c_void)),
                    WM_APP_SMTC_MSG,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
    }

    pub fn set_enabled(&self, enabled: bool) {
        if let Some(ref tx) = self.tx {
            let _ = tx.send(SmtcMsg::SetEnabled(enabled));
            self.post_wake();
        }
    }

    pub fn update_track(&self, snap: SmtcTrackSnapshot) {
        if let Some(ref tx) = self.tx {
            let _ = tx.send(SmtcMsg::TrackUpdate(snap));
            self.post_wake();
        }
    }

    pub fn update_playback(&self, state: PlaybackState, position_ms: i64, duration_ms: i64) {
        if let Some(ref tx) = self.tx {
            let _ = tx.send(SmtcMsg::PlaybackUpdate {
                state,
                position_ms: position_ms.max(0),
                duration_ms: duration_ms.max(0),
            });
            self.post_wake();
        }
    }

    pub fn shutdown(&mut self) {
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(SmtcMsg::Shutdown);
            self.post_wake();
            let (lock, cvar) = &*self.done;
            let guard = lock.lock().unwrap();
            let _ = cvar.wait_timeout_while(guard, Duration::from_millis(400), |finished| !*finished);
        }
    }
}

impl Drop for SmtcBridge {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn post_host(host_hwnd: isize, action: usize, lparam: isize) {
    if host_hwnd != 0 {
        unsafe {
            let _ = PostMessageW(
                Some(HWND(host_hwnd as *mut c_void)),
                WM_LYRICS_HOST_ACTION,
                WPARAM(action),
                LPARAM(lparam),
            );
        }
    }
}

struct SmtcInner {
    smtc: SystemMediaTransportControls,
    current_stream: Option<InMemoryRandomAccessStream>,
    last_identity: String,
    last_title: String,
    last_artist: String,
    last_album: String,
    last_cover_path: String,
    last_state: PlaybackState,
    last_position_ms: i64,
    last_duration_ms: i64,
}

impl SmtcInner {
    fn new(hwnd: HWND, host_hwnd: isize) -> windows::core::Result<Self> {
        let interop: ISystemMediaTransportControlsInterop =
            windows::core::factory::<SystemMediaTransportControls, ISystemMediaTransportControlsInterop>()?;
        let smtc: SystemMediaTransportControls = unsafe { interop.GetForWindow(hwnd)? };

        let _ = smtc.SetIsEnabled(true);
        let _ = smtc.SetIsPlayEnabled(true);
        let _ = smtc.SetIsPauseEnabled(true);
        let _ = smtc.SetIsNextEnabled(true);
        let _ = smtc.SetIsPreviousEnabled(true);
        let _ = smtc.SetIsStopEnabled(true);

        smtc.ButtonPressed(&TypedEventHandler::new(
            move |_sender, args: windows::core::Ref<'_, SystemMediaTransportControlsButtonPressedEventArgs>| {
                if let Ok(args) = args.ok() {
                    if let Ok(btn) = args.Button() {
                        let action = match btn {
                            SystemMediaTransportControlsButton::Play => Some(HOST_ACTION_PLAY),
                            SystemMediaTransportControlsButton::Pause => Some(HOST_ACTION_PAUSE),
                            SystemMediaTransportControlsButton::Stop => Some(HOST_ACTION_STOP),
                            SystemMediaTransportControlsButton::Next => Some(HOST_ACTION_NEXT),
                            SystemMediaTransportControlsButton::Previous => Some(HOST_ACTION_PREV),
                            _ => None,
                        };
                        if let Some(act) = action {
                            post_host(host_hwnd, act, 0);
                        }
                    }
                }
                Ok(())
            },
        ))?;

        smtc.PlaybackPositionChangeRequested(&TypedEventHandler::new(
            move |_sender, args: windows::core::Ref<'_, PlaybackPositionChangeRequestedEventArgs>| {
                if let Ok(args) = args.ok() {
                    if let Ok(pos) = args.RequestedPlaybackPosition() {
                        let ms = (pos.Duration / 10_000).max(0);
                        post_host(host_hwnd, HOST_ACTION_SEEK_MS, ms as isize);
                    }
                }
                Ok(())
            },
        ))?;

        Ok(Self {
            smtc,
            current_stream: None,
            last_identity: String::new(),
            last_title: String::new(),
            last_artist: String::new(),
            last_album: String::new(),
            last_cover_path: String::new(),
            last_state: PlaybackState::Stopped,
            last_position_ms: -1,
            last_duration_ms: -1,
        })
    }

    fn apply_state_and_timeline(&mut self, state: PlaybackState, pos_ms: i64, dur_ms: i64, force: bool) {
        let target_status = match state {
            PlaybackState::Playing => MediaPlaybackStatus::Playing,
            PlaybackState::Paused => MediaPlaybackStatus::Paused,
            PlaybackState::Stopped => MediaPlaybackStatus::Stopped,
            PlaybackState::Waiting => MediaPlaybackStatus::Changing,
        };
        if let Ok(cur) = self.smtc.PlaybackStatus() {
            if cur != target_status {
                let _ = self.smtc.SetPlaybackStatus(target_status);
            }
        }
        if target_status == MediaPlaybackStatus::Stopped {
            if self.last_state != PlaybackState::Stopped {
                self.current_stream = None;
                if let Ok(updater) = self.smtc.DisplayUpdater() {
                    let _ = updater.ClearAll();
                    let _ = updater.Update();
                }
                self.last_identity.clear();
                self.last_title.clear();
                self.last_artist.clear();
                self.last_album.clear();
                self.last_cover_path.clear();
                self.last_state = PlaybackState::Stopped;
                self.last_position_ms = -1;
            }
            if dur_ms > 0 {
                self.last_duration_ms = dur_ms;
            } else {
                self.last_duration_ms = -1;
            }
            return;
        }

        let _ = self.smtc.SetIsEnabled(true);
        let eff_dur = resolve_effective_duration_ms(dur_ms, self.last_duration_ms);
        if eff_dur > 0 {
            let clamped_pos = pos_ms.clamp(0, eff_dur);
            if force
                || self.last_state != state
                || self.last_position_ms != clamped_pos
                || self.last_duration_ms != eff_dur
            {
                if let Ok(tl) = SystemMediaTransportControlsTimelineProperties::new() {
                    let zero = TimeSpan { Duration: 0 };
                    let pos = TimeSpan {
                        Duration: clamped_pos * 10_000,
                    };
                    let dur = TimeSpan {
                        Duration: eff_dur * 10_000,
                    };
                    let _ = tl.SetStartTime(zero);
                    let _ = tl.SetMinSeekTime(zero);
                    let _ = tl.SetPosition(pos);
                    let _ = tl.SetMaxSeekTime(dur);
                    let _ = tl.SetEndTime(dur);
                    let _ = self.smtc.UpdateTimelineProperties(&tl);
                    self.last_position_ms = clamped_pos;
                    self.last_duration_ms = eff_dur;
                }
            }
        }
        self.last_state = state;
    }

    fn apply_track(&mut self, snap: &SmtcTrackSnapshot) -> bool {
        let changed = self.last_identity != snap.identity
            || self.last_title != snap.title
            || self.last_artist != snap.artist
            || self.last_album != snap.album;
        let cover_changed = changed || self.last_cover_path != snap.cover_path;

        if changed {
            let _ = self.smtc.SetIsEnabled(true);
            let _ = self.smtc.SetIsPlayEnabled(true);
            let _ = self.smtc.SetIsPauseEnabled(true);
            let _ = self.smtc.SetIsNextEnabled(true);
            let _ = self.smtc.SetIsPreviousEnabled(true);
            let _ = self.smtc.SetIsStopEnabled(true);

            if let Ok(updater) = self.smtc.DisplayUpdater() {
                let _ = updater.SetType(MediaPlaybackType::Music);
                if let Ok(props) = updater.MusicProperties() {
                    let _ = props.SetTitle(&HSTRING::from(&snap.title));
                    let _ = props.SetArtist(&HSTRING::from(&snap.artist));
                    let _ = props.SetAlbumTitle(&HSTRING::from(&snap.album));
                    let album_artist = if !snap.album_artist.trim().is_empty() {
                        &snap.album_artist
                    } else {
                        &snap.artist
                    };
                    let _ = props.SetAlbumArtist(&HSTRING::from(album_artist));
                    if snap.track_number > 0 {
                        let _ = props.SetTrackNumber(snap.track_number);
                    }
                    if snap.album_track_count > 0 {
                        let _ = props.SetAlbumTrackCount(snap.album_track_count);
                    }
                    if let Ok(genres) = props.Genres() {
                        let _ = genres.Clear();
                        if !snap.genre.trim().is_empty() {
                            let _ = genres.Append(&HSTRING::from(&snap.genre));
                        }
                    }
                }
                if cover_changed && snap.cover_path.trim().is_empty() {
                    let _ = updater.SetThumbnail(None);
                    self.current_stream = None;
                }
                let _ = updater.Update();
            }

            self.last_identity = snap.identity.clone();
            self.last_title = snap.title.clone();
            self.last_artist = snap.artist.clone();
            self.last_album = snap.album.clone();
            self.last_position_ms = -1;
        }
        if cover_changed {
            self.last_cover_path = snap.cover_path.clone();
        }
        self.apply_state_and_timeline(snap.state, snap.position_ms, snap.duration_ms, changed);
        cover_changed && !snap.cover_path.trim().is_empty()
    }

    fn set_cover_stream(&mut self, stream: InMemoryRandomAccessStream) {
        if let Ok(stream_ref) = RandomAccessStreamReference::CreateFromStream(&stream) {
            if let Ok(updater) = self.smtc.DisplayUpdater() {
                let _ = updater.SetThumbnail(&stream_ref);
                let _ = updater.Update();
            }
        }
        self.current_stream = Some(stream);
    }

    fn set_disconnected(&mut self) {
        self.current_stream = None;
        let _ = self.smtc.SetPlaybackStatus(MediaPlaybackStatus::Closed);
        if let Ok(updater) = self.smtc.DisplayUpdater() {
            let _ = updater.ClearAll();
            let _ = updater.Update();
        }
        let _ = self.smtc.SetIsEnabled(false);
        self.last_identity.clear();
        self.last_title.clear();
        self.last_artist.clear();
        self.last_album.clear();
        self.last_cover_path.clear();
        self.last_state = PlaybackState::Stopped;
        self.last_position_ms = -1;
        self.last_duration_ms = -1;
    }
}

struct SmtcLoopState {
    enabled: bool,
    inner: Option<SmtcInner>,
    last_snap: Option<SmtcTrackSnapshot>,
    rx: Receiver<SmtcMsg>,
    cover_tx: Sender<CoverJob>,
    cover_rx: Receiver<CoverReady>,
    cover_gen: Arc<AtomicU64>,
    hwnd_val: Arc<AtomicIsize>,
}

unsafe extern "system" fn smtc_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut SmtcLoopState;
    if msg == WM_DESTROY && !ptr.is_null() {
        let mut boxed = Box::from_raw(ptr);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        if let Some(ref mut inner) = boxed.inner {
            inner.set_disconnected();
        }
        boxed.hwnd_val.store(0, Ordering::Release);
        PostQuitMessage(0);
        return LRESULT(0);
    }
    if !ptr.is_null() {
        let st = &mut *ptr;
        if msg == WM_APP_SMTC_MSG {
            while let Ok(ev) = st.rx.try_recv() {
                match ev {
                    SmtcMsg::SetEnabled(en) => {
                        st.enabled = en;
                        if !en {
                            if let Some(ref mut inner) = st.inner {
                                inner.set_disconnected();
                            }
                        } else if let (Some(ref mut inner), Some(ref snap)) =
                            (&mut st.inner, &st.last_snap)
                        {
                            let need_cover = inner.apply_track(snap);
                            if need_cover {
                                let gen = st.cover_gen.fetch_add(1, Ordering::AcqRel) + 1;
                                let _ = st.cover_tx.send(CoverJob {
                                    gen,
                                    cover_path: snap.cover_path.clone(),
                                });
                            }
                        }
                    }
                    SmtcMsg::TrackUpdate(snap) => {
                        st.last_snap = Some(snap.clone());
                        if st.enabled {
                            if let Some(ref mut inner) = st.inner {
                                if inner.apply_track(&snap) {
                                    let gen = st.cover_gen.fetch_add(1, Ordering::AcqRel) + 1;
                                    let _ = st.cover_tx.send(CoverJob {
                                        gen,
                                        cover_path: snap.cover_path.clone(),
                                    });
                                }
                            }
                        }
                    }
                    SmtcMsg::PlaybackUpdate {
                        state,
                        position_ms,
                        duration_ms,
                    } => {
                        let mut snap_dur = duration_ms;
                        if let Some(ref mut snap) = st.last_snap {
                            snap.state = state;
                            snap.position_ms = position_ms;
                            if duration_ms > 0 {
                                snap.duration_ms = duration_ms;
                            }
                            snap_dur = snap_dur.max(snap.duration_ms);
                        }
                        if st.enabled {
                            let need_reapply = state != PlaybackState::Stopped
                                && st.inner.as_ref().map_or(false, |i| i.last_identity.is_empty());
                            if need_reapply {
                                if let (Some(ref mut inner), Some(ref snap)) =
                                    (&mut st.inner, &st.last_snap)
                                {
                                    if !snap.identity.is_empty() || !snap.title.is_empty() {
                                        if inner.apply_track(snap) {
                                            let gen = st.cover_gen.fetch_add(1, Ordering::AcqRel) + 1;
                                            let _ = st.cover_tx.send(CoverJob {
                                                gen,
                                                cover_path: snap.cover_path.clone(),
                                            });
                                        }
                                        continue;
                                    }
                                }
                            }
                            if let Some(ref mut inner) = st.inner {
                                inner.apply_state_and_timeline(state, position_ms, snap_dur, false);
                            }
                        }
                    }
                    SmtcMsg::Shutdown => {
                        let _ = DestroyWindow(hwnd);
                        return LRESULT(0);
                    }
                }
            }
            return LRESULT(0);
        }
        if msg == WM_APP_SMTC_COVER {
            while let Ok(res) = st.cover_rx.try_recv() {
                if st.enabled && res.gen == st.cover_gen.load(Ordering::Acquire) {
                    if let Some(ref mut inner) = st.inner {
                        inner.set_cover_stream(res.stream);
                    }
                }
            }
            return LRESULT(0);
        }
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

fn run_smtc_loop(
    host_hwnd: isize,
    initial_enabled: bool,
    hwnd_val: Arc<AtomicIsize>,
    rx: Receiver<SmtcMsg>,
    done: Arc<(Mutex<bool>, Condvar)>,
) {
    struct DoneGuard(Arc<(Mutex<bool>, Condvar)>);
    impl Drop for DoneGuard {
        fn drop(&mut self) {
            let (lock, cvar) = &*self.0;
            if let Ok(mut g) = lock.lock() {
                *g = true;
                cvar.notify_all();
            }
        }
    }
    let _done_guard = DoneGuard(done);

    unsafe {
        let _ = RoInitialize(RO_INIT_SINGLETHREADED);
        let hinstance = GetModuleHandleW(None).unwrap_or_default();
        let class_name = w!("JRiverLyricsSmtcHostWindow");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(smtc_wnd_proc),
            hInstance: hinstance.into(),
            lpszClassName: class_name,
            ..Default::default()
        };
        let _ = RegisterClassExW(&wc);

        let Ok(hwnd) = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class_name,
            w!("JRiver Media Center"),
            WS_OVERLAPPEDWINDOW,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(hinstance.into()),
            None,
        ) else {
            RoUninitialize();
            return;
        };

        let inner = SmtcInner::new(hwnd, host_hwnd).ok();
        let cover_gen = Arc::new(AtomicU64::new(0));
        let (cover_tx, cover_job_rx) = channel::<CoverJob>();
        let (cover_ready_tx, cover_rx) = channel::<CoverReady>();
        let gen_bg = Arc::clone(&cover_gen);
        let hwnd_raw = hwnd.0 as isize;

        let cover_join = std::thread::Builder::new()
            .name("jriver-lyrics-smtc-cover".to_string())
            .spawn(move || {
                let _ = RoInitialize(RO_INIT_MULTITHREADED);
                while let Ok(job) = cover_job_rx.recv() {
                    if job.gen != gen_bg.load(Ordering::Acquire) {
                        continue;
                    }
                    let Ok(bytes) = fs::read(&job.cover_path) else {
                        continue;
                    };
                    if bytes.is_empty() || job.gen != gen_bg.load(Ordering::Acquire) {
                        continue;
                    }
                    let stream_res = (|| -> windows::core::Result<InMemoryRandomAccessStream> {
                        let stream = InMemoryRandomAccessStream::new()?;
                        let writer = DataWriter::CreateDataWriter(&stream.GetOutputStreamAt(0)?)?;
                        writer.WriteBytes(&bytes)?;
                        writer.StoreAsync()?.join()?;
                        writer.FlushAsync()?.join()?;
                        let _ = writer.DetachStream()?;
                        stream.Seek(0)?;
                        Ok(stream)
                    })();
                    if let Ok(stream) = stream_res {
                        if job.gen == gen_bg.load(Ordering::Acquire) {
                            let _ = cover_ready_tx.send(CoverReady { gen: job.gen, stream });
                            let _ = PostMessageW(
                                Some(HWND(hwnd_raw as *mut c_void)),
                                WM_APP_SMTC_COVER,
                                WPARAM(0),
                                LPARAM(0),
                            );
                        }
                    }
                }
                RoUninitialize();
            })
            .ok();

        let state = Box::new(SmtcLoopState {
            enabled: initial_enabled,
            inner,
            last_snap: None,
            rx,
            cover_tx,
            cover_rx,
            cover_gen,
            hwnd_val: Arc::clone(&hwnd_val),
        });
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(state) as isize);
        hwnd_val.store(hwnd.0 as isize, Ordering::Release);
        let _ = PostMessageW(Some(hwnd), WM_APP_SMTC_MSG, WPARAM(0), LPARAM(0));

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        if let Some(j) = cover_join {
            let _ = j.join();
        }
        RoUninitialize();
    }
}

fn resolve_effective_duration_ms(dur_ms: i64, last_duration_ms: i64) -> i64 {
    if dur_ms > 0 {
        dur_ms
    } else {
        last_duration_ms.max(0)
    }
}

#[cfg(test)]
mod tests {
    use super::resolve_effective_duration_ms;

    #[test]
    fn test_effective_duration_prefers_positive_input_or_preserved_last() {
        assert_eq!(resolve_effective_duration_ms(245_000, -1), 245_000);
        assert_eq!(resolve_effective_duration_ms(0, 245_000), 245_000);
        assert_eq!(resolve_effective_duration_ms(0, -1), 0);
    }
}
