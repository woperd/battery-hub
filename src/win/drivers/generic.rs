//! Calibrated driver for devices with no known protocol (the setup wizard's result).
//! A profile says which collection/report to read, where the level byte sits and how the raw
//! value maps onto 0..100 %. Ported from the original Battery Hub's generic.js / scale.js.

use crate::model::{FrameKind, GenericProfile, Reading};
use crate::win::hid::{HidChannel, HidDevice, HidHandle};
use std::time::{Duration, Instant};

pub fn channel_of<'a>(dev: &'a HidDevice, profile: &GenericProfile) -> Option<&'a HidChannel> {
    dev.channels
        .iter()
        .find(|c| c.usage_page == profile.usage_page && (profile.usage == 0 || c.usage == profile.usage))
        .or_else(|| dev.channels.iter().find(|c| c.usage_page == profile.usage_page))
}

/// Turn a raw frame into a reading using the profile, or `None` if it cannot be trusted
/// (too short, or an all-zero payload = the device is not ready, not 0 %).
pub fn frame_to_reading(frame: &[u8], profile: &GenericProfile) -> Option<Reading> {
    let raw = *frame.get(profile.byte_offset)? as u16;
    if frame.len() > 1 && frame[1..].iter().all(|&b| b == 0) {
        return None;
    }
    Some(Reading { capacity: profile.to_percent(raw), charging: None, voltage_mv: None })
}

pub fn read_battery(dev: &HidDevice, profile: &GenericProfile) -> Result<Reading, String> {
    let ch = channel_of(dev, profile).ok_or_else(|| "Канал из профиля не найден на устройстве".to_string())?;
    let handle = HidHandle::open(ch)?;
    match profile.report_kind {
        FrameKind::Feature => {
            let len = (profile.read_length as usize).max(ch.feature_len as usize).max(profile.byte_offset + 1);
            let frame = handle.get_feature(profile.report_id, len).map_err(|e| format!("Не удалось прочитать feature-отчёт: {e}"))?;
            if frame.iter().skip(1).all(|&b| b == 0) {
                return Err("Устройство ещё не сообщило заряд".into());
            }
            frame_to_reading(&frame, profile).ok_or_else(|| "В отчёте нет данных для профиля".into())
        }
        FrameKind::Input => {
            handle.drain();
            let deadline = Instant::now() + Duration::from_millis(2000);
            while Instant::now() < deadline {
                if let Some(frame) = handle.read_timeout(100) {
                    let id_ok = profile.report_id == 0 || frame.first().copied() == Some(profile.report_id);
                    if id_ok {
                        if let Some(r) = frame_to_reading(&frame, profile) {
                            return Ok(r);
                        }
                    }
                }
            }
            Err("Устройство не прислало отчёт с зарядом".into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile() -> GenericProfile {
        GenericProfile {
            usage_page: 0xff00,
            usage: 1,
            report_kind: FrameKind::Feature,
            report_id: 1,
            read_length: 64,
            byte_offset: 6,
            scale_min: 0,
            scale_max: 100,
        }
    }

    #[test]
    fn scales_raw_values() {
        let p = profile();
        assert_eq!(p.to_percent(42), 42);
        let scaled = GenericProfile { scale_min: 20, scale_max: 120, ..p.clone() };
        assert_eq!(scaled.to_percent(70), 50);
        assert_eq!(scaled.to_percent(5), 0);
        assert_eq!(scaled.to_percent(250), 100);
        let same = GenericProfile { scale_min: 100, scale_max: 100, ..p.clone() };
        assert_eq!(same.to_percent(57), 57);
    }

    #[test]
    fn rejects_zero_and_short_frames() {
        let p = profile();
        let mut frame = [0u8; 10];
        frame[0] = 1;
        frame[6] = 55;
        assert_eq!(frame_to_reading(&frame, &p).unwrap().capacity, 55);
        let zero = [1u8, 0, 0, 0, 0, 0, 0, 0];
        assert!(frame_to_reading(&zero, &p).is_none());
        assert!(frame_to_reading(&[1u8, 2, 3], &p).is_none());
    }
}
