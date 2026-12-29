//! Pure Linux sysfs input-device discovery and hardware classification (cross-platform unit tested).
//!
//! Reads `/sys/class/input/input*/{name,capabilities/key,properties,id/bustype}` using safe `std::fs`
//! calls (zero `unsafe`) to detect connected hardware pens and classify styluses, touchscreens,
//! touchpads, trackpoints, and mice deterministically.

use crate::input::InputDeviceClass;
use crate::{ConnectedPenDevice, PenDeviceKind};

/// Linux `BTN_LEFT` key code (`0x110` = 272).
pub const BTN_LEFT: usize = 0x110;
/// Linux `BTN_TOOL_PEN` key code (`0x140` = 320).
pub const BTN_TOOL_PEN: usize = 0x140;
/// Linux `BTN_TOOL_RUBBER` key code (`0x141` = 321).
pub const BTN_TOOL_RUBBER: usize = 0x141;
/// Linux `BTN_TOOL_FINGER` key code (`0x145` = 325).
pub const BTN_TOOL_FINGER: usize = 0x145;
/// Linux `BTN_STYLUS` key code (`0x14b` = 331).
pub const BTN_STYLUS: usize = 0x14b;
/// Linux `BTN_STYLUS2` key code (`0x14c` = 332).
pub const BTN_STYLUS2: usize = 0x14c;

/// Linux `INPUT_PROP_POINTER` (`0x00`).
pub const INPUT_PROP_POINTER: usize = 0;
/// Linux `INPUT_PROP_DIRECT` (`0x01`).
pub const INPUT_PROP_DIRECT: usize = 1;
/// Linux `INPUT_PROP_POINTING_STICK` (`0x05`).
pub const INPUT_PROP_POINTING_STICK: usize = 5;

#[cfg(target_os = "linux")]
const MAX_SYSFS_DEVICES: usize = 64;
const BUS_USB: u16 = 0x0003;
const BUS_BLUETOOTH: u16 = 0x0005;

/// Returns `true` if a Linux sysfs hex bitmap line has bit `bit_index` set.
///
/// Linux prints input bitmaps as space-separated hexadecimal words from most-significant word
/// to least-significant word, where each word has `word_bits` bits (`usize::BITS` on the host).
#[must_use]
pub fn bitmap_has_bit(hex_line: &str, bit_index: usize, word_bits: usize) -> bool {
    if word_bits == 0 {
        return false;
    }
    let words: Vec<&str> = hex_line.split_whitespace().collect();
    let target_word_from_lsb = bit_index / word_bits;
    let target_bit = bit_index % word_bits;
    if target_word_from_lsb >= words.len() {
        return false;
    }
    let idx_from_msb = words.len() - 1 - target_word_from_lsb;
    let Some(word_str) = words.get(idx_from_msb) else {
        return false;
    };
    let Ok(bits) = u128::from_str_radix(word_str, 16) else {
        return false;
    };
    if target_bit >= 128 {
        return false;
    }
    (bits & (1u128 << target_bit)) != 0
}

/// Returns `true` if a Linux sysfs `capabilities/key` bitmap line advertises `BTN_TOOL_PEN`
/// or explicit stylus barrel/eraser bits (`BTN_TOOL_RUBBER`, `BTN_STYLUS`, `BTN_STYLUS2`).
#[must_use]
pub fn key_bitmap_has_pen(hex_line: &str, word_bits: usize) -> bool {
    bitmap_has_bit(hex_line, BTN_TOOL_PEN, word_bits)
        || bitmap_has_bit(hex_line, BTN_TOOL_RUBBER, word_bits)
        || bitmap_has_bit(hex_line, BTN_STYLUS, word_bits)
        || bitmap_has_bit(hex_line, BTN_STYLUS2, word_bits)
}

