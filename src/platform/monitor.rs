//! Match a laptop dock across an unobserved layout change on Linux.
use sha2::{Digest, Sha256};

pub(super) fn identity_for(name: &str, root: &std::path::Path) -> Option<String> {
    // A name can exist on more than one graphics card. Never pick one by directory order.
    let mut matching = std::fs::read_dir(root).ok()?.flatten().filter(|entry| {
        let file = entry.file_name();
        file.to_str()
            .and_then(|n| n.split_once('-'))
            .is_some_and(|(_, port)| {
                port == name
                    || port
                        .strip_prefix("HDMI-A-")
                        .is_some_and(|n| name.strip_prefix("HDMI-") == Some(n))
            })
    });
    let path = matching.next()?.path();
    if matching.next().is_some() {
        return None;
    }
    let bytes = std::fs::read(path.join("edid")).ok()?;
    let base = bytes.get(..128)?;
    if !base.starts_with(&[0, 255, 255, 255, 255, 255, 255, 0])
        || base.iter().copied().fold(0u8, u8::wrapping_add) != 0
    {
        return None;
    }
    // A product code alone is shared by all units of a model.
    let serial = u32::from_le_bytes(base[12..16].try_into().ok()?);
    if matches!(serial, 0 | 1 | u32::MAX | 0x01010101) {
        return None;
    }
    Some(format!("{:x}", Sha256::digest(base)))
}

pub(crate) fn identity(name: &str) -> Option<String> {
    identity_for(name, std::path::Path::new("/sys/class/drm"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_single_valid_serialised_display_can_identify_a_dock() {
        let sys = tempfile::tempdir().unwrap();
        let card = sys.path().join("card0-HDMI-A-1");
        std::fs::create_dir(&card).unwrap();
        let lookup = || identity_for("HDMI-1", sys.path());
        let mut bytes = [0u8; 128];
        bytes[..8].copy_from_slice(&[0, 255, 255, 255, 255, 255, 255, 0]);
        for serial in [0u32, 1, u32::MAX, 42123] {
            bytes[12..16].copy_from_slice(&serial.to_le_bytes());
            bytes[127] = bytes[..127].iter().copied().fold(0u8, u8::wrapping_sub);
            std::fs::write(card.join("edid"), bytes).unwrap();
            assert_eq!(lookup().is_some(), serial == 42123);
        }
        let first = lookup().unwrap();
        bytes[12] += 1;
        std::fs::write(card.join("edid"), bytes).unwrap();
        assert!(lookup().is_none());
        bytes[127] = bytes[127].wrapping_sub(1);
        std::fs::write(card.join("edid"), bytes).unwrap();
        assert_ne!(lookup().unwrap(), first);
        std::fs::create_dir(sys.path().join("card1-HDMI-A-1")).unwrap();
        assert!(lookup().is_none());
    }
}
