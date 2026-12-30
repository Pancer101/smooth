//! Battery readings of connected peripherals. Unknown levels never stand in for zero.
use crate::airpods::{self, Levels, Target};
use crate::bluetooth::{Bluetooth, DeviceKind};
use crate::i18n::tr;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Battery {
    pub name: String,
    pub kind: DeviceKind,
    /// Windows groups the interfaces of one physical device under this ID. Zero if unavailable.
    pub container: u128,
    /// Connected Bluetooth devices may have no reported charge.
    pub percent: Option<u8>,
    pub charging: bool,
    pub airpods: Option<Levels>,
}

impl Battery {
    pub fn level(&self) -> String {
        match self.percent {
            Some(p) if self.airpods.is_some() => format!("≈{}", crate::i18n::percent(p)),
            Some(p) => crate::i18n::percent(p),
            None => tr("Connected").into(),
        }
    }

    pub fn detail(&self) -> String {
        let label = |level: String, charging| if charging { format!("{level} ({})", tr("Charging")) } else { level };
        match self.airpods {
            Some(parts) => parts.parts().map(|(name, c)| label(format!("{name} ≈{}", crate::i18n::percent(c.percent)), c.charging)).collect::<Vec<_>>().join(" · "),
            None => label(self.level(), self.charging),
        }
    }
}

/// Keep the two sources separate. Windows Gaming Input does not give a container ID.
#[derive(Debug, Default)]
pub struct Receivers {
    pub hid: Vec<Battery>,
    pub controllers: Vec<Battery>,
}

impl Receivers {
    /// Direct readings take priority over estimates. An estimate must still match the active pair.
    pub fn merge(&self, devices: &[Bluetooth], show_without_level: bool, estimate: Option<(Target, Levels)>) -> Vec<Battery> {
        let connected = devices.iter().filter(|d| d.connected);
        let entry = |d: &Bluetooth| Battery { name: d.name.clone(), kind: d.kind, container: d.container, percent: d.battery, charging: false, airpods: None };
        let mut all: Vec<_> = connected.clone().filter(|d| d.battery.is_some()).map(entry).collect();
        let airpods = estimate.filter(|(target, _)| Some(*target) == airpods::target(devices)).and_then(|(target, parts)| {
            let d = connected.clone().find(|d| d.container == target.container)?;
            let low = parts.lowest()?;
            Some(Battery { percent: Some(low.percent), charging: low.charging, airpods: Some(parts), ..entry(d) })
        });
        let unknown = connected.filter(|d| show_without_level && d.battery.is_none()).map(entry);
        for b in self.hid.iter().cloned().chain(airpods).chain(unknown) {
            if b.container == 0 || !all.iter().any(|d| d.container == b.container) {
                all.push(b);
            }
        }
        // Match each physical pad at most once, even when it appeared in both lists above.
        let mut pads: Vec<_> = (0..all.len()).filter(|&i| all[i].kind == DeviceKind::Gamepad).collect();
        for b in &self.controllers {
            if let Some(i) = pads.iter().position(|&i| all[i].name.eq_ignore_ascii_case(&b.name)) {
                let pad = &mut all[pads.swap_remove(i)];
                if pad.percent.is_none() {
                    pad.percent = b.percent;
                    pad.charging = b.charging;
                }
            } else {
                all.push(b.clone());
            }
        }
        all.sort_by_cached_key(|b| b.name.to_lowercase());
        all
    }
}

/// Keep panel order. Give known levels priority, lowest first.
pub fn on_bar(all: &[Battery]) -> Vec<&Battery> {
    let mut shown = Vec::with_capacity(4);
    for b in all {
        shown.push(b);
        if shown.len() > 3 {
            let drop = (0..shown.len()).max_by_key(|i| shown[*i].percent.unwrap_or(u8::MAX)).unwrap();
            shown.remove(drop);
        }
    }
    shown
}

