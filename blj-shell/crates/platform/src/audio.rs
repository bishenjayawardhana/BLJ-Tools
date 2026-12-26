//! Volume, outputs, per-app volume, and the live levels behind the music animation.
#![allow(non_snake_case)] // for `IPolicyConfig`, whose names are not ours
use crate::util::{process_path, take};
use crate::Post;
use std::sync::atomic::{AtomicU32, AtomicU8, Ordering::Relaxed};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Devices::Properties::DEVPKEY_Device_FriendlyName;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::Endpoints::*;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub headphones: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Session {
    /// Program path, or empty for system sounds.
    pub exe: String,
    pub volume: f32,
    pub muted: bool,
    pub playing: bool,
}
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Sound {
    pub volume: f32,
    pub muted: bool,
    pub mic_muted: bool,
    /// Id of the output in use; empty when there is none.
    pub device: String,
    pub devices: Vec<Device>,
    pub sessions: Vec<Session>,
}
#[derive(Clone, Debug)]
pub enum Cmd {
    Refresh,
    Volume(f32),
    /// Change by hundredths.
    Step(i32),
    ToggleMute,
    Device(String),
    Session(String, f32),
    SessionMute(String, bool),
    /// Keep the per-app list fresh; only while someone is looking at it.
    Watch(bool),
}

#[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: IUnknown {
    fn a(&self) -> HRESULT;
    fn b(&self) -> HRESULT;
    fn c(&self) -> HRESULT;
    fn d(&self) -> HRESULT;
    fn e(&self) -> HRESULT;
    fn f(&self) -> HRESULT;
    fn g(&self) -> HRESULT;
    fn h(&self) -> HRESULT;
    fn i(&self) -> HRESULT;
    fn j(&self) -> HRESULT;
    fn SetDefaultEndpoint(&self, id: PCWSTR, role: ERole) -> HRESULT;
}
const POLICY: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

#[implement(IAudioEndpointVolumeCallback, IMMNotificationClient)]
struct Listener(Sender<Cmd>);
impl IAudioEndpointVolumeCallback_Impl for Listener_Impl {
    fn OnNotify(&self, _: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        let _ = self.0.send(Cmd::Refresh);
        Ok(())
    }
}
impl IMMNotificationClient_Impl for Listener_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> {
        let _ = self.0.send(Cmd::Refresh);
        Ok(())
    }
    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn OnDefaultDeviceChanged(&self, _: EDataFlow, _: ERole, _: &PCWSTR) -> Result<()> {
        let _ = self.0.send(Cmd::Refresh);
        Ok(())
    }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

fn enumerator() -> Result<IMMDeviceEnumerator> {
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}
fn devices(e: &IMMDeviceEnumerator) -> Result<Vec<Device>> {
    unsafe {
        let c = e.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        let mut out = vec![];
        for i in 0..c.GetCount()? {
            let d = c.Item(i)?;
            let p = d.OpenPropertyStore(STGM_READ)?;
            let key = PROPERTYKEY { fmtid: DEVPKEY_Device_FriendlyName.fmtid, pid: DEVPKEY_Device_FriendlyName.pid };
            let form = p.GetValue(&PKEY_AudioEndpoint_FormFactor).ok().and_then(|v| u32::try_from(&v).ok()).unwrap_or(1);
            out.push(Device { id: take(d.GetId()?), name: p.GetValue(&key)?.to_string(), headphones: matches!(form as i32, 3 | 5) });
        }
        Ok(out)
    }
}

type Control = (IAudioSessionControl2, ISimpleAudioVolume, String);
fn controls(d: &IMMDevice) -> Result<Vec<Control>> {
    unsafe {
        let m: IAudioSessionManager2 = d.Activate(CLSCTX_ALL, None)?;
        let l = m.GetSessionEnumerator()?;
        let mut out = vec![];
        for i in 0..l.GetCount()? {
            let c: IAudioSessionControl2 = l.GetSession(i)?.cast()?;
            if c.GetState()? == AudioSessionStateExpired {
                continue;
            }
            let exe = if c.IsSystemSoundsSession().0 == 0 { String::new() } else { c.GetProcessId().ok().and_then(process_path).unwrap_or_default() };
            if exe.is_empty() && c.IsSystemSoundsSession().0 != 0 {
                continue;
            }
            let v = c.cast()?;
            out.push((c, v, exe));
        }
        Ok(out)
    }
}
fn sessions(d: &IMMDevice) -> Vec<Session> {
    let mut out: Vec<Session> = vec![];
    for (c, v, exe) in controls(d).unwrap_or_default() {
        unsafe {
            let s = Session { exe, volume: v.GetMasterVolume().unwrap_or(1.0), muted: v.GetMute().is_ok_and(|m| m.as_bool()), playing: c.GetState().is_ok_and(|s| s == AudioSessionStateActive) };
            match out.iter_mut().find(|o| o.exe == s.exe) {
                Some(o) => o.playing |= s.playing,
                None => out.push(s),
            }
        }
    }
    out.sort_by_key(|s| (s.exe.is_empty(), !s.playing, s.exe.to_lowercase()));
    out
}

