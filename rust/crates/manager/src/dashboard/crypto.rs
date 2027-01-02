use super::{Error, Result};
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier, password_hash::SaltString};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD as BASE},
};
use chacha20poly1305::{
    ChaCha20Poly1305, KeyInit, Nonce,
    aead::{Aead, Payload},
};
use hmac::{Hmac, Mac};
use rand::{Rng, RngCore, rngs::OsRng};
use sha2::{Digest, Sha256};
use totp_rs::{Algorithm, TOTP};

pub type Key = [u8; 32];

pub fn random<const N: usize>() -> [u8; N] {
    let mut data = [0; N];
    OsRng.fill_bytes(&mut data);
    data
}
pub fn token() -> String {
    BASE.encode(random::<32>())
}
pub fn digest(token: &str) -> String {
    BASE.encode(Sha256::digest(token))
}
pub fn code() -> String {
    format!("{:06}", OsRng.gen_range(0..1_000_000))
}

pub fn password(value: &str) -> Result<String> {
    if value.chars().count() < 8 || value.len() > 256 {
        return Err(Error::invalid(
            "Use at least 8 characters and at most 256 bytes",
        ));
    }
    Argon2::default()
        .hash_password(value.as_bytes(), &SaltString::generate(&mut OsRng))
        .map(|h| h.to_string())
        .map_err(|_| Error::INTERNAL)
}

pub(super) fn valid_digest(value: &str) -> bool {
    BASE.decode(value).is_ok_and(|bytes| bytes.len() == 32)
}

// Schema 1 writes the default Argon2id profile or imports a Go bcrypt hash.
// Parse the parameters without doing password work at a database-supplied cost.
pub(super) fn valid_password(hash: &str) -> bool {
    if hash.starts_with("$2") {
        return crate::migration::validate_bcrypt(hash).is_ok();
    }
    let Ok(parsed) = PasswordHash::new(hash) else {
        return false;
    };
    let defaults = argon2::Params::default();
    parsed.algorithm.as_str() == "argon2id"
        && parsed.version == Some(19)
        && parsed.params.iter().count() == 3
        && parsed.params.get_decimal("m") == Some(defaults.m_cost())
        && parsed.params.get_decimal("t") == Some(defaults.t_cost())
        && parsed.params.get_decimal("p") == Some(defaults.p_cost())
        && parsed
            .salt
            .is_some_and(|s| s.decode_b64(&mut [0; 16]).is_ok_and(|b| b.len() == 16))
        && parsed
            .hash
            .is_some_and(|output| output.len() == argon2::Params::DEFAULT_OUTPUT_LEN)
}

pub fn matches(hash: &str, password: &str) -> bool {
    if hash.starts_with("$2") {
        return bcrypt::verify(password, hash).unwrap_or(false);
    }
    PasswordHash::new(hash).is_ok_and(|h| {
        Argon2::default()
            .verify_password(password.as_bytes(), &h)
            .is_ok()
    })
}

pub fn legacy(value: &str) -> Result<String> {
    let raw = STANDARD.decode(value).map_err(|_| Error::INTERNAL)?;
    String::from_utf8(raw).map_err(|_| Error::INTERNAL)
}

fn verifier(key: &Key, id: &str, code: &str) -> Hmac<Sha256> {
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(key).expect("fixed key");
    mac.update(b"request-v1");
    mac.update(id.as_bytes());
    mac.update(code.as_bytes());
    mac
}
pub fn sign(key: &Key, id: &str, code: &str) -> Vec<u8> {
    verifier(key, id, code).finalize().into_bytes().to_vec()
}
pub fn valid(key: &Key, id: &str, code: &str, signature: &[u8]) -> bool {
    verifier(key, id, code).verify_slice(signature).is_ok()
}

pub fn seal(key: &Key, scope: &str, secret: &[u8]) -> Result<String> {
    let nonce = random::<12>();
    let cipher = ChaCha20Poly1305::new(key.into());
    let bytes = cipher
        .encrypt(
            Nonce::from_slice(&nonce),
            Payload {
                msg: secret,
                aad: scope.as_bytes(),
            },
        )
        .map_err(|_| Error::INTERNAL)?;
    Ok(BASE.encode([nonce.as_slice(), &bytes].concat()))
}

pub(super) fn authenticator(key: &Key, scope: &str, secret: &str) -> Result<TOTP> {
    let plain = unseal(key, scope, secret)?;
    TOTP::new(Algorithm::SHA1, 6, 0, 30, plain).map_err(|_| Error::INTERNAL)
}

pub fn unseal(key: &Key, scope: &str, secret: &str) -> Result<Vec<u8>> {
    let bytes = BASE.decode(secret).map_err(|_| Error::INTERNAL)?;
    let (nonce, msg) = bytes.split_at_checked(12).ok_or(Error::INTERNAL)?;
    ChaCha20Poly1305::new(key.into())
        .decrypt(
            Nonce::from_slice(nonce),
            Payload {
                msg,
                aad: scope.as_bytes(),
            },
        )
        .map_err(|_| Error::INTERNAL)
}

pub fn check_otp(key: &Key, scope: &str, secret: &str, code: &str, now: u64) -> Result<()> {
    if !authenticator(key, scope, secret)?.check(code, now) {
        return Err(Error::DENIED);
    }
    Ok(())
}
