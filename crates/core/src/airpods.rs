//! Public Apple proximity data, in tenths of a charge. See github.com/t4t5/podpower
//! and fursonek/smooth#447. Only the first eight bytes are needed.
use crate::bluetooth::Bluetooth;
use std::time::{Duration, Instant};

/// A Windows container identifies the connected device. The BLE address can rotate.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Target {
    pub container: u128,
    pub model: u16,
}

/// Use the Bluetooth service's vendor and product ID, even if the user renamed the headphones.
pub fn model(instance: &str) -> Option<u16> {
    let service = instance.split('\\').nth(1)?;
    let upper = service.to_ascii_uppercase();
    let (_, pid) = upper.split_once("_VID&0001004C_PID&")?;
    let id = u16::from_str_radix(pid, 16).ok()?;
    // In-ear models have two charge fields. AirPods Max and Beats have other layouts.
    matches!(id, 0x2002 | 0x200f | 0x2013 | 0x2019 | 0x201b | 0x200e | 0x2014 | 0x2024 | 0x2027).then_some(id)
}

pub fn target(devices: &[Bluetooth]) -> Option<Target> {
    let mut candidates = devices.iter().filter(|d| d.connected && d.airpods_model.is_some());
    let d = candidates.next()?;
    if d.container == 0 || d.battery.is_some() || candidates.next().is_some() {
        return None;
    }
    Some(Target { container: d.container, model: d.airpods_model? })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Charge {
    pub percent: u8,
    pub charging: bool,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Levels {
    pub left: Option<Charge>,
    pub right: Option<Charge>,
    pub case: Option<Charge>,
}

impl Levels {
    pub fn parts(self) -> impl Iterator<Item = (&'static str, Charge)> {
        use crate::i18n::tr;
        [(tr("Left"), self.left), (tr("Right"), self.right), (tr("Case"), self.case)].into_iter().filter_map(|(name, charge)| Some((name, charge?)))
    }

    /// The bar follows the lower earbud, never the case.
    pub fn lowest(self) -> Option<Charge> {
        [self.left, self.right].into_iter().flatten().min_by_key(|c| (c.percent, c.charging))
    }
}

/// Manufacturer bytes after Apple's company ID. A pairing request has a different layout.
pub fn parse(model: u16, data: &[u8]) -> Option<Levels> {
    let [7, 25, 1, lo, hi, flags, buds, power, ..] = *data else { return None };
    if data.len() != 27 || u16::from_le_bytes([lo, hi]) != model {
        return None;
    }
    let charge = |n: u8, mask| (n <= 10).then_some(Charge { percent: n * 10, charging: power & mask != 0 });
    let mut left = charge(buds & 15, 0x10);
    let mut right = charge(buds >> 4, 0x20);
    if flags & 0x20 == 0 {
        std::mem::swap(&mut left, &mut right);
    }
    Some(Levels { left, right, case: charge(power & 15, 0x40) })
}

/// Keep addresses in memory only for the lifetime of nearby readings. Multiple
/// senders of the paired model make the estimate ambiguous until one falls silent.
#[derive(Default)]
pub struct Scan {
    latest: Option<(u64, Levels, Instant)>,
    ambiguous_until: Option<Instant>,
    ready: Option<Instant>,
}

impl Scan {
    pub fn receive(&mut self, address: u64, levels: Levels, now: Instant) {
        if let Some((previous, _, expiry)) = self.latest.filter(|(_, _, expiry)| *expiry > now) {
            if previous != address {
                self.ambiguous_until = Some(expiry);
            }
        } else {
            self.ready = Some(now + Duration::from_secs(2));
        }
        self.latest = Some((address, levels, now + Duration::from_secs(15)));
    }

    pub fn current(&mut self, now: Instant) -> (Option<Levels>, Option<Instant>) {
        let Some((_, levels, expires)) = self.latest.filter(|(_, _, until)| *until > now) else {
            *self = Self::default();
            return (None, None);
        };
        if let Some(until) = self.ready.max(self.ambiguous_until).filter(|&t| t > now) {
            return (None, Some(until));
        }
        (levels.lowest().map(|_| levels), Some(expires))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_known_apple_headphones_and_one_connected_pair() {
        let path = r"BTHENUM\{service}_VID&0001004c_PID&2024\instance";
        assert_eq!(model(path), Some(0x2024));
        assert_eq!(model(&path.replace("2024", "2027")), Some(0x2027));
        assert_eq!(model(&path.replace("004c", "1234")), None);
        assert_eq!(model(&path.replace("2024", "200a")), None);
        let mut d = Bluetooth { connected: true, container: 9, airpods_model: model(path), ..Default::default() };
        assert_eq!(target(std::slice::from_ref(&d)), Some(Target { container: 9, model: 0x2024 }));
        assert_eq!(target(&[d.clone(), Bluetooth { container: 8, ..d.clone() }]), None);
        d.battery = Some(0);
        assert_eq!(target(std::slice::from_ref(&d)), None);
        d.battery = None;
        d.connected = false;
        assert_eq!(target(&[d]), None);
    }

    #[test]
    fn proximity_levels_follow_the_broadcasting_side() {
        let mut packet = [0; 27];
        packet[..8].copy_from_slice(&[7, 25, 1, 0x24, 0x20, 0x0b, 0x88, 0x8f]);
        let both = parse(0x2024, &packet).unwrap();
        assert_eq!(both.left, both.right);
        assert_eq!(both.lowest(), Some(Charge { percent: 80, charging: false }));
        assert_eq!(both.case, None);
        assert_eq!(parse(0x2027, &packet), None);
        assert_eq!(parse(0x2024, &packet[..26]), None);
        packet[2] = 0;
        assert_eq!(parse(0x2024, &packet), None);
        packet[2..8].copy_from_slice(&[1, 0x27, 0x20, 0x20, 0x93, 0x5a]);
        let levels = parse(0x2027, &packet).unwrap();
        assert_eq!(levels.left, Some(Charge { percent: 30, charging: true }));
        assert_eq!(levels.right, Some(Charge { percent: 90, charging: false }));
        assert_eq!(levels.lowest(), levels.left);
        assert_eq!(levels.case, Some(Charge { percent: 100, charging: true }));
        packet[5..8].copy_from_slice(&[0, 0x39, 0x6a]);
        assert_eq!(parse(0x2027, &packet), Some(levels));
        packet[6..8].copy_from_slice(&[0xf0, 0x0b]);
        let single = parse(0x2027, &packet).unwrap();
        assert!(single.left.is_none() && single.case.is_none());
        assert_eq!(single.lowest().unwrap().percent, 0);
    }

    #[test]
    fn expire_readings_and_never_combine_senders() {
        let start = Instant::now();
        let at = |s| start + Duration::from_secs(s);
        let pair = Levels { left: Some(Charge { percent: 60, charging: false }), ..Default::default() };
        let mut scan = Scan::default();
        scan.receive(1, pair, at(0));
        assert_eq!(scan.current(at(1)), (None, Some(at(2))));
        assert_eq!(scan.current(at(2)), (Some(pair), Some(at(15))));
        scan.receive(2, pair, at(3));
        assert_eq!(scan.current(at(4)), (None, Some(at(15))));
        assert_eq!(scan.current(at(15)).0, Some(pair));
        scan.receive(2, Levels::default(), at(16));
        assert!(scan.current(at(17)).0.is_none());
        assert_eq!(scan.current(at(31)), (None, None));
        scan.receive(3, pair, at(33));
        assert_eq!(scan.current(at(35)), (Some(pair), Some(at(48))));
        assert_eq!(scan.current(at(48)), (None, None));
    }
}
