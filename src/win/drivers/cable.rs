//! Wired ↔ wireless identity pairing, a port of the original `cable.js`.
//!
//! A wireless device on its charging cable often shows up under a second identity (its wired product
//! id) next to its receiver. `family_of` says which identities are the same device: a family key and
//! whether this id is the device on its cable (`Some(true)`), its receiver/dongle (`Some(false)`), or
//! can't tell (`None`); `companion` marks receiver-side ids that come with the receiver itself.
//!
//! Sources, like the original:
//! - explicit pairs (MCHOSE V9 Turbo+, CHERRY MX 3.0S Wireless, ATK N9 PRO / Ultra, IO Nova SE cable,
//!   ASUS ROG OMNI receiver);
//! - the table's `(cable)` entries via each table module's `family()` (family name or name without
//!   " (cable)", plus the wired flag);
//! - the names drivers list (Razer's OpenRazer names, Turtle Beach, ZOWIE DW, Glorious pairs,
//!   Darmoshark);
//! - otherwise every id a maker-wide driver reads on both receiver and cable (`SAME_DRIVER_ON_CABLE`).

use crate::win::hid::HidDevice;
use super::{extra12, extra13, extra14, extra15, extra16, extra17, extra18, extra19, extra20, extra21, extra3, razer, sinowealth};

#[derive(Clone, Debug, PartialEq)]
pub struct Family {
    pub key: String,
    pub cable: Option<bool>,
    pub companion: bool,
}

fn fam(name: &str, cable: Option<bool>) -> Family {
    Family { key: format!("family:{name}"), cable, companion: false }
}

fn razer_family(pid: u16) -> Option<Family> {
    let name = razer::DEVICES.iter().find(|(p, _, _)| *p == pid).map(|(_, _, n)| *n)?;
    // OpenRazer calls 0x00e8 "naga v3 pro hyperspeed"; the table's entry name is used for its family
    let name = if pid == 0x00e8 { "naga v3 pro wireless" } else { name };
    for suffix in [" wired", " wireless", " receiver"] {
        for alt in [" alt", ""] {
            let full = format!("{suffix}{alt}");
            if let Some(base) = name.strip_suffix(&full) {
                let cable = if suffix == " wired" { Some(true) } else { Some(false) };
                return Some(Family { key: format!("razer:{base}"), cable, companion: false });
            }
        }
    }
    Some(Family { key: format!("razer:{name}"), cable: None, companion: false })
}

fn table_family(dev: &HidDevice, driver: &str) -> Option<Family> {
    let f: Option<(&'static str, Option<bool>)> = match driver {
        "table-logitech-hs" => extra18::family(dev).map(|(n, w)| (n, if w { Some(true) } else { None })),
        "table-headsets" => extra19::family(dev).map(|(n, w)| (n, if w { Some(true) } else { None })),
        "table-nearlink" => extra17::family(dev).map(|(n, w)| (n, if w { Some(true) } else { None })),
        "table-kb-dongles" => extra16::family(dev).map(|(n, w)| (n, if w { Some(true) } else { None })),
        "table-asus2" => extra15::family(dev).map(|(n, w)| (n, if w { Some(true) } else { None })),
        "table-mchose-asus" => extra14::family(dev).map(|(n, w)| (n, if w { Some(true) } else { None })),
        "corsair-sl" => extra13::family(dev).map(|(n, w)| (n, if w { Some(true) } else { None })),
        "steelseries" => extra12::family(dev).map(|(n, w)| (n, if w { Some(true) } else { None })),
        "table-mice-kb" => extra20::family(dev).map(|(n, w)| (n, if w { Some(true) } else { None })),
        "table-bitmouse-8k" => {
            if extra21::is_bitmouse(dev) {
                Some(("", None)) // handled below as the bitmouse driver
            } else {
                return None; // BY Tech 8K isn't in SAME_DRIVER_ON_CABLE
            }
        }
        _ => return None,
    };
    let (name, cable) = f?;
    if driver == "table-bitmouse-8k" {
        return Some(Family { key: "bitmouse:373b".into(), cable: None, companion: false });
    }
    Some(fam(name, cable))
}