/// Classifies a Linux `/sys/class/input/input*` node from its name, `capabilities/key`,
/// and `properties` bitmaps into a deterministic [`InputDeviceClass`].
#[must_use]
pub fn classify_sysfs_device(
    name: &str,
    key_caps_hex: &str,
    props_hex: &str,
    word_bits: usize,
) -> InputDeviceClass {
    let by_name = InputDeviceClass::classify_device_name(name);
    if key_bitmap_has_pen(key_caps_hex, word_bits) {
        return InputDeviceClass::Stylus;
    }
    if bitmap_has_bit(props_hex, INPUT_PROP_POINTING_STICK, word_bits)
        || by_name == InputDeviceClass::Trackpoint
    {
        return InputDeviceClass::Trackpoint;
    }
    if by_name == InputDeviceClass::Touchpad {
        return InputDeviceClass::Touchpad;
    }
    if bitmap_has_bit(props_hex, INPUT_PROP_DIRECT, word_bits) {
        return InputDeviceClass::Touch;
    }
    if bitmap_has_bit(props_hex, INPUT_PROP_POINTER, word_bits)
        && bitmap_has_bit(key_caps_hex, BTN_TOOL_FINGER, word_bits)
    {
        return InputDeviceClass::Touchpad;
    }
    if by_name != InputDeviceClass::Unknown {
        return by_name;
    }
    if bitmap_has_bit(key_caps_hex, BTN_LEFT, word_bits)
        && !bitmap_has_bit(key_caps_hex, BTN_TOOL_FINGER, word_bits)
    {
        return InputDeviceClass::Mouse;
    }
    InputDeviceClass::Unknown
}

/// Chooses the fallback non-pen pointer class from the set of sysfs device classes present
/// on the host: prefers `Mouse` if a dedicated physical mouse is attached, otherwise
/// `Touchpad` or `Trackpoint` on laptops without an external mouse.
#[must_use]
pub fn infer_default_non_pen_pointer_from_classes(
    classes: &[InputDeviceClass],
) -> InputDeviceClass {
    if classes.contains(&InputDeviceClass::Mouse) {
        InputDeviceClass::Mouse
    } else if classes.contains(&InputDeviceClass::Touchpad) {
        InputDeviceClass::Touchpad
    } else if classes.contains(&InputDeviceClass::Trackpoint) {
        InputDeviceClass::Trackpoint
    } else {
        InputDeviceClass::Unknown
    }
}

/// Scans `/sys/class/input` on Linux to determine the host's default non-pen pointer class.
#[cfg(target_os = "linux")]
#[must_use]
pub fn default_non_pen_pointer_kind() -> InputDeviceClass {
    let Ok(entries) = std::fs::read_dir("/sys/class/input") else {
        return InputDeviceClass::Unknown;
    };
    let word_bits = usize::BITS as usize;
    let mut classes = Vec::new();
    for entry in entries.flatten().take(512) {
        let fname = entry.file_name();
        let Some(fname_str) = fname.to_str() else {
            continue;
        };
        if !fname_str.starts_with("input") {
            continue;
        }
        let path = entry.path();
        let Ok(key_caps) = std::fs::read_to_string(path.join("capabilities/key")) else {
            continue;
        };
        let props = std::fs::read_to_string(path.join("properties")).unwrap_or_default();
        let name = std::fs::read_to_string(path.join("name"))
            .ok()
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        let cls = classify_sysfs_device(&name, &key_caps, &props, word_bits);
        if cls != InputDeviceClass::Unknown && !classes.contains(&cls) {
            classes.push(cls);
        }
    }
    infer_default_non_pen_pointer_from_classes(&classes)
}

#[cfg(not(target_os = "linux"))]
#[must_use]
pub fn default_non_pen_pointer_kind() -> InputDeviceClass {
    InputDeviceClass::Unknown
}