/// Runs until the sender is dropped.
pub fn start(post: Post<Sound>) -> Sender<Cmd> {
    let (tx, rx) = channel();
    let own = tx.clone();
    crate::util::thread("sound", move || unsafe {
        let Ok(e) = enumerator() else { return };
        let on_volume: IAudioEndpointVolumeCallback = Listener(own.clone()).into();
        let on_device: IMMNotificationClient = Listener(own.clone()).into();
        let _ = e.RegisterEndpointNotificationCallback(&on_device);
        let mut open: Option<(IMMDevice, IAudioEndpointVolume, String)> = None;
        let mut mic_open: Option<(IMMDevice, IAudioEndpointVolume, String)> = None;
        let mut last = Sound::default();
        let mut watch = false;
        let mut next = Cmd::Refresh;
        // Taken from the queue, but not yet its turn.
        let mut kept = None;
        loop {
            let current = e.GetDefaultAudioEndpoint(eRender, eMultimedia).ok();
            let id = current.as_ref().and_then(|d| d.GetId().ok()).map(take).unwrap_or_default();
            if open.as_ref().map_or("", |o| o.2.as_str()) != id {
                if let Some(o) = open.take() {
                    let _ = o.1.UnregisterControlChangeNotify(&on_volume);
                }
                if let Some(d) = current {
                    if let Ok(v) = d.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) {
                        let _ = v.RegisterControlChangeNotify(&on_volume);
                        open = Some((d, v, id.clone()));
                    }
                }
            }
            let mic_cur = e.GetDefaultAudioEndpoint(eCapture, eCommunications).ok().or_else(|| e.GetDefaultAudioEndpoint(eCapture, eConsole).ok());
            let mic_id = mic_cur.as_ref().and_then(|d| d.GetId().ok()).map(take).unwrap_or_default();
            if mic_open.as_ref().map_or("", |o| o.2.as_str()) != mic_id {
                if let Some(o) = mic_open.take() {
                    let _ = o.1.UnregisterControlChangeNotify(&on_volume);
                }
                if let Some(d) = mic_cur {
                    if let Ok(v) = d.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) {
                        let _ = v.RegisterControlChangeNotify(&on_volume);
                        mic_open = Some((d, v, mic_id));
                    }
                }
            }
            if let Some((d, v, _)) = &open {
                match &next {
                    Cmd::Volume(x) => {
                        let _ = v.SetMasterVolumeLevelScalar(x.clamp(0.0, 1.0), std::ptr::null());
                        let _ = v.SetMute(*x <= 0.001, std::ptr::null());
                    }
                    Cmd::Step(n) => {
                        let now = v.GetMasterVolumeLevelScalar().unwrap_or(0.0);
                        let x = ((now * 100.0).round() + *n as f32) / 100.0;
                        let _ = v.SetMasterVolumeLevelScalar(x.clamp(0.0, 1.0), std::ptr::null());
                        let _ = v.SetMute(x <= 0.001, std::ptr::null());
                    }
                    Cmd::ToggleMute => {
                        let m = v.GetMute().is_ok_and(|m| m.as_bool());
                        let _ = v.SetMute(!m, std::ptr::null());
                    }
                    Cmd::Session(exe, x) => {
                        for (_, s, _) in controls(d).unwrap_or_default().iter().filter(|c| c.2 == *exe) {
                            let _ = s.SetMasterVolume(x.clamp(0.0, 1.0), std::ptr::null());
                            let _ = s.SetMute(false, std::ptr::null());
                        }
                    }
                    Cmd::SessionMute(exe, m) => {
                        for (_, s, _) in controls(d).unwrap_or_default().iter().filter(|c| c.2 == *exe) {
                            let _ = s.SetMute(*m, std::ptr::null());
                        }
                    }
                    _ => {}
                }
            }
            match &next {
                Cmd::Device(id) => {
                    if let Ok(p) = CoCreateInstance::<_, IPolicyConfig>(&POLICY, None, CLSCTX_ALL) {
                        let id = HSTRING::from(id);
                        for role in [eConsole, eMultimedia, eCommunications] {
                            let _ = p.SetDefaultEndpoint(PCWSTR(id.as_ptr()), role).ok();
                        }
                    }
                }
                Cmd::Watch(w) => watch = *w,
                _ => {}
            }
            let mut now = Sound { device: id, devices: devices(&e).unwrap_or_default(), ..Default::default() };
            if let Some((_, mv, _)) = &mic_open {
                now.mic_muted = mv.GetMute().is_ok_and(|m| m.as_bool());
            }
            if let Some((d, v, _)) = &open {
                now.volume = v.GetMasterVolumeLevelScalar().unwrap_or(0.0);
                now.muted = v.GetMute().is_ok_and(|m| m.as_bool());
                if watch {
                    now.sessions = sessions(d);
                }
            }
            if now != last {
                last = now.clone();
                post(now);
            }
            next = match kept.take() {
                Some(c) => c,
                None => match if watch { rx.recv_timeout(Duration::from_millis(900)) } else { rx.recv().map_err(|_| RecvTimeoutError::Disconnected) } {
                    Ok(c) => c,
                    Err(RecvTimeoutError::Timeout) => Cmd::Refresh,
                    Err(_) => break,
                },
            };
            // A dragged slider sends many values; only the latest matters.
            while let Ok(c) = rx.try_recv() {
                match (&next, &c) {
                    (_, Cmd::Refresh) => {}
                    (Cmd::Refresh, _) | (Cmd::Volume(_), Cmd::Volume(_)) => next = c,
                    (Cmd::Session(a, _), Cmd::Session(b, _)) if a == b => next = c,
                    (Cmd::Step(a), Cmd::Step(b)) => next = Cmd::Step(a + b),
                    _ => {
                        kept = Some(c);
                        break;
                    }
                }
            }
        }
        if let Some(o) = mic_open {
            let _ = o.1.UnregisterControlChangeNotify(&on_volume);
        }
        let _ = e.UnregisterEndpointNotificationCallback(&on_device);
    });
    tx
}
pub const BANDS: usize = 5;
static LISTENING: AtomicU32 = AtomicU32::new(0);
static SOURCE_MODE: AtomicU8 = AtomicU8::new(0);