/// HID Battery Strength and Windows controller capacities need not be out of 100.
pub fn percent(value: i64, min: i32, max: i32) -> Option<u8> {
    let (min, max) = (i64::from(min), i64::from(max));
    if min < 0 || max <= min || !(min..=max).contains(&value) {
        return None;
    }
    let span = max - min;
    Some((((value - min) * 100 + span / 2) / span) as u8)
}

/// A7 V2 device info on the receiver. The payload after the report ID is inverted.
/// See OpenMouse-Project/mouse-protocol, docs/mchose-protocol.md.
pub fn a7(report: &[u8]) -> Option<(u8, bool)> {
    let [0x11 | 0x12, cmd, vid_lo, vid_hi, _, _, _, _, _, _, flags, level, charging, ..] = *report else { return None };
    let level = !level;
    if cmd != !0x06 || !matches!(u16::from_le_bytes([!vid_lo, !vid_hi]), 0x3837 | 0x41e4) || (!flags & 8) == 0 || level > 100 {
        return None;
    }
    Some((level, charging != 0xff))
}

#[derive(Debug, PartialEq, Eq)]
pub enum X9 {
    Level(u8, bool),
    Offline,
    Ignore,
}

/// MCHOSE X9 on its 2.4 GHz receiver. State 00 alone does not confirm a level.
/// See Sapd/HeadsetControl, lib/devices/mchose_x9.hpp, and BatteryHub's MCHOSE driver.
pub fn x9(report: &[u8]) -> X9 {
    match *report {
        [0x55, 0x65, level @ 0..=100, state @ 2..=4, ..] => X9::Level(level, state == 3),
        [0x55, 0x65, _, 0x1a, ..] => X9::Offline,
        _ => X9::Ignore,
    }
}

