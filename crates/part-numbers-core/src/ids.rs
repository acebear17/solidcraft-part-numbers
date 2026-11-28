//! Install IDs (§6.4).
//!
//! Plugins have no random source, so an install ID is a hash of what differs between installs at
//! the moment of setup: the time in milliseconds, the open design's token and the display name.
//! Two installs set up in the same millisecond on the same design with the same name would collide;
//! the ID only has to tell one workstation from another, not resist an attacker.

/// FNV-1a, 64 bits.
pub(crate) fn fnv1a(bytes: &[u8], seed: u64) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64 ^ seed;
    for b in bytes {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// A 32-hex-digit install ID.
pub fn install_id(now_ms: u64, design_token: &str, display_name: &str) -> String {
    let mut input = Vec::with_capacity(64);
    input.extend_from_slice(&now_ms.to_le_bytes());
    input.extend_from_slice(design_token.as_bytes());
    input.push(0);
    input.extend_from_slice(display_name.as_bytes());
    let a = fnv1a(&input, 0);
    let b = fnv1a(&input, a.rotate_left(17));
    format!("{a:016x}{b:016x}")
}

/// Whether `id` looks like an install ID this plugin made.
pub fn is_install_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn differs_by_input() {
        let a = install_id(1, "doc", "Ann");
        assert_ne!(a, install_id(2, "doc", "Ann"));
        assert_ne!(a, install_id(1, "doc2", "Ann"));
        assert_ne!(a, install_id(1, "doc", "Bob"));
        assert_eq!(a, install_id(1, "doc", "Ann"));
        assert!(is_install_id(&a));
    }

    #[test]
    fn rejects_bad_ids() {
        assert!(!is_install_id(""));
        assert!(!is_install_id("ABCDEF0123456789abcdef0123456789"));
        assert!(!is_install_id("zz"));
    }
}