/// Indicates whether live waveform levels come from WASAPI loopback capture or smooth noise fallback.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioSourceMode {
    Idle,
    WasapiLoopback,
    SmoothNoiseFallback,
}

fn set_source_mode(mode: AudioSourceMode) {
    SOURCE_MODE.store(
        match mode {
            AudioSourceMode::Idle => 0,
            AudioSourceMode::WasapiLoopback => 1,
            AudioSourceMode::SmoothNoiseFallback => 2,
        },
        Relaxed,
    );
}

/// Current runtime source mode for live waveform audio levels.
pub fn source_mode() -> AudioSourceMode {
    match SOURCE_MODE.load(Relaxed) {
        1 => AudioSourceMode::WasapiLoopback,
        2 => AudioSourceMode::SmoothNoiseFallback,
        _ => AudioSourceMode::Idle,
    }
}

/// Quiet/loud dynamic scaling with `tanh` soft-cap: quiet sections stay gentle, loud beats swell cleanly.
pub fn scale_dynamic(raw: [f32; BANDS], peak_env: &mut f32, dt_secs: f32) -> [f32; BANDS] {
    let dt = dt_secs.clamp(0.005, 0.25);
    let frame_peak = raw.iter().copied().fold(0.0f32, f32::max);
    let alpha = if frame_peak > *peak_env {
        1.0 - (-dt / 0.08).exp()
    } else {
        1.0 - (-dt / 2.0).exp()
    };
    *peak_env = (*peak_env + (frame_peak - *peak_env) * alpha).max(0.28);
    let gain = (0.68 / *peak_env).clamp(0.85, 1.65);
    std::array::from_fn(|i| {
        let v = raw[i].max(0.0);
        if v <= 1e-4 {
            0.0
        } else {
            (v * gain * 1.35).tanh().clamp(0.0, 1.0)
        }
    })
}

/// 60 ms attack / 300 ms release beat-swell envelope smoothing across all bands.
pub fn smooth_bands(prev: &mut [f32; BANDS], target: &[f32; BANDS], dt_secs: f32) {
    let dt = dt_secs.clamp(0.005, 0.25);
    let attack = 1.0 - (-dt / 0.060).exp();
    let release = 1.0 - (-dt / 0.300).exp();
    for (o, &n) in prev.iter_mut().zip(target) {
        let k = if n > *o { attack } else { release };
        *o = (*o + (n - *o) * k).clamp(0.0, 1.0);
    }
}

