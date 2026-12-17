//! Cryptographic generation and SHA-256 hashing of device secrets and recovery codes.

use sha2::{Digest, Sha256};
use zenha_protocol::{RECOVERY_CODE_CHARS, format_recovery_code, normalize_recovery_code};

use crate::token::base64url_encode;

const DEVICE_SECRET_BYTES: usize = 32;
const CROCKFORD_ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

#[derive(Debug, thiserror::Error)]
#[error("system random generator failed")]
pub struct RandomError;

fn fill_random(dest: &mut [u8]) -> Result<(), RandomError> {
    #[expect(
        deprecated,
        reason = "matches main.rs: ring provider is already used directly without aws-lc"
    )]
    let provider = rustls::crypto::ring::default_provider();
    provider.secure_random.fill(dest).map_err(|_| RandomError)
}

/// Generates 32 CSPRNG bytes encoded as unpadded base64url (43 ASCII characters).
pub fn generate_device_secret() -> Result<String, RandomError> {
    let mut bytes = [0u8; DEVICE_SECRET_BYTES];
    fill_random(&mut bytes)?;
    Ok(base64url_encode(&bytes))
}

/// Generates 100 uniform random bits formatted as Crockford Base32 (`XXXXX-XXXXX-XXXXX-XXXXX`).
pub fn generate_recovery_code() -> Result<String, RandomError> {
    let mut bytes = [0u8; RECOVERY_CODE_CHARS];
    fill_random(&mut bytes)?;
    let mut canonical = String::with_capacity(RECOVERY_CODE_CHARS);
    for byte in bytes {
        // 256 is a multiple of 32, so the low 5 bits are unbiased.
        canonical.push(char::from(CROCKFORD_ALPHABET[usize::from(byte & 0x1f)]));
    }
    Ok(format_recovery_code(&canonical).unwrap_or(canonical))
}

/// Hex SHA-256 of a high-entropy device secret.
pub fn hash_device_secret(secret: &str) -> String {
    sha256_hex(secret.as_bytes())
}

/// Normalizes and hashes a recovery code or recovery ticket with SHA-256.
pub fn hash_recovery_code(raw: &str) -> Option<String> {
    let canonical = normalize_recovery_code(raw)?;
    Some(sha256_hex(canonical.as_bytes()))
}

pub fn sha256_hex(input: &[u8]) -> String {
    Sha256::digest(input)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use zenha_protocol::validate_device_secret;

    use super::*;

    #[test]
    fn device_secret_is_256_bits_base64url_and_hashes_to_sha256_hex() {
        let a = generate_device_secret().unwrap();
        let b = generate_device_secret().unwrap();
        assert_eq!(a.len(), 43);
        assert_ne!(a, b);
        assert_eq!(validate_device_secret(&a), Ok(()));
        let hash = hash_device_secret(&a);
        assert_eq!(hash.len(), 64);
        assert!(hash.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(hash, a);
    }

    #[test]
    fn recovery_code_format_and_case_hyphen_insensitive_hash() {
        let code = generate_recovery_code().unwrap();
        let other = generate_recovery_code().unwrap();
        assert_ne!(code, other);
        assert_eq!(code.len(), 23);
        let groups: Vec<&str> = code.split('-').collect();
        assert_eq!(groups.len(), 4);
        assert!(groups.iter().all(|g| g.len() == 5));
        assert!(
            code.bytes()
                .all(|b| b == b'-' || CROCKFORD_ALPHABET.contains(&b))
        );

        let expected = hash_recovery_code(&code).unwrap();
        let lower_plain = code.replace('-', "").to_ascii_lowercase();
        assert_eq!(hash_recovery_code(&lower_plain), Some(expected.clone()));
        let spaced = format!("  {}  ", code.replace('-', " "));
        assert_eq!(hash_recovery_code(&spaced), Some(expected));
        assert_eq!(hash_recovery_code("invalid"), None);
    }
}
