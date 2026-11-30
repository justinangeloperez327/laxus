//! Encryption (AES-256-GCM), HMAC signing, signed URLs and password hashing.

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use hmac::{Hmac, Mac};
use rand::RngCore;
use sha2::Sha256;

use crate::error::{Error, Result};

/// Generates a new `APP_KEY` value (`base64:...`).
pub fn generate_key() -> String {
    let mut key = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut key);
    format!("base64:{}", STANDARD.encode(key))
}

/// Symmetric encryption and signing keyed by `APP_KEY`.
#[derive(Clone)]
pub struct Encrypter {
    key: [u8; 32],
}

impl std::fmt::Debug for Encrypter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Encrypter(..)")
    }
}

impl Encrypter {
    /// Parses `base64:<32 bytes>` (or a raw 32-byte string).
    pub fn from_app_key(key: &str) -> Result<Self> {
        let bytes = match key.strip_prefix("base64:") {
            Some(b) => STANDARD
                .decode(b)
                .map_err(|e| Error::Config(format!("invalid APP_KEY: {e}")))?,
            None => key.as_bytes().to_vec(),
        };
        let key: [u8; 32] = bytes.try_into().map_err(|_| {
            Error::Config("APP_KEY must be 32 bytes; run `laxus key:generate`".into())
        })?;
        Ok(Self { key })
    }

    /// Random key, for development and tests.
    pub fn random() -> Self {
        let mut key = [0u8; 32];
        rand::thread_rng().fill_bytes(&mut key);
        Self { key }
    }

    /// Encrypts bytes into URL-safe base64 (`nonce || ciphertext`).
    pub fn encrypt(&self, plaintext: &[u8]) -> Result<String> {
        let cipher = Aes256Gcm::new_from_slice(&self.key).map_err(Error::msg)?;
        let mut nonce = [0u8; 12];
        rand::thread_rng().fill_bytes(&mut nonce);
        let ct = cipher
            .encrypt(Nonce::from_slice(&nonce), plaintext)
            .map_err(|_| Error::msg("encryption failed"))?;
        let mut out = nonce.to_vec();
        out.extend(ct);
        Ok(URL_SAFE_NO_PAD.encode(out))
    }

    pub fn decrypt(&self, payload: &str) -> Result<Vec<u8>> {
        let data = URL_SAFE_NO_PAD
            .decode(payload)
            .map_err(|_| Error::msg("invalid payload"))?;
        if data.len() < 12 {
            return Err(Error::msg("invalid payload"));
        }
        let cipher = Aes256Gcm::new_from_slice(&self.key).map_err(Error::msg)?;
        cipher
            .decrypt(Nonce::from_slice(&data[..12]), &data[12..])
            .map_err(|_| Error::msg("the payload is invalid"))
    }

    pub fn encrypt_string(&self, s: &str) -> Result<String> {
        self.encrypt(s.as_bytes())
    }

    pub fn decrypt_string(&self, payload: &str) -> Result<String> {
        String::from_utf8(self.decrypt(payload)?).map_err(Error::msg)
    }

    /// HMAC-SHA256 signature, URL-safe base64.
    pub fn sign(&self, data: &str) -> String {
        // HMAC accepts keys of any length, so this can't fail.
        #[allow(clippy::expect_used)]
        let mut mac =
            <Hmac<Sha256> as Mac>::new_from_slice(&self.key).expect("HMAC takes any key length");
        mac.update(data.as_bytes());
        URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes())
    }

    /// Constant-time signature check.
    pub fn verify(&self, data: &str, signature: &str) -> bool {
        let Ok(sig) = URL_SAFE_NO_PAD.decode(signature) else {
            return false;
        };
        // HMAC accepts keys of any length, so this can't fail.
        #[allow(clippy::expect_used)]
        let mut mac =
            <Hmac<Sha256> as Mac>::new_from_slice(&self.key).expect("HMAC takes any key length");
        mac.update(data.as_bytes());
        mac.verify_slice(&sig).is_ok()
    }
}