fn value_noise_1d(x: f32, seed: u32) -> f32 {
    let hash = |i: i32| -> f32 {
        let mut h = (i as u32).wrapping_mul(0x9E37_79B1) ^ seed.wrapping_mul(0x85EB_CA6B);
        h ^= h >> 13;
        h = h.wrapping_mul(0xC2B2_AE35);
        h ^= h >> 16;
        (h & 0xFFFF) as f32 / 65535.0
    };
    let i0 = x.floor() as i32;
    let f = x - i0 as f32;
    let u = f * f * (3.0 - 2.0 * f);
    hash(i0) * (1.0 - u) + hash(i0 + 1) * u
}

/// Deterministic smooth multi-band Perlin-like noise simulation fallback when WASAPI is silent/unavailable.
pub fn simulated_bands(t_secs: f32) -> [f32; BANDS] {
    const PARAMS: [(f32, f32, f32, u32); BANDS] = [
        (0.75, 0.22, 0.72, 11),
        (1.05, 0.18, 0.66, 29),
        (1.35, 0.18, 0.64, 47),
        (1.75, 0.14, 0.56, 71),
        (2.25, 0.12, 0.50, 97),
    ];
    std::array::from_fn(|b| {
        let (speed, lo, hi, seed) = PARAMS[b];
        let n1 = value_noise_1d(t_secs * speed, seed);
        let n2 = value_noise_1d(t_secs * speed * 2.1 + 7.3, seed + 19);
        let swell = 0.5 + 0.5 * (t_secs * (0.9 + b as f32 * 0.25) + b as f32 * 1.1).sin();
        let mix = (n1 * 0.55 + n2 * 0.30 + swell * 0.15).clamp(0.0, 1.0);
        lo + (hi - lo) * mix
    })
}

/// Listen to what is being played and report how loud each band is, about 30 times a second.
/// Only the loudness leaves this function; the sound itself is thrown away.
pub fn listen(post: Post<[f32; BANDS]>) {
    let me = LISTENING.fetch_add(1, Relaxed) + 1;
    crate::util::thread("levels", move || {
        let started = Instant::now();
        let mut out = [0f32; BANDS];
        while LISTENING.load(Relaxed) == me {
            if capture(me, &post, &mut out, started).is_err() {
                set_source_mode(AudioSourceMode::SmoothNoiseFallback);
                let retry_at = Instant::now() + Duration::from_millis(500);
                let mut last_tick = Instant::now();
                while LISTENING.load(Relaxed) == me && Instant::now() < retry_at {
                    std::thread::sleep(Duration::from_millis(33));
                    let dt = last_tick.elapsed().as_secs_f32();
                    last_tick = Instant::now();
                    let sim = simulated_bands(started.elapsed().as_secs_f32());
                    smooth_bands(&mut out, &sim, dt);
                    post(out);
                }
            } else if LISTENING.load(Relaxed) == me {
                std::thread::sleep(Duration::from_millis(120));
            }
        }
    });
}
pub fn stop_listening() {
    LISTENING.fetch_add(1, Relaxed);
    set_source_mode(AudioSourceMode::Idle);
}

const N: usize = 1024;
fn capture(me: u32, post: &Post<[f32; BANDS]>, out: &mut [f32; BANDS], started: Instant) -> Result<()> {
    unsafe {
        let d = enumerator()?.GetDefaultAudioEndpoint(eRender, eMultimedia)?;
        let c: IAudioClient = d.Activate(CLSCTX_ALL, None)?;
        let f = c.GetMixFormat()?;
        let (channels, rate, bits) = ((*f).nChannels as usize, (*f).nSamplesPerSec as f32, (*f).wBitsPerSample);
        let r = c.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, 2_000_000, 0, f, None);
        CoTaskMemFree(Some(f as _));
        r?;
        // The shared mix is always 32-bit float.
        if bits != 32 || channels == 0 {
            return Err(windows::Win32::Foundation::E_FAIL.into());
        }
        let cap: IAudioCaptureClient = c.GetService()?;
        c.Start()?;
        let mut ring = [0f32; N];
        let mut at = 0;
        let mut peak_env = 0.35f32;
        let mut silent_frames = 0u32;
        let mut last_tick = Instant::now();
        while LISTENING.load(Relaxed) == me {
            std::thread::sleep(Duration::from_millis(33));
            let dt = last_tick.elapsed().as_secs_f32();
            last_tick = Instant::now();
            let mut any = false;
            while cap.GetNextPacketSize()? > 0 {
                let (mut p, mut n, mut flags) = (std::ptr::null_mut(), 0u32, 0u32);
                cap.GetBuffer(&mut p, &mut n, &mut flags, None, None)?;
                let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || p.is_null();
                for i in 0..n as usize {
                    let s = if silent { 0.0 } else { (0..channels).map(|k| *(p as *const f32).add(i * channels + k)).sum::<f32>() / channels as f32 };
                    ring[at] = s;
                    at = (at + 1) % N;
                }
                any |= n > 0 && !silent;
                cap.ReleaseBuffer(n)?;
            }
            let raw = if any { bands(&ring, at, rate) } else { [0.0; BANDS] };
            let audible = any && raw.iter().any(|&v| v > 0.015);
            let target = if audible {
                silent_frames = 0;
                set_source_mode(AudioSourceMode::WasapiLoopback);
                scale_dynamic(raw, &mut peak_env, dt)
            } else {
                silent_frames = silent_frames.saturating_add(1);
                if silent_frames >= 6 {
                    set_source_mode(AudioSourceMode::SmoothNoiseFallback);
                    simulated_bands(started.elapsed().as_secs_f32())
                } else {
                    [0.0; BANDS]
                }
            };
            smooth_bands(out, &target, dt);
            post(*out);
        }
        c.Stop()
    }
}