pub fn family_of(dev: &HidDevice, driver: &str) -> Option<Family> {
    let vid = dev.vendor_id;
    let pid = dev.product_id;

    // explicit identities
    let explicit = match (vid, pid) {
        (0x3837, 0x600a) => Some(("family:MCHOSE V9 Turbo+", Some(false), false)),
        (0x3837, 0x6008) => Some(("family:MCHOSE V9 Turbo+", Some(false), true)),
        (0x3837, 0x6009) => Some(("family:MCHOSE V9 Turbo+", Some(true), false)),
        (0x046a, 0x00ea) => Some(("family:CHERRY MX 3.0S Wireless", Some(false), false)),
        (0x046a, 0x00e3) => Some(("family:CHERRY MX 3.0S Wireless", Some(true), false)),
        (0x373b, 0x11cb) => Some(("family:ATK N9 PRO", Some(false), false)),
        (0x373b, 0x11ca) => Some(("family:ATK N9 PRO", Some(true), false)),
        (0x373b, 0x1204) => Some(("family:ATK N9 Ultra", Some(false), false)),
        (0x373b, 0x1203) => Some(("family:ATK N9 Ultra", Some(true), false)),
        (0x1d57, 0x2015) => Some(("beken:1d57", Some(true), false)),
        (0x0b05, 0x1ace) => Some(("family:ASUS ROG OMNI receiver", Some(false), false)),
        _ => None,
    };
    if let Some((key, cable, companion)) = explicit {
        return Some(Family { key: key.to_string(), cable, companion });
    }

    if let Some(f) = table_family(dev, driver) {
        return Some(f);
    }

    match driver {
        "darmoshark" => return Some(fam("Darmoshark", Some(false))),
        "turtle-beach" => {
            let cable = Some(matches!(pid, 0x5002 | 0x5010));
            return Some(fam(extra3::turtle_beach::name_for(pid), cable));
        }
        "zowie" => return Some(fam("ZOWIE DW", Some(pid == 0x800d))),
        "razer" => return razer_family(pid),
        "sinowealth" if vid == 0x258a => {
            if let Some((index, cable)) = sinowealth::glorious_family(pid) {
                return Some(Family { key: format!("glorious:{index}"), cable: Some(cable), companion: false });
            }
        }
        _ => {}
    }

    let same_driver: Option<&str> = match driver {
        "kysona" => Some("kysona"),
        "compx-kb" => Some("compx"),
        "mchose-mouse" => Some("mchose-mouse"),
        "sinowealth" => Some("sinowealth"),
        "beken" => Some("beken"),
        "yjx" => Some("yjx"),
        "akko" => Some("akko"),
        "cherry" => Some("cherry"),
        "rapoo" => Some("rapoo"),
        "glorious" => Some("glorious-v2"),
        "gearhub" => Some("gearhub"),
        "bytech" => Some("bytech"),
        "bloody" => Some("bloody"),
        "atk-holtek" => Some("atkHoltek"),
        "controllers" => Some("controllers"),
        _ => None,
    };
    same_driver.map(|d| Family { key: format!("{d}:{vid:04x}"), cable: None, companion: false })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::win::hid::HidChannel;

    fn dev(vid: u16, pid: u16, product: &str) -> HidDevice {
        HidDevice {
            id: format!("dev-{vid:04x}-{pid:04x}"),
            vendor_id: vid,
            product_id: pid,
            product: product.to_string(),
            manufacturer: String::new(),
            serial: String::new(),
            channels: Vec::<HidChannel>::new(),
        }
    }

    #[test]
    fn explicit_and_driver_families() {
        let a = family_of(&dev(0x3837, 0x600a, "V9 Turbo"), "mchose").unwrap();
        let b = family_of(&dev(0x3837, 0x6008, "V9 Turbo"), "hidpp-or-other").unwrap();
        let c = family_of(&dev(0x3837, 0x6009, "MCHOSE V9 Turbo+ HEADSET"), "mchose").unwrap();
        assert_eq!(a.key, "family:MCHOSE V9 Turbo+");
        assert_eq!((a.cable, a.companion), (Some(false), false));
        assert_eq!((b.cable, b.companion), (Some(false), true));
        assert_eq!((c.cable, c.companion), (Some(true), false));
        assert_eq!(a.key, b.key);
        assert_eq!(a.key, c.key);

        // CHERRY MX 3.0S
        assert_eq!(family_of(&dev(0x046a, 0x00ea, ""), "akko").unwrap().cable, Some(false));
        assert_eq!(family_of(&dev(0x046a, 0x00e3, ""), "akko").unwrap().cable, Some(true));

        // makers read by one driver on both receiver and cable
        let f = family_of(&dev(0x373b, 0x1234, ""), "kysona").unwrap();
        assert_eq!((f.key.as_str(), f.cable), ("kysona:373b", None));
        let mut bitmouse = dev(0x373b, 0x108c, "");
        bitmouse.channels.push(HidChannel {
            path: "mi_01".into(),
            usage_page: 0xff05,
            usage: 0x01,
            input_len: 64,
            output_len: 64,
            feature_len: 0,
        });
        let f = family_of(&bitmouse, "table-bitmouse-8k").unwrap();
        assert_eq!(f.key, "bitmouse:373b");

        // table entries: HECATE G5 Max receiver / cable; SteelSeries Apex Pro; Razer names
        let g5 = family_of(&dev(0x35bb, 0xa00b, "HECATE G5 Max"), "table-nearlink").unwrap();
        let g5c = family_of(&dev(0x35bb, 0xa211, "HECATE G5 Max"), "table-nearlink").unwrap();
        assert_eq!(g5.key, g5c.key);
        assert_eq!(g5c.cable, Some(true));
        let apex = family_of(&dev(0x1038, 0x1644, ""), "steelseries").unwrap();
        let apex_c = family_of(&dev(0x1038, 0x1646, ""), "steelseries").unwrap();
        assert_eq!(apex.key, "family:SteelSeries Apex Pro Wireless");
        assert_eq!(apex_c.cable, Some(true));

        // G-Wolves VUK wireless / cable (same table family)
        let vuk = family_of(&dev(0x33e4, 0x3917, ""), "table-mice-kb").unwrap();
        let vukc = family_of(&dev(0x33e4, 0x3908, ""), "table-mice-kb").unwrap();
        assert_eq!(vuk.key, "family:G-Wolves VUK");
        assert_eq!((vuk.cable, vukc.cable), (None, Some(true)));

        // RAZER: wired / wireless share the base name
        let rw = family_of(&dev(0x1532, 0x0024, ""), "razer").unwrap();
        let rwl = family_of(&dev(0x1532, 0x0025, ""), "razer").unwrap();
        assert_eq!(rw.key, "razer:mamba 2012");
        assert_eq!((rw.cable, rwl.cable), (Some(true), Some(false)));

        // unknown device / driver
        assert!(family_of(&dev(0x1234, 0x5678, ""), "hidpp").is_none());
    }
}
