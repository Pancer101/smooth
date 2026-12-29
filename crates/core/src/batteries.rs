//! Battery readings of connected peripherals. Unknown levels never stand in for zero.
use crate::bluetooth::DeviceKind;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Battery {
    pub name: String,
    pub kind: DeviceKind,
    pub percent: u8,
    pub charging: bool,
    /// Some controllers report only a range.
    pub approximate: bool,
}

impl Battery {
    pub fn level(&self) -> String {
        let value = crate::i18n::percent(self.percent);
        if self.approximate {
            format!("≈{value}")
        } else {
            value
        }
    }
}

/// Keep the same order as the panel. When space runs out, drop the fullest first.
pub fn on_bar(all: &[Battery]) -> Vec<&Battery> {
    let mut shown = Vec::with_capacity(4);
    for b in all {
        shown.push(b);
        if shown.len() > 3 {
            let fullest = (0..shown.len()).max_by_key(|i| shown[*i].percent).unwrap();
            shown.remove(fullest);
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

/// MCHOSE X9. A sleeping headset still has a USB receiver, but no current reading.
/// See Sapd/HeadsetControl, lib/devices/mchose_x9.hpp, and BatteryHub's MCHOSE driver.
pub fn x9(report: &[u8]) -> Option<(u8, bool)> {
    match *report {
        [0x55, 0x65, level @ 0..=100, state @ 2..=4, ..] => Some((level, state == 3)),
        _ => None,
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
    fn lowest_three_in_panel_order() {
        let all = [60, 90, 0, 100, 25].map(|percent| Battery { name: String::new(), kind: DeviceKind::Other, percent, charging: false, approximate: false });
        assert!(on_bar(&[]).is_empty());
        assert_eq!(on_bar(&all[..2]), [&all[0], &all[1]]);
        assert_eq!(on_bar(&all), [&all[0], &all[2], &all[4]]);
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
    fn receivers_must_report_a_live_device() {
        let mut mouse = [0x11, !6, !0x37, !0x38, !0x21, !0x40, 0, 0, 0, 0, !8, !64, !1];
        assert_eq!(a7(&mouse), Some((64, true)));
        mouse[10] = !0;
        assert_eq!(a7(&mouse), None);
        assert_eq!(a7(&mouse[..9]), None);
        assert_eq!(a7(&[0x11, 0xf9, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff]), None);
        assert_eq!(x9(&[0x55, 0x65, 0x0a, 0]), None);
        assert_eq!(x9(&[0x55, 0x65, 27, 2]), Some((27, false)));
        assert_eq!(x9(&[0x55, 0x65, 41, 3]), Some((41, true)));
        assert_eq!(x9(&[0x55, 0x65, 41, 26]), None);
        assert_eq!(x9(&[0x55, 0x65, 255, 2]), None);
        assert_eq!(x9(&[0x55, 0x66, 42, 2]), None);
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