/// Loudness of five bands, 0–1, from the last `N` samples (stack-only, zero heap allocations).
fn bands(ring: &[f32], at: usize, rate: f32) -> [f32; BANDS] {
    let mut re = [0f32; N];
    let mut im = [0f32; N];
    for i in 0..N {
        re[i] = ring[(at + i) % N] * (0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / N as f32).cos());
    }
    fft(&mut re, &mut im);
    const EDGES: [f32; BANDS + 1] = [50.0, 160.0, 400.0, 1000.0, 3000.0, 10000.0];
    std::array::from_fn(|b| {
        let i = |hz: f32| ((hz * N as f32 / rate) as usize).clamp(1, N / 2 - 1);
        let (lo, hi) = (i(EDGES[b]), i(EDGES[b + 1]).max(i(EDGES[b]) + 1));
        let peak = (lo..hi).map(|k| re[k].hypot(im[k])).fold(0.0, f32::max) / (N as f32 / 4.0);
        // Music gets quieter towards the treble; lift it so that all bars dance.
        let db = 20.0 * (peak * (1.0 + b as f32 * 0.9)).max(1e-6).log10();
        ((db + 52.0) / 46.0).clamp(0.0, 1.0)
    })
}
fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let (ws, wc) = (-std::f32::consts::TAU / len as f32).sin_cos();
        for s in (0..n).step_by(len) {
            let (mut cr, mut ci) = (1.0f32, 0.0f32);
            for k in s..s + len / 2 {
                let m = k + len / 2;
                let (tr, ti) = (re[m] * cr - im[m] * ci, re[m] * ci + im[m] * cr);
                (re[m], im[m]) = (re[k] - tr, im[k] - ti);
                re[k] += tr;
                im[k] += ti;
                (cr, ci) = (cr * wc - ci * ws, cr * ws + ci * wc);
            }
        }
        len <<= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_tone_lights_up_its_band() {
        for (hz, band) in [(90.0, 0), (250.0, 1), (700.0, 2), (2000.0, 3), (6000.0, 4)] {
            let ring: Vec<f32> = (0..N).map(|i| (std::f32::consts::TAU * hz * i as f32 / 48000.0).sin() * 0.5).collect();
            let b = bands(&ring, 0, 48000.0);
            let top = (0..BANDS).max_by(|x, y| b[*x].total_cmp(&b[*y])).unwrap();
            assert_eq!(top, band, "{hz} Hz: {b:?}");
        }
        assert_eq!(bands(&vec![0.0; N], 0, 48000.0), [0.0; BANDS]);
    }
    #[test]
    fn attack_release_and_simulated_noise_behave_smoothly() {
        let mut attack = [0.0; BANDS];
        smooth_bands(&mut attack, &[1.0; BANDS], 0.033);
        let mut release = [1.0; BANDS];
        smooth_bands(&mut release, &[0.0; BANDS], 0.033);
        // 60ms attack rises much faster than 300ms release decays.
        assert!(attack[0] > 0.35 && attack[0] < 0.55, "attack: {}", attack[0]);
        assert!(release[0] > 0.85 && release[0] < 0.95, "release: {}", release[0]);

        let a = simulated_bands(1.0);
        let b = simulated_bands(1.033);
        for i in 0..BANDS {
            assert!((0.0..=1.0).contains(&a[i]));
            assert!((a[i] - b[i]).abs() < 0.15, "band {i} jumped too quickly: {} -> {}", a[i], b[i]);
        }
    }
}