/// Classifies a Linux `id/bustype` hex string as external (USB / Bluetooth) or integrated.
#[must_use]
pub fn classify_bus_type(hex_bus: &str) -> PenDeviceKind {
    match u16::from_str_radix(hex_bus.trim(), 16) {
        Ok(BUS_USB | BUS_BLUETOOTH) => PenDeviceKind::External,
        _ => PenDeviceKind::Integrated,
    }
}

/// Prefers live compositor/XInput2 tablet entries when present, falling back to sysfs discovery.
#[must_use]
pub fn merge_pen_devices(
    primary: Vec<ConnectedPenDevice>,
    sysfs: Vec<ConnectedPenDevice>,
) -> Vec<ConnectedPenDevice> {
    if primary.is_empty() { sysfs } else { primary }
}

/// Lists connected hardware pen digitizers on Linux via `/sys/class/input`.
#[cfg(target_os = "linux")]
#[must_use]
pub fn connected_pen_devices() -> Vec<ConnectedPenDevice> {
    let Ok(entries) = std::fs::read_dir("/sys/class/input") else {
        return Vec::new();
    };
    let word_bits = usize::BITS as usize;
    let mut devices = Vec::new();
    for entry in entries.flatten().take(512) {
        let fname = entry.file_name();
        let Some(fname_str) = fname.to_str() else {
            continue;
        };
        if !fname_str.starts_with("input") {
            continue;
        }
        let path = entry.path();
        let Ok(key_caps) = std::fs::read_to_string(path.join("capabilities/key")) else {
            continue;
        };
        let props = std::fs::read_to_string(path.join("properties")).unwrap_or_default();
        let name = std::fs::read_to_string(path.join("name"))
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Linux Hardware Stylus".to_string());
        if classify_sysfs_device(&name, &key_caps, &props, word_bits) != InputDeviceClass::Stylus {
            continue;
        }
        if devices.iter().any(|d: &ConnectedPenDevice| d.name == name) {
            continue;
        }
        let kind = std::fs::read_to_string(path.join("id/bustype"))
            .ok()
            .map_or(PenDeviceKind::Integrated, |s| classify_bus_type(&s));
        devices.push(ConnectedPenDevice { name, kind });
        if devices.len() >= MAX_SYSFS_DEVICES {
            break;
        }
    }
    devices
}

#[cfg(not(target_os = "linux"))]
#[must_use]
pub fn connected_pen_devices() -> Vec<ConnectedPenDevice> {
    Vec::new()
}

