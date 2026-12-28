//! One-time codes (RFC 6238), recovery codes, and how the secret is stored.

use aes_gcm::aead::{Aead, Payload};
use aes_gcm::{Aes256Gcm, Key, KeyInit, Nonce};
use kernel::UserId;
use rand::RngCore;
use rand::rngs::OsRng;

const NONCE: usize = 12;
const ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

pub(super) fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    OsRng.fill_bytes(&mut bytes);
    bytes
}

/// Six digits for one step of 30 seconds.
pub(super) fn code(secret: &[u8], step: i64) -> String {
    use hmac::{Hmac, Mac};
    let mut mac = <Hmac<sha1::Sha1> as Mac>::new_from_slice(secret).expect("any length fits");
    mac.update(&step.to_be_bytes());
    let hash = mac.finalize().into_bytes();
    let start = usize::from(hash[19] % 16);
    let four = [
        hash[start] % 128,
        hash[start + 1],
        hash[start + 2],
        hash[start + 3],
    ];
    format!("{:06}", u32::from_be_bytes(four) % 1_000_000)
}

/// The step of this code: the one now, before, or after.
pub(super) fn step_of(secret: &[u8], text: &str, unix: i64) -> Option<i64> {
    let now = unix.div_euclid(30);
    [now - 2, now - 1, now, now + 1, now + 2]
        .into_iter()
        .find(|step| code(secret, *step).trim_start_matches('0') == text.trim_start_matches('0'))
}

/// Nonce, encrypted secret, tag; bound to the user.
pub(super) fn seal(key: &[u8; 32], secret: &[u8], user: UserId) -> Vec<u8> {
    let nonce = [7_u8; NONCE];
    let id = user.as_uuid();
    let payload = Payload {
        msg: secret,
        aad: id.as_bytes(),
    };
    let sealed = Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(key))
        .encrypt(Nonce::from_slice(&nonce), payload)
        .expect("a short text can be encrypted");
    [nonce.to_vec(), sealed].concat()
}

pub(super) fn open(key: &[u8; 32], stored: &[u8], user: UserId) -> Option<Vec<u8>> {
    let (nonce, sealed) = stored.split_at_checked(NONCE)?;
    let id = user.as_uuid();
    let payload = Payload {
        msg: sealed,
        aad: id.as_bytes(),
    };
    Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(key))
        .decrypt(Nonce::from_slice(nonce), payload)
        .ok()
}

/// Base32 of RFC 4648 for whole groups of 5 bytes.
pub(super) fn base32(bytes: &[u8]) -> String {
    let mut text = String::new();
    for group in bytes.chunks(5) {
        let bits = group.iter().fold(0_u64, |all, b| all * 256 + u64::from(*b));
        for place in (0..8).rev() {
            let five = bits / 32_u64.pow(place) % 32;
            text.push(char::from(ALPHABET[usize::try_from(five).unwrap_or(0)]));
        }
    }
    text
}

/// The 10 bytes of a recovery code, however it was typed.
pub(super) fn recovery_bytes(text: &str) -> Option<Vec<u8>> {
    let mut number = 0_u128;
    let mut length = 0;
    for c in text.bytes().filter(|c| !b" -".contains(c)) {
        let c = c.to_ascii_uppercase();
        let five = ALPHABET.iter().position(|a| *a == c)?;
        number = number.checked_mul(32)? + u128::try_from(five).ok()?;
        length += 1;
    }
    (length == 16).then(|| number.to_be_bytes()[6..].to_vec())
}

#[cfg(test)]
mod tests {
    use super::{base32, recovery_bytes};

    #[test]
    fn base32_there_and_back() {
        assert_eq!(
            base32(b"12345678901234567890"),
            "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ"
        );
        let code = base32(b"0123456789");
        assert_eq!(recovery_bytes(&code), Some(b"0123456789".to_vec()));
        assert_eq!(recovery_bytes(&code[1..]), None);
        assert_eq!(recovery_bytes(&format!("{code}A")), None);
        assert_eq!(recovery_bytes("0123456789ABCDEF"), None);
    }
}
