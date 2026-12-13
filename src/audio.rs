//! Audio engine: owns every Core Audio COM object on one dedicated MTA thread.
//!
//! Other threads talk to it through `AudioHandle` (request/reply with a timeout,
//! so a wedged audio service can never hang the UI or the hotkey path).
//! Windows device notifications are debounced (plugging one USB interface can
//! fire dozens of callbacks) and a 15 s safety re-scan catches anything missed.
//! If the audio service restarts, the enumerator is rebuilt automatically.

use crate::logf;
use crossbeam_channel::{bounded, unbounded, Receiver, RecvTimeoutError, Sender};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::ffi::c_void;
use std::time::{Duration, Instant};
use windows::core::{implement, Interface, GUID, PCWSTR};
use windows::Win32::Devices::FunctionDiscovery::{
    PKEY_DeviceInterface_FriendlyName, PKEY_Device_DeviceDesc, PKEY_Device_FriendlyName,
};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::Endpoints::{IAudioEndpointVolume, IAudioMeterInformation};
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;

// ---------------------------------------------------------------- public types

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "lowercase")]
pub enum Flow {
    Playback,
    Recording,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum DevState {
    Active,
    Disabled,
    Unplugged,
    Absent,
}

#[derive(Clone, Debug, Serialize)]
pub struct Device {
    pub id: String,
    pub flow: Flow,
    /// Full name, e.g. "Speakers (Scarlett 2i2 USB)"
    pub name: String,
    /// Endpoint name, e.g. "Speakers" (user-renamable)
    pub desc: String,
    /// Hardware name, e.g. "Scarlett 2i2 USB"
    pub iface: String,
    pub state: DevState,
    pub form: &'static str,
    pub default: bool,
    pub comms: bool,
    pub volume: f32,
    pub muted: bool,
}

/// How a `Device` arrives over the pipe: `form` is one of a fixed set of names (see
/// `form_name`), mapped back to its static str.
#[derive(Deserialize)]
struct DeviceWire {
    id: String,
    flow: Flow,
    name: String,
    desc: String,
    iface: String,
    state: DevState,
    form: String,
    default: bool,
    comms: bool,
    volume: f32,
    muted: bool,
}

// by hand: deriving would tie the deserializer's lifetime to `'static` because of `form`
impl<'de> Deserialize<'de> for Device {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Device, D::Error> {
        DeviceWire::deserialize(d).map(Device::from)
    }
}

impl From<DeviceWire> for Device {
    fn from(w: DeviceWire) -> Device {
        let form = match w.form.as_str() {
            "speakers" => "speakers",
            "line" => "line",
            "headphones" => "headphones",
            "microphone" => "microphone",
            "headset" => "headset",
            "handset" => "handset",
            "digital" => "digital",
            "display" => "display",
            "network" => "network",
            _ => "speakers",
        };
        Device {
            id: w.id,
            flow: w.flow,
            name: w.name,
            desc: w.desc,
            iface: w.iface,
            state: w.state,
            form,
            default: w.default,
            comms: w.comms,
            volume: w.volume,
            muted: w.muted,
        }
    }
}

impl Device {
    pub fn active(&self) -> bool {
        self.state == DevState::Active
    }
    /// Equality that ignores volume/mute (those are streamed separately).
    fn same(&self, o: &Device) -> bool {
        self.id == o.id
            && self.name == o.name
            && self.desc == o.desc
            && self.iface == o.iface
            && self.state == o.state
            && self.form == o.form
            && self.default == o.default
            && self.comms == o.comms
            && self.muted == o.muted
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Roles {
    pub default: bool,
    pub comms: bool,
}

pub enum AudioEvent {
    Devices(Vec<Device>),
    /// (id, peak 0..1, volume 0..1, muted)
    Levels(Vec<(String, f32, f32, bool)>),
}

/// The default endpoint's state right after a relative volume change.
pub struct VolumeNow {
    pub id: String,
    pub name: String,
    pub level: f32,
    pub muted: bool,
}

type Reply<T> = Sender<Result<T, String>>;

enum Req {
    Changed,
    Metering(bool),
    List(bool, Reply<Vec<Device>>),
    SetDefault(String, Roles, Reply<()>),
    SetVolume(String, f32, Reply<()>),
    SetMute(String, bool, Reply<()>),
    ToggleMuteDefault(Flow, Reply<(String, bool)>),
    StepVolume(Flow, f32, Reply<VolumeNow>),
    SetEnabled(String, bool, Reply<()>),
}

#[derive(Clone)]
pub struct AudioHandle {
    tx: Sender<Req>,
}

impl AudioHandle {
    fn call<T>(&self, make: impl FnOnce(Reply<T>) -> Req) -> Result<T, String> {
        let (rtx, rrx) = bounded(1);
        self.tx.send(make(rtx)).map_err(|_| "Audio engine stopped".to_string())?;
        rrx.recv_timeout(Duration::from_secs(5)).map_err(|_| "Windows audio is not responding".to_string())?
    }
    pub fn list(&self, include_absent: bool) -> Result<Vec<Device>, String> {
        self.call(|r| Req::List(include_absent, r))
    }
    pub fn set_default(&self, id: &str, roles: Roles) -> Result<(), String> {
        self.call(|r| Req::SetDefault(id.to_string(), roles, r))
    }
    pub fn set_volume(&self, id: &str, v: f32) -> Result<(), String> {
        self.call(|r| Req::SetVolume(id.to_string(), v, r))
    }
    pub fn set_mute(&self, id: &str, m: bool) -> Result<(), String> {
        self.call(|r| Req::SetMute(id.to_string(), m, r))
    }
    /// Returns (device name, now muted)
    pub fn toggle_mute_default(&self, flow: Flow) -> Result<(String, bool), String> {
        self.call(|r| Req::ToggleMuteDefault(flow, r))
    }
    /// Move the default device's volume by `delta` (a fraction, clamped to 0..=1). Like the
    /// Windows tray, this leaves mute alone: the caller reports `muted` back to the user.
    pub fn step_volume(&self, flow: Flow, delta: f32) -> Result<VolumeNow, String> {
        self.call(|r| Req::StepVolume(flow, delta, r))
    }
    pub fn set_enabled(&self, id: &str, enabled: bool) -> Result<(), String> {
        self.call(|r| Req::SetEnabled(id.to_string(), enabled, r))
    }
    pub fn metering(&self, on: bool) {
        let _ = self.tx.send(Req::Metering(on));
    }
    pub fn rescan(&self) {
        let _ = self.tx.send(Req::Changed);
    }
}

pub fn spawn(events: Sender<AudioEvent>) -> AudioHandle {
    let (tx, rx) = unbounded();
    let tx2 = tx.clone();
    std::thread::Builder::new()
        .name("audio".into())
        .spawn(move || {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            Worker {
                tx: tx2,
                events,
                core: None,
                last: Vec::new(),
                ifaces: HashMap::new(),
                metering: false,
                last_levels: Vec::new(),
            }
            .run(rx);
        })
        .expect("spawn audio thread");
    AudioHandle { tx }
}

// ---------------------------------------------------------------- COM plumbing

mod policy {
    #![allow(non_snake_case, dead_code)]
    use std::ffi::c_void;
    use windows::core::{interface, IUnknown, IUnknown_Vtbl, HRESULT, PCWSTR};
    use windows::Win32::Media::Audio::ERole;

    /// Undocumented but stable since Vista; used by every audio switcher in existence.
    #[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
    pub unsafe trait IPolicyConfig: IUnknown {
        pub fn GetMixFormat(&self, id: PCWSTR, fmt: *mut *mut c_void) -> HRESULT;
        pub fn GetDeviceFormat(&self, id: PCWSTR, default: i32, fmt: *mut *mut c_void) -> HRESULT;
        pub fn ResetDeviceFormat(&self, id: PCWSTR) -> HRESULT;
        pub fn SetDeviceFormat(&self, id: PCWSTR, a: *mut c_void, b: *mut c_void) -> HRESULT;
        pub fn GetProcessingPeriod(&self, id: PCWSTR, default: i32, a: *mut i64, b: *mut i64) -> HRESULT;
        pub fn SetProcessingPeriod(&self, id: PCWSTR, a: *mut i64) -> HRESULT;
        pub fn GetShareMode(&self, id: PCWSTR, m: *mut c_void) -> HRESULT;
        pub fn SetShareMode(&self, id: PCWSTR, m: *mut c_void) -> HRESULT;
        pub fn GetPropertyValue(&self, id: PCWSTR, key: *const c_void, v: *mut c_void) -> HRESULT;
        pub fn SetPropertyValue(&self, id: PCWSTR, key: *const c_void, v: *mut c_void) -> HRESULT;
        pub fn SetDefaultEndpoint(&self, id: PCWSTR, role: ERole) -> HRESULT;
        pub fn SetEndpointVisibility(&self, id: PCWSTR, visible: i32) -> HRESULT;
    }
}
use policy::IPolicyConfig;

const CLSID_POLICY_CONFIG: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
const PKEY_FORM_FACTOR: PROPERTYKEY =
    PROPERTYKEY { fmtid: GUID::from_u128(0x1da5d803_d492_4edd_8c23_e0c0ffee7f0e), pid: 0 };

#[implement(IMMNotificationClient)]
struct Notifier {
    tx: Sender<Req>,
}

impl IMMNotificationClient_Impl for Notifier_Impl {
    fn OnDeviceStateChanged(&self, _id: &PCWSTR, _state: DEVICE_STATE) -> windows::core::Result<()> {
        let _ = self.tx.send(Req::Changed);
        Ok(())
    }
    fn OnDeviceAdded(&self, _id: &PCWSTR) -> windows::core::Result<()> {
        let _ = self.tx.send(Req::Changed);
        Ok(())
    }
    fn OnDeviceRemoved(&self, _id: &PCWSTR) -> windows::core::Result<()> {
        let _ = self.tx.send(Req::Changed);
        Ok(())
    }
    fn OnDefaultDeviceChanged(&self, _f: EDataFlow, _r: ERole, _id: &PCWSTR) -> windows::core::Result<()> {
        let _ = self.tx.send(Req::Changed);
        Ok(())
    }
    fn OnPropertyValueChanged(&self, _id: &PCWSTR, key: &PROPERTYKEY) -> windows::core::Result<()> {
        // Some drivers spam unrelated property changes; only names/form factor matter.
        let k = *key;
        let relevant =
            [PKEY_Device_FriendlyName, PKEY_Device_DeviceDesc, PKEY_DeviceInterface_FriendlyName, PKEY_FORM_FACTOR]
                .iter()
                .any(|p| p.fmtid == k.fmtid && p.pid == k.pid);
        if relevant {
            let _ = self.tx.send(Req::Changed);
        }
        Ok(())
    }
}

struct Core {
    en: IMMDeviceEnumerator,
    client: IMMNotificationClient,
}

impl Core {
    fn new(tx: Sender<Req>) -> windows::core::Result<Core> {
        unsafe {
            let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let client: IMMNotificationClient = Notifier { tx }.into();
            en.RegisterEndpointNotificationCallback(&client)?;
            Ok(Core { en, client })
        }
    }
}

impl Drop for Core {
    fn drop(&mut self) {
        unsafe {
            let _ = self.en.UnregisterEndpointNotificationCallback(&self.client);
        }
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn err(e: windows::core::Error) -> String {
    let m = e.message();
    if m.is_empty() {
        format!("{:?}", e.code())
    } else {
        m.to_string()
    }
}

unsafe fn device_id(d: &IMMDevice) -> windows::core::Result<String> {
    let p = d.GetId()?;
    let s = p.to_string().unwrap_or_default();
    CoTaskMemFree(Some(p.0 as *const c_void));
    Ok(s)
}

unsafe fn prop_string(store: &IPropertyStore, key: &PROPERTYKEY) -> String {
    match store.GetValue(key) {
        Ok(v) => v.to_string(),
        Err(_) => String::new(),
    }
}

unsafe fn prop_u32(store: &IPropertyStore, key: &PROPERTYKEY) -> Option<u32> {
    store.GetValue(key).ok().and_then(|v| u32::try_from(&v).ok())
}

fn form_name(ff: Option<u32>, flow: Flow, name: &str) -> &'static str {
    let n = name.to_lowercase();
    match ff {
        Some(1) => "speakers",
        Some(2) => "line",
        Some(3) => "headphones",
        Some(4) => "microphone",
        Some(5) => "headset",
        Some(6) => "handset",
        Some(7) | Some(8) => "digital",
        Some(9) => "display",
        Some(0) => "network",
        _ if n.contains("headset") || n.contains("hands-free") => "headset",
        _ if n.contains("headphone") || n.contains("earphone") => "headphones",
        _ if flow == Flow::Recording => "microphone",
        _ => "speakers",
    }
}

fn state_of(s: DEVICE_STATE) -> DevState {
    match s.0 & 0xF {
        x if x & DEVICE_STATE_ACTIVE.0 != 0 => DevState::Active,
        x if x & DEVICE_STATE_DISABLED.0 != 0 => DevState::Disabled,
        x if x & DEVICE_STATE_UNPLUGGED.0 != 0 => DevState::Unplugged,
        _ => DevState::Absent,
    }
}

// ---------------------------------------------------------------- worker

struct Ifaces {
    vol: IAudioEndpointVolume,
    meter: Option<IAudioMeterInformation>,
}

struct Worker {
    tx: Sender<Req>,
    events: Sender<AudioEvent>,
    core: Option<Core>,
    last: Vec<Device>,
    /// Quantised copy of the last levels sent, so silence costs no IPC or repaint.
    last_levels: Vec<(String, u16, u16, bool)>,
    ifaces: HashMap<String, Ifaces>,
    metering: bool,
}

const DEBOUNCE: Duration = Duration::from_millis(150);
const DEBOUNCE_MAX: Duration = Duration::from_millis(800);
const SAFETY_SCAN: Duration = Duration::from_secs(15);
const METER_TICK: Duration = Duration::from_millis(50);

impl Worker {
    fn run(mut self, rx: Receiver<Req>) {
        let now = Instant::now();
        let mut dirty: Option<(Instant, Instant)> = None; // (first, last) change seen
        let mut next_retry = now;
        let mut next_safety = now + SAFETY_SCAN;
        let mut next_meter = now;
        let mut retry_delay = Duration::from_millis(500);

        loop {
            let now = Instant::now();
            if self.core.is_none() && now >= next_retry {
                match Core::new(self.tx.clone()) {
                    Ok(c) => {
                        logf!("audio: enumerator ready");
                        self.core = Some(c);
                        self.ifaces.clear();
                        retry_delay = Duration::from_millis(500);
                        self.rescan(true);
                    }
                    Err(e) => {
                        logf!("audio: enumerator unavailable ({}), retrying", err(e));
                        next_retry = now + retry_delay;
                        retry_delay = (retry_delay * 2).min(Duration::from_secs(10));
                    }
                }
            }

            let mut deadline = next_safety;
            if self.core.is_none() {
                deadline = deadline.min(next_retry);
            }
            if let Some((first, last)) = dirty {
                deadline = deadline.min((last + DEBOUNCE).min(first + DEBOUNCE_MAX));
            }
            if self.metering && self.core.is_some() {
                deadline = deadline.min(next_meter);
            }

            match rx.recv_deadline(deadline) {
                Ok(Req::Changed) => {
                    let t = Instant::now();
                    dirty = Some(dirty.map_or((t, t), |(f, _)| (f, t)));
                }
                Ok(Req::Metering(on)) => {
                    self.metering = on;
                    self.last_levels.clear(); // a freshly opened window needs one full frame
                    next_meter = Instant::now();
                }
                Ok(req) => self.handle(req),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }

            let now = Instant::now();
            if let Some((first, last)) = dirty {
                if now >= (last + DEBOUNCE).min(first + DEBOUNCE_MAX) {
                    dirty = None;
                    self.rescan(false);
                }
            }
            if now >= next_safety {
                next_safety = now + SAFETY_SCAN;
                self.rescan(false);
            }
            if self.metering && now >= next_meter {
                next_meter = now + METER_TICK;
                self.poll_levels();
            }
        }
    }

    /// Re-read devices; emit only when something the UI cares about changed.
    fn rescan(&mut self, force: bool) {
        let Some(core) = &self.core else { return };
        match unsafe { list_devices(&core.en, false) } {
            Ok(devs) => {
                // keep per-device volume/meter interfaces for active endpoints
                let en = core.en.clone();
                self.ifaces.retain(|id, _| devs.iter().any(|d| d.active() && &d.id == id));
                for d in devs.iter().filter(|d| d.active()) {
                    if !self.ifaces.contains_key(&d.id) {
                        if let Some(i) = unsafe { open_ifaces(&en, &d.id) } {
                            self.ifaces.insert(d.id.clone(), i);
                        }
                    }
                }
                let changed = force
                    || devs.len() != self.last.len()
                    || devs.iter().zip(self.last.iter()).any(|(a, b)| !a.same(b));
                if changed {
                    self.last = devs.clone();
                    let _ = self.events.send(AudioEvent::Devices(devs));
                }
            }
            Err(e) => {
                logf!("audio: enumeration failed ({}), rebuilding enumerator", err(e));
                self.core = None;
            }
        }
    }

    fn poll_levels(&mut self) {
        let mut out = Vec::with_capacity(self.ifaces.len());
        let mut broken = false;
        for (id, i) in &self.ifaces {
            unsafe {
                let vol = match i.vol.GetMasterVolumeLevelScalar() {
                    Ok(v) => v,
                    Err(_) => {
                        broken = true;
                        continue;
                    }
                };
                let muted = i.vol.GetMute().map(|b| b.as_bool()).unwrap_or(false);
                let peak = i.meter.as_ref().and_then(|m| m.GetPeakValue().ok()).unwrap_or(0.0);
                out.push((id.clone(), peak, vol, muted));
            }
        }
        if broken {
            let _ = self.tx.send(Req::Changed);
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        let q: Vec<(String, u16, u16, bool)> =
            out.iter().map(|(id, p, v, m)| (id.clone(), (p * 400.0) as u16, (v * 1000.0) as u16, *m)).collect();
        if q != self.last_levels {
            self.last_levels = q;
            let _ = self.events.send(AudioEvent::Levels(out));
        }
    }

    fn handle(&mut self, req: Req) {
        let Some(core) = &self.core else {
            let msg = "Windows audio service is unavailable".to_string();
            match req {
                Req::List(_, r) => drop(r.send(Err(msg))),
                Req::SetDefault(_, _, r)
                | Req::SetVolume(_, _, r)
                | Req::SetMute(_, _, r)
                | Req::SetEnabled(_, _, r) => drop(r.send(Err(msg))),
                Req::ToggleMuteDefault(_, r) => drop(r.send(Err(msg))),
                Req::StepVolume(_, _, r) => drop(r.send(Err(msg))),
                _ => {}
            }
            return;
        };
        let en = core.en.clone();
        match req {
            Req::List(absent, r) => {
                let _ = r.send(unsafe { list_devices(&en, absent) }.map_err(err));
            }
            Req::SetDefault(id, roles, r) => {
                let res = unsafe { set_default(&en, &id, roles) };
                if let Err(e) = &res {
                    logf!("audio: set default {} failed: {}", id, e);
                }
                let _ = r.send(res);
                let _ = self.tx.send(Req::Changed);
            }
            Req::SetVolume(id, v, r) => {
                let res = self.with_vol(&en, &id, |vol| unsafe {
                    vol.SetMasterVolumeLevelScalar(v.clamp(0.0, 1.0), std::ptr::null())
                });
                let _ = r.send(res);
            }
            Req::SetMute(id, m, r) => {
                let res = self.with_vol(&en, &id, |vol| unsafe { vol.SetMute(m, std::ptr::null()) });
                let _ = r.send(res);
                let _ = self.tx.send(Req::Changed);
            }
            Req::ToggleMuteDefault(flow, r) => {
                let res = (|| unsafe {
                    let df = if flow == Flow::Playback { eRender } else { eCapture };
                    let dev = en.GetDefaultAudioEndpoint(df, eConsole).map_err(|_| "No default device".to_string())?;
                    let id = device_id(&dev).map_err(err)?;
                    let vol: IAudioEndpointVolume = dev.Activate(CLSCTX_ALL, None).map_err(err)?;
                    let now = !vol.GetMute().map_err(err)?.as_bool();
                    vol.SetMute(now, std::ptr::null()).map_err(err)?;
                    let store = dev.OpenPropertyStore(STGM_READ).map_err(err)?;
                    let _ = id;
                    Ok((prop_string(&store, &PKEY_Device_FriendlyName), now))
                })();
                let _ = r.send(res);
                let _ = self.tx.send(Req::Changed);
            }
            Req::StepVolume(flow, delta, r) => {
                // Read-modify-write on the default endpoint resolved now, so a device that was
                // unplugged or swapped mid-scroll is simply followed or reported as an error.
                let res = (|| unsafe {
                    let df = if flow == Flow::Playback { eRender } else { eCapture };
                    let dev = en.GetDefaultAudioEndpoint(df, eConsole).map_err(|_| "No default device".to_string())?;
                    let id = device_id(&dev).map_err(err)?;
                    let vol: IAudioEndpointVolume = dev.Activate(CLSCTX_ALL, None).map_err(err)?;
                    let level = (vol.GetMasterVolumeLevelScalar().map_err(err)? + delta).clamp(0.0, 1.0);
                    vol.SetMasterVolumeLevelScalar(level, std::ptr::null()).map_err(err)?;
                    let muted = vol.GetMute().map(|b| b.as_bool()).unwrap_or(false);
                    let store = dev.OpenPropertyStore(STGM_READ).map_err(err)?;
                    Ok(VolumeNow { id, name: prop_string(&store, &PKEY_Device_FriendlyName), level, muted })
                })();
                let _ = r.send(res);
            }
            Req::SetEnabled(id, on, r) => {
                let res = unsafe {
                    CoCreateInstance::<_, IPolicyConfig>(&CLSID_POLICY_CONFIG, None, CLSCTX_ALL).map_err(err).and_then(
                        |pc| {
                            let w = wide(&id);
                            pc.SetEndpointVisibility(PCWSTR(w.as_ptr()), on as i32).ok().map_err(err)
                        },
                    )
                };
                let _ = r.send(res);
                let _ = self.tx.send(Req::Changed);
            }
            Req::Changed | Req::Metering(_) => {}
        }
    }

    fn with_vol(
        &mut self,
        en: &IMMDeviceEnumerator,
        id: &str,
        f: impl FnOnce(&IAudioEndpointVolume) -> windows::core::Result<()>,
    ) -> Result<(), String> {
        if !self.ifaces.contains_key(id) {
            let i = unsafe { open_ifaces(en, id) }.ok_or("Device is not connected")?;
            self.ifaces.insert(id.to_string(), i);
        }
        let res = f(&self.ifaces[id].vol);
        if res.is_err() {
            self.ifaces.remove(id);
        }
        res.map_err(err)
    }
}

unsafe fn open_ifaces(en: &IMMDeviceEnumerator, id: &str) -> Option<Ifaces> {
    let w = wide(id);
    let dev = en.GetDevice(PCWSTR(w.as_ptr())).ok()?;
    let vol: IAudioEndpointVolume = dev.Activate(CLSCTX_ALL, None).ok()?;
    let meter: Option<IAudioMeterInformation> = dev.Activate(CLSCTX_ALL, None).ok();
    Some(Ifaces { vol, meter })
}

unsafe fn default_id(en: &IMMDeviceEnumerator, flow: EDataFlow, role: ERole) -> Option<String> {
    en.GetDefaultAudioEndpoint(flow, role).ok().and_then(|d| device_id(&d).ok())
}

unsafe fn list_devices(en: &IMMDeviceEnumerator, include_absent: bool) -> windows::core::Result<Vec<Device>> {
    let mask = if include_absent {
        DEVICE_STATE(0xF)
    } else {
        DEVICE_STATE(DEVICE_STATE_ACTIVE.0 | DEVICE_STATE_DISABLED.0 | DEVICE_STATE_UNPLUGGED.0)
    };
    let coll = en.EnumAudioEndpoints(eAll, mask)?;
    let defs = [
        default_id(en, eRender, eConsole),
        default_id(en, eRender, eCommunications),
        default_id(en, eCapture, eConsole),
        default_id(en, eCapture, eCommunications),
    ];
    let mut out = Vec::new();
    for i in 0..coll.GetCount()? {
        let Ok(dev) = coll.Item(i) else { continue };
        let Ok(id) = device_id(&dev) else { continue };
        let flow = match dev.cast::<IMMEndpoint>().and_then(|e| e.GetDataFlow()) {
            Ok(f) if f == eCapture => Flow::Recording,
            Ok(_) => Flow::Playback,
            Err(_) => continue,
        };
        let state = state_of(dev.GetState().unwrap_or(DEVICE_STATE(0)));
        let (name, desc, iface, ff) = match dev.OpenPropertyStore(STGM_READ) {
            Ok(s) => (
                prop_string(&s, &PKEY_Device_FriendlyName),
                prop_string(&s, &PKEY_Device_DeviceDesc),
                prop_string(&s, &PKEY_DeviceInterface_FriendlyName),
                prop_u32(&s, &PKEY_FORM_FACTOR),
            ),
            Err(_) => Default::default(),
        };
        let (volume, muted) = if state == DevState::Active {
            match dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) {
                Ok(v) => {
                    (v.GetMasterVolumeLevelScalar().unwrap_or(0.0), v.GetMute().map(|b| b.as_bool()).unwrap_or(false))
                }
                Err(_) => (0.0, false),
            }
        } else {
            (0.0, false)
        };
        let base = if flow == Flow::Playback { 0 } else { 2 };
        let name = if name.is_empty() { desc.clone() } else { name };
        out.push(Device {
            default: defs[base].as_deref() == Some(id.as_str()),
            comms: defs[base + 1].as_deref() == Some(id.as_str()),
            form: form_name(ff, flow, &name),
            id,
            flow,
            name,
            desc,
            iface,
            state,
            volume,
            muted,
        });
    }
    // Stable order: flow, active first, then name.
    out.sort_by(|a, b| {
        (a.flow as u8, a.state != DevState::Active, a.name.to_lowercase()).cmp(&(
            b.flow as u8,
            b.state != DevState::Active,
            b.name.to_lowercase(),
        ))
    });
    Ok(out)
}

unsafe fn set_default(en: &IMMDeviceEnumerator, id: &str, roles: Roles) -> Result<(), String> {
    let w = wide(id);
    let dev = en.GetDevice(PCWSTR(w.as_ptr())).map_err(|_| "Device no longer exists".to_string())?;
    if state_of(dev.GetState().map_err(err)?) != DevState::Active {
        return Err("Device is not connected".into());
    }
    let pc: IPolicyConfig = CoCreateInstance(&CLSID_POLICY_CONFIG, None, CLSCTX_ALL).map_err(err)?;
    let mut set = Vec::new();
    if roles.default {
        set.extend([eConsole, eMultimedia]);
    }
    if roles.comms {
        set.push(eCommunications);
    }
    for role in set {
        pc.SetDefaultEndpoint(PCWSTR(w.as_ptr()), role).ok().map_err(err)?;
    }
    Ok(())
}
