//! Finding a remembered device among the ones that are connected right now.
//!
//! Order of preference, considering only ACTIVE devices of the same direction:
//!   1. same endpoint id (the normal case)
//!   2. same full name, e.g. "Earphones (Scarlett 2i2 USB)"  (id changed: replug, new port, driver reinstall)
//!   3. same hardware name + endpoint name                    (full name formatting changed)
//!   4. same hardware name, if exactly one endpoint has it    (endpoint renamed by the user)
//!
//! Windows keeps every endpoint it has ever seen (often 100+ stale ones), which is
//! why only active devices are considered after step 1.

use crate::audio::Device;
use crate::config::{Action, Config, DeviceRef};

fn eq(a: &str, b: &str) -> bool {
    !a.is_empty() && a.eq_ignore_ascii_case(b)
}

pub fn resolve<'a>(r: &DeviceRef, devs: &'a [Device]) -> Option<&'a Device> {
    let active = || devs.iter().filter(|d| d.flow == r.flow && d.active());
    if let Some(d) = active().find(|d| d.id == r.id) {
        return Some(d);
    }
    if let Some(d) = active().find(|d| eq(&d.name, &r.name)) {
        return Some(d);
    }
    if let Some(d) = active().find(|d| eq(&d.iface, &r.iface) && eq(&d.desc, &r.desc)) {
        return Some(d);
    }
    let mut by_hw = active().filter(|d| eq(&d.iface, &r.iface));
    match (by_hw.next(), by_hw.next()) {
        (Some(d), None) => Some(d),
        _ => None,
    }
}

/// Point every remembered device at its current id/name. Returns true if anything changed.
pub fn heal(cfg: &mut Config, devs: &[Device]) -> bool {
    let mut changed = false;
    let mut fix = |r: &mut DeviceRef| {
        if let Some(d) = resolve(r, devs) {
            let fresh = DeviceRef::of(d);
            if *r != fresh {
                crate::logf!("heal: '{}' {} -> {}", r.name, r.id, fresh.id);
                *r = fresh;
                changed = true;
            }
        }
    };
    for h in &mut cfg.hotkeys {
        if let Action::Switch { device, .. } = &mut h.action {
            fix(device);
        }
    }
    cfg.favourites.iter_mut().for_each(&mut fix);
    cfg.device_order.iter_mut().for_each(&mut fix);
    cfg.priority_playback.devices.iter_mut().for_each(&mut fix);
    cfg.priority_recording.devices.iter_mut().for_each(&mut fix);

    // Two entries may now point at the same device: keep the first.
    for list in [
        &mut cfg.favourites,
        &mut cfg.device_order,
        &mut cfg.priority_playback.devices,
        &mut cfg.priority_recording.devices,
    ] {
        let before = list.len();
        let mut seen = std::collections::HashSet::new();
        list.retain(|r| seen.insert(r.id.clone()));
        changed |= list.len() != before;
    }
    changed
}

/// Sort devices by the user's saved order (stable: unordered devices keep their
/// existing active-first, alphabetical order after the ordered ones).
pub fn apply_order(devs: &mut [Device], order: &[DeviceRef]) {
    let mut rank = std::collections::HashMap::new();
    for (i, r) in order.iter().enumerate() {
        let hit = devs.iter().find(|d| d.id == r.id).or_else(|| resolve(r, devs));
        if let Some(d) = hit {
            rank.entry(d.id.clone()).or_insert(i);
        }
    }
    devs.sort_by_key(|d| (d.flow as u8, rank.get(&d.id).copied().unwrap_or(usize::MAX)));
}