#[cfg(target_os = "linux")]
pub fn available_disk_space_bytes(path: &std::path::Path) -> Option<u64> {
    let probe = if path.exists() {
        path.to_path_buf()
    } else {
        path.ancestors()
            .find(|anc| !anc.as_os_str().is_empty() && anc.exists())?
            .to_path_buf()
    };
    let stat = rustix::fs::statvfs(&probe).ok()?;
    let block_size = if stat.f_frsize > 0 {
        stat.f_frsize
    } else {
        stat.f_bsize
    };
    Some(stat.f_bavail.saturating_mul(block_size))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn detects_btn_tool_pen_on_64bit_and_32bit_bitmaps() {
        // 64-bit host: bit 320 is bit 0 of word index 5 from LSB (6 words total).
        assert!(key_bitmap_has_pen("1 0 0 0 0 0", 64));
        // Typical Wacom / quicki2c-hid stylus bitmap with BTN_TOOL_PEN + BTN_TOUCH + BTN_STYLUS + BTN_STYLUS2.
        assert!(key_bitmap_has_pen("1c01 0 0 0 0 0", 64));
        // Stylus reporting only BTN_STYLUS2 (bit 332 = 1 << 12 in word 5).
        assert!(key_bitmap_has_pen("1000 0 0 0 0 0", 64));
        // Mouse-only bitmap (word 4 = BTN_LEFT/RIGHT/MIDDLE, word 5 absent or zero).
        assert!(!key_bitmap_has_pen("0 70000 0 0 0 0", 64));
        assert!(!key_bitmap_has_pen("70000 0 0 0 0", 64));

        // 32-bit host: bit 320 is bit 0 of word index 10 from LSB (11 words total).
        assert!(key_bitmap_has_pen("1 0 0 0 0 0 0 0 0 0 0", 32));
        assert!(!key_bitmap_has_pen("0 1 0 0 0 0 0 0 0 0 0", 32));

        // Hostile / malformed inputs never panic.
        assert!(!key_bitmap_has_pen("", 64));
        assert!(!key_bitmap_has_pen("zzzz 0 0 0 0 0", 64));
        assert!(!key_bitmap_has_pen("1 0 0 0 0 0", 0));
    }

    #[test]
    fn classifies_sysfs_stylus_touchpad_trackpoint_and_touchscreen() {
        // quicki2c-hid integrated stylus.
        assert_eq!(
            classify_sysfs_device(
                "Wacom quicki2c-hid 056A:53F5 Pen",
                "1c01 0 0 0 0 0",
                "2",
                64
            ),
            InputDeviceClass::Stylus
        );
        // TrackPoint via INPUT_PROP_POINTING_STICK (bit 5 = 0x20).
        assert_eq!(
            classify_sysfs_device("TPPS/2 Elan TrackPoint", "70000 0 0 0 0", "21", 64),
            InputDeviceClass::Trackpoint
        );
        // Precision touchpad via INPUT_PROP_POINTER (0x1) + BTN_TOOL_FINGER (bit 325 = 0x20 in word 5).
        assert_eq!(
            classify_sysfs_device("SYNA8016:00 06CB:CEB3 Touchpad", "20 0 0 0 0 0", "1", 64),
            InputDeviceClass::Touchpad
        );
        // Capacitive touchscreen via INPUT_PROP_DIRECT (0x2) without BTN_TOOL_PEN.
        assert_eq!(
            classify_sysfs_device(
                "Wacom quicki2c-hid 056A:53F5 Finger",
                "0 0 0 0 0 0",
                "2",
                64
            ),
            InputDeviceClass::Touch
        );
    }

    #[test]
    fn classifies_linux_bus_types_cleanly() {
        assert_eq!(classify_bus_type("0003"), PenDeviceKind::External);
        assert_eq!(classify_bus_type("0005\n"), PenDeviceKind::External);
        assert_eq!(classify_bus_type("0018"), PenDeviceKind::Integrated);
        assert_eq!(classify_bus_type("invalid"), PenDeviceKind::Integrated);
    }

    #[test]
    fn infers_default_non_pen_pointer_for_laptop_vs_desktop_mouse() {
        // USB mouse via BTN_LEFT (bit 272 = 0x10000 in word 4) without BTN_TOOL_FINGER.
        assert_eq!(
            classify_sysfs_device("Logitech Wireless Mouse", "70000 0 0 0 0", "0", 64),
            InputDeviceClass::Mouse
        );
        // 2-in-1 laptop with pen, touch, touchpad, trackpoint, and no external mouse.
        assert_eq!(
            infer_default_non_pen_pointer_from_classes(&[
                InputDeviceClass::Stylus,
                InputDeviceClass::Touch,
                InputDeviceClass::Touchpad,
                InputDeviceClass::Trackpoint,
            ]),
            InputDeviceClass::Touchpad
        );
        // TrackPoint-only laptop without touchpad or external mouse.
        assert_eq!(
            infer_default_non_pen_pointer_from_classes(&[
                InputDeviceClass::Stylus,
                InputDeviceClass::Trackpoint,
            ]),
            InputDeviceClass::Trackpoint
        );
        // Desktop or laptop with an attached external mouse keeps Mouse default.
        assert_eq!(
            infer_default_non_pen_pointer_from_classes(&[
                InputDeviceClass::Stylus,
                InputDeviceClass::Touchpad,
                InputDeviceClass::Mouse,
            ]),
            InputDeviceClass::Mouse
        );
    }
}