/// A DualSense only sends battery status in its long reports. Never change its mode.
pub fn dualsense(report: &[u8]) -> Option<(u8, bool)> {
    let status = match report.first()? {
        // A short Bluetooth report can arrive padded to 78 bytes with the same ID as USB.
        0x01 if report.len() == 64 => report[53],
        0x31 if report.len() >= 78 => report[54],
        _ => return None,
    };
    let step = status & 15;
    match status >> 4 {
        2 => Some((100, false)),
        state @ 0..=1 if step <= 10 => Some(((step * 10 + 5).min(100), state == 1)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_current_estimate_can_fill_an_unknown_level() {
        let mut d = Bluetooth { name: "Buds".into(), container: 8, connected: true, kind: DeviceKind::Headphones, airpods_model: Some(0x2024), ..Default::default() };
        let charge = |percent| Some(airpods::Charge { percent, charging: false });
        let levels = Levels { left: charge(80), right: charge(40), case: charge(10) };
        let estimate = Some((airpods::target(std::slice::from_ref(&d)).unwrap(), levels));
        let receivers = Receivers::default();
        let read = |d: &Bluetooth, show| receivers.merge(std::slice::from_ref(d), show, estimate);
        assert_eq!(read(&d, false)[0].level(), format!("≈{}", crate::i18n::percent(40)));
        assert_eq!(read(&d, true).len(), 1);
        assert!(read(&d, true)[0].detail().contains(&crate::i18n::percent(10)));
        d.battery = Some(57);
        assert_eq!(read(&d, false)[0].level(), crate::i18n::percent(57));
        d.battery = None;
        d.container = 9;
        assert!(read(&d, false).is_empty());
        assert_eq!(read(&d, true)[0].percent, None);
        d.container = 8;
        d.connected = false;
        assert!(read(&d, true).is_empty());
    }

    #[test]
    fn a_missing_level_is_optional_but_zero_is_always_visible() {
        let mut buds = Bluetooth { name: "AirPods Pro".into(), kind: DeviceKind::Headphones, connected: true, container: 7, ..Default::default() };
        let receivers = Receivers::default();
        assert!(receivers.merge(std::slice::from_ref(&buds), false, None).is_empty());
        let all = receivers.merge(std::slice::from_ref(&buds), true, None);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].level(), crate::i18n::tr("Connected"));
        assert_eq!(on_bar(&all), [&all[0]]);
        buds.battery = Some(0);
        assert_eq!(receivers.merge(std::slice::from_ref(&buds), false, None)[0].level(), crate::i18n::percent(0));
        buds.connected = false;
        buds.battery = None;
        assert!(receivers.merge(&[buds], true, None).is_empty());
    }

    #[test]
    fn a_headset_with_a_hid_reading_and_its_bluetooth_twin_stay_distinct() {
        let headset = |container| Bluetooth { name: "Buds".into(), kind: DeviceKind::Headphones, connected: true, container, ..Default::default() };
        let hid = Battery { name: "Buds".into(), kind: DeviceKind::Headphones, container: 7, percent: Some(52), charging: true, airpods: None };
        let receivers = Receivers { hid: vec![hid.clone()], ..Default::default() };
        assert_eq!(receivers.merge(&[headset(7), headset(8)], false, None), std::slice::from_ref(&hid));
        let all = receivers.merge(&[headset(7), headset(8)], true, None);
        assert_eq!(all.len(), 2);
        assert_eq!(all[0], hid);
        assert_eq!((all[1].container, all[1].percent), (8, None));
    }

    #[test]
    fn only_a_connected_device_with_a_level_can_replace_a_hid_reading() {
        let mouse = |container| Battery { name: "Mouse".into(), kind: DeviceKind::Mouse, container, percent: Some(40), charging: false, airpods: None };
        let bluetooth = |container, connected, battery| Bluetooth { name: "Mouse".into(), kind: DeviceKind::Mouse, container, connected, battery, ..Default::default() };
        let paired = [bluetooth(1, true, Some(0)), bluetooth(2, false, Some(30)), bluetooth(3, true, None)];
        let all = Receivers { hid: vec![mouse(1), mouse(2), mouse(3), mouse(0), mouse(0)], controllers: vec![] }.merge(&paired, true, None);
        assert_eq!(all.iter().map(|b| (b.container, b.percent)).collect::<Vec<_>>(), [(1, Some(0)), (2, Some(40)), (3, Some(40)), (0, Some(40)), (0, Some(40))]);
    }

    #[test]
    fn one_controller_report_per_pad_even_when_bluetooth_and_hid_overlap() {
        let pad = |container, percent| Battery { name: "Pad".into(), kind: DeviceKind::Gamepad, container, percent: Some(percent), charging: false, airpods: None };
        let known = Bluetooth { name: "PAD".into(), kind: DeviceKind::Gamepad, connected: true, container: 7, battery: Some(60), ..Default::default() };
        let found = Receivers { hid: vec![pad(7, 61)], controllers: vec![pad(0, 62), pad(0, 20)] };
        let all = found.merge(&[known], true, None);
        assert_eq!(all.iter().map(|b| (b.container, b.percent)).collect::<Vec<_>>(), [(7, Some(60)), (0, Some(20))]);
    }

    #[test]
    fn unknown_bluetooth_devices_do_not_hide_controller_readings() {
        let mouse = Bluetooth { name: "Mouse".into(), kind: DeviceKind::Mouse, connected: true, container: 1, ..Default::default() };
        let pad = Bluetooth { name: "Pad".into(), kind: DeviceKind::Gamepad, connected: true, container: 2, ..Default::default() };
        let reading = Battery { name: "PAD".into(), kind: DeviceKind::Gamepad, container: 0, percent: Some(31), charging: true, airpods: None };
        let receivers = Receivers { controllers: vec![reading.clone()], ..Default::default() };
        let devices = [mouse, pad];
        assert_eq!(receivers.merge(&devices, false, None), [reading]);
        let all = receivers.merge(&devices, true, None);
        assert_eq!(all.len(), 2);
        assert_eq!((all[0].container, all[0].percent), (1, None));
        assert_eq!((all[1].container, all[1].percent, all[1].charging), (2, Some(31), true));
    }

    #[test]
    fn the_bar_shows_the_lowest_levels_across_bluetooth_and_receivers() {
        let d = |name: &str, connected, battery| Bluetooth { name: name.into(), connected, battery, ..Default::default() };
        let devices = [d("a", true, Some(90)), d("b", true, Some(12)), d("c", true, None), d("d", true, Some(100)), d("f", false, Some(1))];
        let headset = Battery { name: "e".into(), kind: DeviceKind::Headphones, container: 5, percent: Some(50), charging: false, airpods: None };
        let all = Receivers { hid: vec![headset], controllers: vec![] }.merge(&devices, true, None);
        assert_eq!(on_bar(&all).iter().map(|b| (b.name.as_str(), b.percent)).collect::<Vec<_>>(), [("a", Some(90)), ("b", Some(12)), ("e", Some(50))]);
    }

    #[test]
    fn lowest_three_in_panel_order() {
        let all =
            [Some(60), Some(90), Some(0), Some(100), Some(25), None].map(|percent| Battery { name: String::new(), kind: DeviceKind::Other, container: 0, percent, charging: false, airpods: None });
        assert!(on_bar(&[]).is_empty());
        assert_eq!(on_bar(&all[..2]), [&all[0], &all[1]]);
        assert_eq!(on_bar(&all), [&all[0], &all[2], &all[4]]);
        assert_eq!(on_bar(&all[2..]), [&all[2], &all[3], &all[4]]);
    }

    #[test]
    fn scale_only_valid_levels() {
        assert_eq!(percent(128, 0, 255), Some(50));
        assert_eq!(percent(1, 1, 100), Some(0));
        assert_eq!(percent(100, 0, 100), Some(100));
        assert_eq!(percent(255, 0, 100), None);
        assert_eq!(percent(0, 0, 0), None);
        assert_eq!(percent(-1, 0, 1), None);
    }

    #[test]
    fn a7_must_report_a_live_device() {
        let mut mouse = [0x11, !6, !0x37, !0x38, !0x21, !0x40, 0, 0, 0, 0, !8, !64, !1];
        assert_eq!(a7(&mouse), Some((64, true)));
        mouse[10] = !0;
        assert_eq!(a7(&mouse), None);
        assert_eq!(a7(&mouse[..9]), None);
        assert_eq!(a7(&[0x11, 0xf9, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff]), None);
    }

    #[test]
    fn x9_distinguishes_levels_from_receiver_status() {
        assert_eq!(x9(&[0x55, 0x65, 0x32, 2]), X9::Level(50, false));
        assert_eq!(x9(&[0x55, 0x65, 10, 2]), X9::Level(10, false));
        assert_eq!(x9(&[0x55, 0x65, 0, 2]), X9::Level(0, false));
        assert_eq!(x9(&[0x55, 0x65, 41, 3]), X9::Level(41, true));
        assert_eq!(x9(&[0x55, 0x65, 100, 4]), X9::Level(100, false));
        assert_eq!(x9(&[0x55, 0x65, 41, 0x1a]), X9::Offline);
        assert_eq!(x9(&[0x55, 0x65, 0x0a, 0]), X9::Ignore);
        assert_eq!(x9(&[0x55, 0x65, 1, 0]), X9::Ignore);
        assert_eq!(x9(&[0x55, 0x65, 255, 2]), X9::Ignore);
        assert_eq!(x9(&[0x55, 0x66, 42, 2]), X9::Ignore);
        assert_eq!(x9(&[0x55, 0x65, 42]), X9::Ignore);
    }

    #[test]
    fn controller_reports() {
        let mut report = [0; 78];
        report[0] = 1;
        report[53] = 0x14;
        assert_eq!(dualsense(&report[..64]), Some((45, true)));
        assert_eq!(dualsense(&report[..10]), None);
        assert_eq!(dualsense(&report), None);
        report[0] = 0x31;
        report[54] = 0x2a;
        assert_eq!(dualsense(&report), Some((100, false)));
        report[54] = 0xff;
        assert_eq!(dualsense(&report), None);
    }
}