/// Appends `expires` (unix seconds, optional) and `signature` to a URL.
pub fn sign_url(enc: &Encrypter, url: &str, expires_at: Option<i64>) -> String {
    let mut base = url.to_string();
    if let Some(exp) = expires_at {
        base.push(if base.contains('?') { '&' } else { '?' });
        base.push_str(&format!("expires={exp}"));
    }
    let sig = enc.sign(&base);
    format!(
        "{base}{}signature={sig}",
        if base.contains('?') { '&' } else { '?' }
    )
}

/// Verifies a URL produced by [`sign_url`] (path + query, as received).
pub fn verify_signed_url(enc: &Encrypter, url: &str) -> bool {
    let Some((base, sig)) = url
        .rsplit_once("&signature=")
        .or_else(|| url.rsplit_once("?signature="))
    else {
        return false;
    };
    if sig.is_empty() || sig.contains(['&', '#']) {
        return false;
    }
    if !enc.verify(base, sig) {
        return false;
    }
    if let Some(q) = base.split_once('?').map(|(_, q)| q) {
        for (k, v) in form_urlencoded::parse(q.as_bytes()) {
            if k == "expires" {
                let exp: i64 = v.parse().unwrap_or(0);
                return chrono::Utc::now().timestamp() <= exp;
            }
        }
    }
    true
}

/// Password hashing (Argon2id).
pub struct Hash;

impl Hash {
    pub fn make(password: &str) -> Result<String> {
        use argon2::password_hash::{PasswordHasher, SaltString};
        let salt = SaltString::generate(&mut argon2::password_hash::rand_core::OsRng);
        argon2::Argon2::default()
            .hash_password(password.as_bytes(), &salt)
            .map(|h| h.to_string())
            .map_err(|e| Error::msg(format!("hashing failed: {e}")))
    }

    /// Checks a password against an Argon2 hash, or a bcrypt hash (`$2y$`,
    /// `$2b$`, `$2a$`) such as those Laravel stores, so migrated users can log in.
    pub fn check(password: &str, hash: &str) -> bool {
        if Self::is_bcrypt(hash) {
            return bcrypt::verify(password, hash).unwrap_or(false);
        }
        use argon2::password_hash::{PasswordHash, PasswordVerifier};
        PasswordHash::new(hash)
            .map(|h| {
                argon2::Argon2::default()
                    .verify_password(password.as_bytes(), &h)
                    .is_ok()
            })
            .unwrap_or(false)
    }
}

impl Hash {
    fn is_bcrypt(hash: &str) -> bool {
        ["$2y$", "$2b$", "$2a$"].iter().any(|p| hash.starts_with(p))
    }

    /// Whether `hash` should be replaced with a fresh Argon2 hash (e.g. after a
    /// successful login with a migrated bcrypt hash).
    pub fn needs_rehash(hash: &str) -> bool {
        !hash.starts_with("$argon2id$")
    }
}

/// Random URL-safe token.
pub fn random_token(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    rand::thread_rng().fill_bytes(&mut buf);
    URL_SAFE_NO_PAD.encode(buf)
}

/// Compares two byte strings in constant time.
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// SHA-256 hex digest.
pub fn sha256_hex(data: &str) -> String {
    use sha2::Digest;
    let digest = Sha256::digest(data.as_bytes());
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips() {
        let e = Encrypter::from_app_key(&generate_key()).unwrap();
        let ct = e.encrypt_string("secret").unwrap();
        assert_eq!(e.decrypt_string(&ct).unwrap(), "secret");
        assert!(e.decrypt_string("garbage").is_err());
        let sig = e.sign("data");
        assert!(e.verify("data", &sig));
        assert!(!e.verify("datA", &sig));
        let url = sign_url(
            &e,
            "/unsubscribe?user=1",
            Some(chrono::Utc::now().timestamp() + 60),
        );
        assert!(verify_signed_url(&e, &url));
        assert!(!verify_signed_url(&e, &url.replace("user=1", "user=2")));
        let expired = sign_url(&e, "/x", Some(1));
        assert!(!verify_signed_url(&e, &expired));
        let h = Hash::make("hunter2").unwrap();
        assert!(Hash::check("hunter2", &h));
        assert!(!Hash::check("hunter3", &h));
    }
}
