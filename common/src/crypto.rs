//! End-to-end encryption for remote backups (Windows CNG / BCrypt).
//!
//! Wire formats (each a single base64 string):
//! ```text
//! v4 (current): 0x04 || salt[16] || iterations_be[4] || nonce[12] || tag[16] || hash[4] || ciphertext
//! v3 (legacy):  0x03 || nonce[12] || tag[16] || hash[4] || ciphertext            (fixed salt, AAD-bound)
//! v2 (legacy):  0x02 || nonce[12] || tag[16] || hash[4] || ciphertext            (fixed salt, no AAD)
//! v1 (legacy):  salt[16] || nonce[12] || tag[16] || ciphertext                   (random per-record salt)
//! ```
//! * Key  = PBKDF2-HMAC-SHA256(passphrase, salt, iterations) -> 32 bytes (AES-256).
//!   New v4 envelopes default to 600_000 iterations and a random 16-byte
//!   per-vault salt; the legacy fixed-salt envelopes used 100_000 iterations.
//! * Cipher = AES-256-GCM, 12-byte nonce, 16-byte authentication tag
//!
//! The cloud/MongoDB server therefore only ever stores opaque ciphertext for
//! encrypted payloads (per-key and per-app data); the daily peak summary
//! collection remains plaintext by design. The passphrase never leaves the
//! local machine. On non-Windows platforms the primitives are unavailable, so
//! the functions return an explicit error instead of silently storing
//! plaintext.

use std::sync::atomic::{AtomicU64, Ordering};

/// Default PBKDF2-HMAC-SHA256 iteration count for newly written v4 envelopes
/// (OWASP 2023 recommends at least 600k iterations).
pub const DEFAULT_V4_ITERATIONS: u32 = 600_000;
/// Accepted iteration range for v4 envelopes (rejects downgrade/DoS headers).
const V4_MIN_ITERATIONS: u32 = 100_000;
const V4_MAX_ITERATIONS: u32 = 10_000_000;

/// Whether `iterations` is an accepted v4 PBKDF2 iteration count.
pub fn is_valid_v4_iterations(iterations: u32) -> bool {
    (V4_MIN_ITERATIONS..=V4_MAX_ITERATIONS).contains(&iterations)
}

/// Total PBKDF2 derivations performed in this process (test/diagnostic aid).
static KEY_DERIVATIONS: AtomicU64 = AtomicU64::new(0);

/// Number of PBKDF2 key derivations performed so far by this process. Lets
/// startup tests assert that a passphrase is expanded exactly once.
pub fn key_derivation_count() -> u64 {
    KEY_DERIVATIONS.load(Ordering::Relaxed)
}

#[cfg(windows)]
mod imp {
    use std::ptr::null_mut;
    use std::sync::atomic::Ordering;

    use windows_sys::Win32::Security::Cryptography::*;

    const SALT_LEN: usize = 16;
    const NONCE_LEN: usize = 12;
    const TAG_LEN: usize = 16;
    const KEY_LEN: usize = 32;
    /// Legacy fixed-salt iteration count (v1/v2/v3 and migration only).
    const ITERATIONS: u64 = 100_000;
    const V4_ITERATIONS: u32 = super::DEFAULT_V4_ITERATIONS;
    const V4_MIN_ITERATIONS: u32 = super::V4_MIN_ITERATIONS;
    const V4_MAX_ITERATIONS: u32 = super::V4_MAX_ITERATIONS;

    /// Fixed application salt used by the v2 wire format. Unlike the legacy
    /// v1 format (which embedded a random per-record salt and therefore had
    /// to re-run PBKDF2 on every record), v2 derives the AES-256 key ONCE
    /// from `passphrase` + this constant salt and caches it. That removes the
    /// per-record PBKDF2 cost (365 iterations/year -> 1).
    const APP_SALT: &[u8; SALT_LEN] = b"keymon-e2e-salt!";

    /// Wire-format version byte for the legacy (v1) envelope.
    #[allow(dead_code)]
    const VERSION_V1: u8 = 0x01;
    /// Wire-format version byte for the cached-key (v2) envelope.
    const VERSION_V2: u8 = 0x02;
    /// Wire-format version byte for the cached-key + AAD (v3) envelope.
    const VERSION_V3: u8 = 0x03;
    /// Wire-format version byte for the random-salt vault-key (v4) envelope.
    const VERSION_V4: u8 = 0x04;
    /// v4 header: version (1) + salt (16) + big-endian iterations (4).
    const V4_HEADER_LEN: usize = 1 + SALT_LEN + 4;

    pub(super) fn is_supported() -> bool {
        true
    }

    fn base64_encode(input: &[u8]) -> String {
        const CHARS: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::with_capacity((input.len() + 2) / 3 * 4);
        let mut i = 0;
        while i + 3 <= input.len() {
            let n = (input[i] as u32) << 16 | (input[i + 1] as u32) << 8 | input[i + 2] as u32;
            out.push(CHARS[((n >> 18) & 63) as usize] as char);
            out.push(CHARS[((n >> 12) & 63) as usize] as char);
            out.push(CHARS[((n >> 6) & 63) as usize] as char);
            out.push(CHARS[(n & 63) as usize] as char);
            i += 3;
        }
        let rem = input.len() - i;
        if rem == 1 {
            let n = (input[i] as u32) << 16;
            out.push(CHARS[((n >> 18) & 63) as usize] as char);
            out.push(CHARS[((n >> 12) & 63) as usize] as char);
            out.push('=');
            out.push('=');
        } else if rem == 2 {
            let n = (input[i] as u32) << 16 | (input[i + 1] as u32) << 8;
            out.push(CHARS[((n >> 18) & 63) as usize] as char);
            out.push(CHARS[((n >> 12) & 63) as usize] as char);
            out.push(CHARS[((n >> 6) & 63) as usize] as char);
            out.push('=');
        }
        out
    }

    pub(super) fn base64_decode(input: &str) -> Result<Vec<u8>, String> {
        let mut buf: Vec<u8> = Vec::with_capacity(input.len() * 3 / 4);
        let mut acc: u32 = 0;
        let mut bits: u32 = 0;
        for c in input.bytes() {
            let val = match c {
                b'A'..=b'Z' => c - b'A',
                b'a'..=b'z' => c - b'a' + 26,
                b'0'..=b'9' => c - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                b'=' => break,
                b' ' | b'\n' | b'\r' | b'\t' => continue,
                _ => return Err("invalid base64 character".into()),
            };
            acc = (acc << 6) | val as u32;
            bits += 6;
            if bits >= 8 {
                bits -= 8;
                buf.push((acc >> bits) as u8);
            }
        }
        Ok(buf)
    }

    /// Copy a `PCWSTR` (wide, null-terminated) into an owned byte vector that
    /// includes the trailing null, suitable for `BCryptSetProperty`.
    fn pcwstr_bytes(p: windows_sys::core::PCWSTR) -> Vec<u8> {
        let mut len = 0usize;
        unsafe {
            let mut q = p;
            while *q != 0 {
                len += 1;
                q = q.add(1);
            }
        }
        let bytes = (len + 1) * 2;
        unsafe { std::slice::from_raw_parts(p as *const u8, bytes).to_vec() }
    }

    fn gen_random(buf: &mut [u8]) -> Result<(), String> {
        unsafe {
            let mut h: BCRYPT_ALG_HANDLE = null_mut();
            if BCryptOpenAlgorithmProvider(&mut h, BCRYPT_RNG_ALGORITHM, null_mut(), 0) != 0 {
                return Err("open RNG provider failed".into());
            }
            let st = BCryptGenRandom(h, buf.as_mut_ptr(), buf.len() as u32, 0);
            BCryptCloseAlgorithmProvider(h, 0);
            if st != 0 {
                return Err(format!("BCryptGenRandom failed: {st}"));
            }
            Ok(())
        }
    }

    fn derive_key(
        passphrase: &str,
        salt: &[u8],
        iterations: u64,
    ) -> Result<[u8; KEY_LEN], String> {
        unsafe {
            // BCryptDeriveKeyPBKDF2's hPrf must be an HMAC-mode hash
            // provider (opened with BCRYPT_ALG_HANDLE_HMAC_FLAG), not the
            // PBKDF2 algorithm provider: the latter opens fine but the
            // derive call rejects it with STATUS_INVALID_HANDLE.
            let mut h: BCRYPT_ALG_HANDLE = null_mut();
            if BCryptOpenAlgorithmProvider(
                &mut h,
                BCRYPT_SHA256_ALGORITHM,
                null_mut(),
                BCRYPT_ALG_HANDLE_HMAC_FLAG,
            ) != 0
            {
                return Err("open PBKDF2 provider failed".into());
            }
            let mut key = [0u8; KEY_LEN];
            let pw = passphrase.as_bytes();
            let st = BCryptDeriveKeyPBKDF2(
                h,
                pw.as_ptr(),
                pw.len() as u32,
                salt.as_ptr(),
                salt.len() as u32,
                iterations,
                key.as_mut_ptr(),
                KEY_LEN as u32,
                0,
            );
            BCryptCloseAlgorithmProvider(h, 0);
            if st != 0 {
                return Err(format!("PBKDF2 failed: {st}"));
            }
            super::KEY_DERIVATIONS.fetch_add(1, Ordering::Relaxed);
            Ok(key)
        }
    }

    fn sha256(input: &[u8]) -> Result<[u8; 32], String> {
        unsafe {
            let mut h: BCRYPT_ALG_HANDLE = null_mut();
            if BCryptOpenAlgorithmProvider(&mut h, BCRYPT_SHA256_ALGORITHM, null_mut(), 0) != 0 {
                return Err("open SHA256 provider failed".into());
            }
            let mut out = [0u8; 32];
            let st = BCryptHash(
                h,
                null_mut(),
                0,
                input.as_ptr(),
                input.len() as u32,
                out.as_mut_ptr(),
                32,
            );
            BCryptCloseAlgorithmProvider(h, 0);
            if st != 0 {
                return Err(format!("SHA256 hash failed: {st}"));
            }
            Ok(out)
        }
    }

    /// Derive the AES-256 key from the passphrase using the fixed application
    /// salt. Used only for legacy v2/v3 envelopes and migration.
    pub(super) fn derive_key_v2(passphrase: &str) -> Result<[u8; KEY_LEN], String> {
        derive_key(passphrase, APP_SALT, ITERATIONS)
    }

    fn validate_v4_salt(salt: &[u8]) -> Result<(), String> {
        if salt.len() != SALT_LEN {
            return Err(format!(
                "invalid v4 salt length {} (expected {SALT_LEN} bytes)",
                salt.len()
            ));
        }
        Ok(())
    }

    fn validate_v4_iterations(iterations: u32) -> Result<(), String> {
        if !super::is_valid_v4_iterations(iterations) {
            return Err(format!(
                "invalid v4 iteration count {iterations} (expected {V4_MIN_ITERATIONS}..={V4_MAX_ITERATIONS})"
            ));
        }
        Ok(())
    }

    /// Derive an AES-256 key with an explicit salt and PBKDF2 iteration count.
    pub(super) fn derive_key_v4(
        passphrase: &str,
        salt: &[u8],
        iterations: u32,
    ) -> Result<[u8; KEY_LEN], String> {
        validate_v4_salt(salt)?;
        validate_v4_iterations(iterations)?;
        derive_key(passphrase, salt, iterations as u64)
    }

    /// Generate a random 16-byte salt for a new vault.
    pub(super) fn generate_salt() -> Result<[u8; SALT_LEN], String> {
        let mut salt = [0u8; SALT_LEN];
        gen_random(&mut salt)?;
        Ok(salt)
    }

    fn v4_header(salt: &[u8], iterations: u32) -> Result<[u8; V4_HEADER_LEN], String> {
        validate_v4_salt(salt)?;
        validate_v4_iterations(iterations)?;
        let mut header = [0u8; V4_HEADER_LEN];
        header[0] = VERSION_V4;
        header[1..1 + SALT_LEN].copy_from_slice(salt);
        header[1 + SALT_LEN..].copy_from_slice(&iterations.to_be_bytes());
        Ok(header)
    }

    /// Encrypt a v4 envelope with the cached vault key. The header records the
    /// random vault salt and iteration count and is authenticated together
    /// with `aad` by the GCM tag (and covered by the 4-byte hash prefix).
    pub(super) fn encrypt_v4(
        plaintext: &[u8],
        key: &[u8; KEY_LEN],
        salt: &[u8],
        iterations: u32,
        aad: &[u8],
    ) -> Result<String, String> {
        let header = v4_header(salt, iterations)?;
        let mut nonce = [0u8; NONCE_LEN];
        gen_random(&mut nonce)?;
        let mut full_aad = Vec::with_capacity(header.len() + aad.len());
        full_aad.extend_from_slice(&header);
        full_aad.extend_from_slice(aad);
        let (ct, tag) = aes_gcm_encrypt(key, &nonce, plaintext, &full_aad)?;
        let mut hash_input = Vec::with_capacity(header.len() + NONCE_LEN + TAG_LEN + ct.len());
        hash_input.extend_from_slice(&header);
        hash_input.extend_from_slice(&nonce);
        hash_input.extend_from_slice(&tag);
        hash_input.extend_from_slice(&ct);
        let hash = sha256(&hash_input)?;
        let mut buf = Vec::with_capacity(header.len() + NONCE_LEN + TAG_LEN + 4 + ct.len());
        buf.extend_from_slice(&header);
        buf.extend_from_slice(&nonce);
        buf.extend_from_slice(&tag);
        buf.extend_from_slice(&hash[..4]);
        buf.extend_from_slice(&ct);
        Ok(base64_encode(&buf))
    }

    /// Decrypt a v4 envelope with the cached vault key.
    pub(super) fn decrypt_v4(
        b64: &str,
        key: &[u8; KEY_LEN],
        aad: &[u8],
    ) -> Result<Vec<u8>, String> {
        let buf = base64_decode(b64)?;
        let payload_start = V4_HEADER_LEN + NONCE_LEN + TAG_LEN + 4;
        if buf.len() < payload_start || buf[0] != VERSION_V4 {
            return Err("not a v4 envelope".into());
        }
        let iterations =
            u32::from_be_bytes(buf[1 + SALT_LEN..V4_HEADER_LEN].try_into().unwrap());
        validate_v4_iterations(iterations)?;
        let header = &buf[..V4_HEADER_LEN];
        let nonce = &buf[V4_HEADER_LEN..V4_HEADER_LEN + NONCE_LEN];
        let tag = &buf[V4_HEADER_LEN + NONCE_LEN..V4_HEADER_LEN + NONCE_LEN + TAG_LEN];
        let hash_prefix = &buf[V4_HEADER_LEN + NONCE_LEN + TAG_LEN..payload_start];
        let ct = &buf[payload_start..];

        let mut nonce_arr = [0u8; NONCE_LEN];
        nonce_arr.copy_from_slice(nonce);
        let mut tag_arr = [0u8; TAG_LEN];
        tag_arr.copy_from_slice(tag);

        let mut hash_input = Vec::with_capacity(header.len() + NONCE_LEN + TAG_LEN + ct.len());
        hash_input.extend_from_slice(header);
        hash_input.extend_from_slice(&nonce_arr);
        hash_input.extend_from_slice(&tag_arr);
        hash_input.extend_from_slice(ct);
        let expected = sha256(&hash_input)?;
        if !constant_time_eq(&expected[..4], hash_prefix) {
            return Err("ciphertext hash mismatch (tampered or wrong data)".into());
        }
        let mut full_aad = Vec::with_capacity(header.len() + aad.len());
        full_aad.extend_from_slice(header);
        full_aad.extend_from_slice(aad);
        aes_gcm_decrypt(key, &nonce_arr, &tag_arr, ct, &full_aad)
    }

    fn v4_header_params(b64: &str) -> Result<([u8; SALT_LEN], u32), String> {
        let buf = base64_decode(b64)?;
        if buf.len() < V4_HEADER_LEN + NONCE_LEN + TAG_LEN + 4 || buf[0] != VERSION_V4 {
            return Err("not a v4 envelope".into());
        }
        let mut salt = [0u8; SALT_LEN];
        salt.copy_from_slice(&buf[1..1 + SALT_LEN]);
        let iterations =
            u32::from_be_bytes(buf[1 + SALT_LEN..V4_HEADER_LEN].try_into().unwrap());
        validate_v4_iterations(iterations)?;
        Ok((salt, iterations))
    }

    pub(super) fn encrypt_v4_with_passphrase(
        plaintext: &[u8],
        passphrase: &str,
        aad: &[u8],
    ) -> Result<String, String> {
        let salt = generate_salt()?;
        let key = derive_key_v4(passphrase, &salt, V4_ITERATIONS)?;
        encrypt_v4(plaintext, &key, &salt, V4_ITERATIONS, aad)
    }

    pub(super) fn decrypt_v4_with_passphrase(
        b64: &str,
        passphrase: &str,
        aad: &[u8],
    ) -> Result<Vec<u8>, String> {
        let (salt, iterations) = v4_header_params(b64)?;
        let key = derive_key_v4(passphrase, &salt, iterations)?;
        decrypt_v4(b64, &key, aad)
    }

    /// Encrypt using the cached-key v2 envelope:
    /// `0x02 || nonce[12] || tag[16] || sha256(nonce||tag||ct)[4] || ciphertext`.
    /// The 4-byte hash prefix lets us verify integrity/existence before the
    /// GCM tag check and gives a stable per-record identity (idempotency).
    pub(super) fn encrypt_v2(plaintext: &[u8], key: &[u8; KEY_LEN]) -> Result<String, String> {
        encrypt_envelope(VERSION_V2, plaintext, key, &[])
    }

    /// Decrypt a v2 envelope with the cached key.
    pub(super) fn decrypt_v2(b64: &str, key: &[u8; KEY_LEN]) -> Result<Vec<u8>, String> {
        decrypt_envelope(VERSION_V2, b64, key, &[])
    }

    /// Encrypt a v3 envelope: same layout as v2, but the GCM tag also
    /// authenticates `aad`, binding the ciphertext to its storage context
    /// (collection, record kind, device_id, date).
    pub(super) fn encrypt_v3(
        plaintext: &[u8],
        key: &[u8; KEY_LEN],
        aad: &[u8],
    ) -> Result<String, String> {
        encrypt_envelope(VERSION_V3, plaintext, key, aad)
    }

    /// Decrypt a v3 envelope; fails if `aad` differs from the value used to
    /// encrypt it (the blob was moved between records/contexts).
    pub(super) fn decrypt_v3(
        b64: &str,
        key: &[u8; KEY_LEN],
        aad: &[u8],
    ) -> Result<Vec<u8>, String> {
        decrypt_envelope(VERSION_V3, b64, key, aad)
    }

    fn encrypt_envelope(
        version: u8,
        plaintext: &[u8],
        key: &[u8; KEY_LEN],
        aad: &[u8],
    ) -> Result<String, String> {
        let mut nonce = [0u8; NONCE_LEN];
        gen_random(&mut nonce)?;
        let (ct, tag) = aes_gcm_encrypt(key, &nonce, plaintext, aad)?;
        let hash = sha256(&concat_nonce_tag_ct(&nonce, &tag, &ct))?;
        let mut buf = Vec::with_capacity(1 + NONCE_LEN + TAG_LEN + 4 + ct.len());
        buf.push(version);
        buf.extend_from_slice(&nonce);
        buf.extend_from_slice(&tag);
        buf.extend_from_slice(&hash[..4]);
        buf.extend_from_slice(&ct);
        Ok(base64_encode(&buf))
    }

    fn decrypt_envelope(
        version: u8,
        b64: &str,
        key: &[u8; KEY_LEN],
        aad: &[u8],
    ) -> Result<Vec<u8>, String> {
        let buf = base64_decode(b64)?;
        // 1 (ver) + 12 (nonce) + 16 (tag) + 4 (hash) + >=0 (ct)
        if buf.len() < 1 + NONCE_LEN + TAG_LEN + 4 {
            return Err("ciphertext too short".into());
        }
        if buf[0] != version {
            return Err(if version == VERSION_V3 {
                "not a v3 envelope".into()
            } else {
                "not a v2 envelope".into()
            });
        }
        let nonce = &buf[1..1 + NONCE_LEN];
        let tag = &buf[1 + NONCE_LEN..1 + NONCE_LEN + TAG_LEN];
        let hash_prefix = &buf[1 + NONCE_LEN + TAG_LEN..1 + NONCE_LEN + TAG_LEN + 4];
        let ct = &buf[1 + NONCE_LEN + TAG_LEN + 4..];

        let mut nonce_arr = [0u8; NONCE_LEN];
        nonce_arr.copy_from_slice(nonce);
        let mut tag_arr = [0u8; TAG_LEN];
        tag_arr.copy_from_slice(tag);

        let expected = sha256(&concat_nonce_tag_ct(&nonce_arr, &tag_arr, ct))?;
        if !constant_time_eq(&expected[..4], hash_prefix) {
            return Err("ciphertext hash mismatch (tampered or wrong data)".into());
        }

        aes_gcm_decrypt(&key, &nonce_arr, &tag_arr, ct, aad)
    }

    fn concat_nonce_tag_ct(nonce: &[u8], tag: &[u8], ct: &[u8]) -> Vec<u8> {
        let mut v = Vec::with_capacity(nonce.len() + tag.len() + ct.len());
        v.extend_from_slice(nonce);
        v.extend_from_slice(tag);
        v.extend_from_slice(ct);
        v
    }

    fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
        if a.len() != b.len() {
            return false;
        }
        let mut diff = 0u8;
        for (x, y) in a.iter().zip(b.iter()) {
            diff |= x ^ y;
        }
        diff == 0
    }

    fn aes_gcm_encrypt(
        key: &[u8; KEY_LEN],
        nonce: &[u8; NONCE_LEN],
        plaintext: &[u8],
        aad: &[u8],
    ) -> Result<(Vec<u8>, [u8; TAG_LEN]), String> {
        unsafe {
            let mut h_alg: BCRYPT_ALG_HANDLE = null_mut();
            if BCryptOpenAlgorithmProvider(&mut h_alg, BCRYPT_AES_ALGORITHM, null_mut(), 0) != 0 {
                return Err("open AES provider failed".into());
            }
            let mode = BCRYPT_CHAIN_MODE_GCM;
            let mode_bytes = pcwstr_bytes(mode);
            let st = BCryptSetProperty(
                h_alg as BCRYPT_HANDLE,
                BCRYPT_CHAINING_MODE,
                mode_bytes.as_ptr(),
                mode_bytes.len() as u32,
                0,
            );
            if st != 0 {
                BCryptCloseAlgorithmProvider(h_alg, 0);
                return Err(format!("set GCM chaining mode failed: {st}"));
            }

            let mut obj_len: u32 = 0;
            let mut obj_len_out: u32 = 0;
            let st = BCryptGetProperty(
                h_alg as BCRYPT_HANDLE,
                BCRYPT_OBJECT_LENGTH,
                &mut obj_len as *mut u32 as *mut u8,
                4,
                &mut obj_len_out,
                0,
            );
            if st != 0 {
                BCryptCloseAlgorithmProvider(h_alg, 0);
                return Err(format!("get object length failed: {st}"));
            }
            let mut key_obj = vec![0u8; obj_len as usize];
            let mut h_key: BCRYPT_KEY_HANDLE = null_mut();
            let st = BCryptGenerateSymmetricKey(
                h_alg,
                &mut h_key,
                key_obj.as_mut_ptr(),
                key_obj.len() as u32,
                key.as_ptr(),
                KEY_LEN as u32,
                0,
            );
            if st != 0 {
                BCryptCloseAlgorithmProvider(h_alg, 0);
                return Err(format!("generate symmetric key failed: {st}"));
            }

            let mut tag = [0u8; TAG_LEN];
            let info = BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO {
                cbSize: std::mem::size_of::<BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO>() as u32,
                dwInfoVersion: BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO_VERSION,
                pbNonce: nonce.as_ptr() as *mut u8,
                cbNonce: NONCE_LEN as u32,
                pbAuthData: if aad.is_empty() {
                    null_mut()
                } else {
                    aad.as_ptr() as *mut u8
                },
                cbAuthData: aad.len() as u32,
                pbTag: tag.as_mut_ptr(),
                cbTag: TAG_LEN as u32,
                pbMacContext: null_mut(),
                cbMacContext: 0,
                cbAAD: 0,
                cbData: 0,
                dwFlags: 0,
            };
            let mut ct = vec![0u8; plaintext.len()];
            let mut cb_result: u32 = 0;
            let st = BCryptEncrypt(
                h_key,
                plaintext.as_ptr(),
                plaintext.len() as u32,
                &info as *const _ as *const core::ffi::c_void,
                null_mut(),
                0,
                ct.as_mut_ptr(),
                ct.len() as u32,
                &mut cb_result,
                0,
            );
            BCryptDestroyKey(h_key);
            BCryptCloseAlgorithmProvider(h_alg, 0);
            if st != 0 {
                return Err(format!("BCryptEncrypt failed: {st}"));
            }
            Ok((ct, tag))
        }
    }

    fn aes_gcm_decrypt(
        key: &[u8; KEY_LEN],
        nonce: &[u8; NONCE_LEN],
        tag: &[u8; TAG_LEN],
        ciphertext: &[u8],
        aad: &[u8],
    ) -> Result<Vec<u8>, String> {
        unsafe {
            let mut h_alg: BCRYPT_ALG_HANDLE = null_mut();
            if BCryptOpenAlgorithmProvider(&mut h_alg, BCRYPT_AES_ALGORITHM, null_mut(), 0) != 0 {
                return Err("open AES provider failed".into());
            }
            let mode = BCRYPT_CHAIN_MODE_GCM;
            let mode_bytes = pcwstr_bytes(mode);
            let st = BCryptSetProperty(
                h_alg as BCRYPT_HANDLE,
                BCRYPT_CHAINING_MODE,
                mode_bytes.as_ptr(),
                mode_bytes.len() as u32,
                0,
            );
            if st != 0 {
                BCryptCloseAlgorithmProvider(h_alg, 0);
                return Err(format!("set GCM chaining mode failed: {st}"));
            }

            let mut obj_len: u32 = 0;
            let mut obj_len_out: u32 = 0;
            let st = BCryptGetProperty(
                h_alg as BCRYPT_HANDLE,
                BCRYPT_OBJECT_LENGTH,
                &mut obj_len as *mut u32 as *mut u8,
                4,
                &mut obj_len_out,
                0,
            );
            if st != 0 {
                BCryptCloseAlgorithmProvider(h_alg, 0);
                return Err(format!("get object length failed: {st}"));
            }
            let mut key_obj = vec![0u8; obj_len as usize];
            let mut h_key: BCRYPT_KEY_HANDLE = null_mut();
            let st = BCryptGenerateSymmetricKey(
                h_alg,
                &mut h_key,
                key_obj.as_mut_ptr(),
                key_obj.len() as u32,
                key.as_ptr(),
                KEY_LEN as u32,
                0,
            );
            if st != 0 {
                BCryptCloseAlgorithmProvider(h_alg, 0);
                return Err(format!("generate symmetric key failed: {st}"));
            }

            let info = BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO {
                cbSize: std::mem::size_of::<BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO>() as u32,
                dwInfoVersion: BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO_VERSION,
                pbNonce: nonce.as_ptr() as *mut u8,
                cbNonce: NONCE_LEN as u32,
                pbAuthData: if aad.is_empty() {
                    null_mut()
                } else {
                    aad.as_ptr() as *mut u8
                },
                cbAuthData: aad.len() as u32,
                pbTag: tag.as_ptr() as *mut u8,
                cbTag: TAG_LEN as u32,
                pbMacContext: null_mut(),
                cbMacContext: 0,
                cbAAD: 0,
                cbData: 0,
                dwFlags: 0,
            };
            let mut pt = vec![0u8; ciphertext.len()];
            let mut cb_result: u32 = 0;
            let st = BCryptDecrypt(
                h_key,
                ciphertext.as_ptr(),
                ciphertext.len() as u32,
                &info as *const _ as *const core::ffi::c_void,
                null_mut(),
                0,
                pt.as_mut_ptr(),
                pt.len() as u32,
                &mut cb_result,
                0,
            );
            BCryptDestroyKey(h_key);
            BCryptCloseAlgorithmProvider(h_alg, 0);
            if st != 0 {
                return Err("decryption failed: wrong passphrase or tampered data".into());
            }
            Ok(pt)
        }
    }

    #[allow(dead_code)]
    pub(super) fn encrypt(plaintext: &[u8], passphrase: &str) -> Result<String, String> {
        let mut salt = [0u8; SALT_LEN];
        gen_random(&mut salt)?;
        let mut nonce = [0u8; NONCE_LEN];
        gen_random(&mut nonce)?;
        let key = derive_key(passphrase, &salt, ITERATIONS)?;
        let (ct, tag) = aes_gcm_encrypt(&key, &nonce, plaintext, &[])?;
        let mut buf = Vec::with_capacity(SALT_LEN + NONCE_LEN + TAG_LEN + ct.len());
        buf.extend_from_slice(&salt);
        buf.extend_from_slice(&nonce);
        buf.extend_from_slice(&tag);
        buf.extend_from_slice(&ct);
        Ok(base64_encode(&buf))
    }

    pub(super) fn decrypt(b64: &str, passphrase: &str) -> Result<Vec<u8>, String> {
        let buf = base64_decode(b64)?;
        if buf.len() < SALT_LEN + NONCE_LEN + TAG_LEN {
            return Err("ciphertext too short".into());
        }
        let salt = &buf[0..SALT_LEN];
        let nonce = &buf[SALT_LEN..SALT_LEN + NONCE_LEN];
        let tag = &buf[SALT_LEN + NONCE_LEN..SALT_LEN + NONCE_LEN + TAG_LEN];
        let ct = &buf[SALT_LEN + NONCE_LEN + TAG_LEN..];

        let mut nonce_arr = [0u8; NONCE_LEN];
        nonce_arr.copy_from_slice(nonce);
        let mut tag_arr = [0u8; TAG_LEN];
        tag_arr.copy_from_slice(tag);

        let key = derive_key(passphrase, salt, ITERATIONS)?;
        aes_gcm_decrypt(&key, &nonce_arr, &tag_arr, ct, &[])
    }
}

#[cfg(not(windows))]
mod imp {
    const B64_CHARS: &[u8; 64] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

    pub(super) fn base64_decode(input: &str) -> Result<Vec<u8>, String> {
        let mut rev = [255u8; 256];
        for (i, &c) in B64_CHARS.iter().enumerate() {
            rev[c as usize] = i as u8;
        }
        let mut buf: Vec<u8> = Vec::with_capacity(input.len() * 3 / 4);
        let mut acc: u32 = 0;
        let mut bits: u32 = 0;
        for c in input.bytes() {
            match c {
                b'=' => break,
                b' ' | b'\n' | b'\r' | b'\t' => continue,
                _ => {
                    let val = rev[c as usize];
                    if val == 255 {
                        return Err("invalid base64 character".into());
                    }
                    acc = (acc << 6) | val as u32;
                    bits += 6;
                    if bits >= 8 {
                        bits -= 8;
                        buf.push((acc >> bits) as u8);
                    }
                }
            }
        }
        Ok(buf)
    }

    pub(super) fn is_supported() -> bool {
        false
    }
    pub(super) fn encrypt(_plaintext: &[u8], _passphrase: &str) -> Result<String, String> {
        Err("E2E encryption requires a Windows build".into())
    }
    pub(super) fn decrypt(_b64: &str, _passphrase: &str) -> Result<Vec<u8>, String> {
        Err("E2E encryption requires a Windows build".into())
    }
    pub(super) fn derive_key_v2(_passphrase: &str) -> Result<[u8; 32], String> {
        Err("E2E encryption requires a Windows build".into())
    }
    pub(super) fn encrypt_v2(_plaintext: &[u8], _key: &[u8; 32]) -> Result<String, String> {
        Err("E2E encryption requires a Windows build".into())
    }
    pub(super) fn decrypt_v2(_b64: &str, _key: &[u8; 32]) -> Result<Vec<u8>, String> {
        Err("E2E encryption requires a Windows build".into())
    }
    pub(super) fn encrypt_v3(
        _plaintext: &[u8],
        _key: &[u8; 32],
        _aad: &[u8],
    ) -> Result<String, String> {
        Err("E2E encryption requires a Windows build".into())
    }
    pub(super) fn decrypt_v3(
        _b64: &str,
        _key: &[u8; 32],
        _aad: &[u8],
    ) -> Result<Vec<u8>, String> {
        Err("E2E encryption requires a Windows build".into())
    }
    pub(super) fn derive_key_v4(
        _passphrase: &str,
        _salt: &[u8],
        _iterations: u32,
    ) -> Result<[u8; 32], String> {
        Err("E2E encryption requires a Windows build".into())
    }
    pub(super) fn generate_salt() -> Result<[u8; 16], String> {
        Err("E2E encryption requires a Windows build".into())
    }
    pub(super) fn encrypt_v4(
        _plaintext: &[u8],
        _key: &[u8; 32],
        _salt: &[u8],
        _iterations: u32,
        _aad: &[u8],
    ) -> Result<String, String> {
        Err("E2E encryption requires a Windows build".into())
    }
    pub(super) fn decrypt_v4(
        _b64: &str,
        _key: &[u8; 32],
        _aad: &[u8],
    ) -> Result<Vec<u8>, String> {
        Err("E2E encryption requires a Windows build".into())
    }
    pub(super) fn encrypt_v4_with_passphrase(
        _plaintext: &[u8],
        _passphrase: &str,
        _aad: &[u8],
    ) -> Result<String, String> {
        Err("E2E encryption requires a Windows build".into())
    }
    pub(super) fn decrypt_v4_with_passphrase(
        _b64: &str,
        _passphrase: &str,
        _aad: &[u8],
    ) -> Result<Vec<u8>, String> {
        Err("E2E encryption requires a Windows build".into())
    }
}

/// Whether E2E encryption primitives are available on this platform.
pub fn is_supported() -> bool {
    imp::is_supported()
}

/// Derive the legacy fixed-salt AES-256 key (v2/v3 envelopes and migration).
/// Call once and reuse via the v2/v3 envelopes to avoid per-record PBKDF2.
pub fn derive_key_v2(passphrase: &str) -> Result<[u8; 32], String> {
    imp::derive_key_v2(passphrase)
}

/// Generate a random 16-byte salt for a new v4 vault.
pub fn generate_salt() -> Result<[u8; 16], String> {
    imp::generate_salt()
}

/// Derive the AES-256 vault key from `passphrase`, a 16-byte `salt` and an
/// explicit PBKDF2 iteration count (v4 envelopes).
pub fn derive_key_v4(passphrase: &str, salt: &[u8], iterations: u32) -> Result<[u8; 32], String> {
    imp::derive_key_v4(passphrase, salt, iterations)
}

/// Encrypt with a cached v4 vault key. The envelope records `salt` and
/// `iterations`, and authenticates that header together with `aad`.
pub fn encrypt_v4_with_key(
    plaintext: &[u8],
    key: &[u8; 32],
    salt: &[u8],
    iterations: u32,
    aad: &[u8],
) -> Result<String, String> {
    imp::encrypt_v4(plaintext, key, salt, iterations, aad)
}

/// Decrypt a v4 envelope with the cached vault key.
pub fn decrypt_v4_with_key(b64: &str, key: &[u8; 32], aad: &[u8]) -> Result<Vec<u8>, String> {
    imp::decrypt_v4(b64, key, aad)
}

/// Encrypt with a fresh random vault salt and the default v4 iteration count,
/// deriving the key from `passphrase`.
pub fn encrypt_v4_public(
    plaintext: &[u8],
    passphrase: &str,
    aad: &[u8],
) -> Result<String, String> {
    imp::encrypt_v4_with_passphrase(plaintext, passphrase, aad)
}

/// Decrypt a v4 envelope by deriving the key from the salt and iteration count
/// recorded in its header.
pub fn decrypt_v4_public(b64: &str, passphrase: &str, aad: &[u8]) -> Result<Vec<u8>, String> {
    imp::decrypt_v4_with_passphrase(b64, passphrase, aad)
}

/// Encrypt with the cached key (v2 envelope). Prefer over [`encrypt`] when the
/// derived key is already in hand (avoids re-deriving).
pub fn encrypt_v2_public(plaintext: &[u8], key: &[u8; 32]) -> Result<String, String> {
    imp::encrypt_v2(plaintext, key)
}

/// Decrypt a v2 envelope with the cached key.
pub fn decrypt_v2_public(b64: &str, key: &[u8; 32]) -> Result<Vec<u8>, String> {
    imp::decrypt_v2(b64, key)
}

/// Encrypt with the cached key and bind the ciphertext to `aad` (v3 envelope).
pub fn encrypt_v3_public(
    plaintext: &[u8],
    key: &[u8; 32],
    aad: &[u8],
) -> Result<String, String> {
    imp::encrypt_v3(plaintext, key, aad)
}

/// Decrypt a v3 envelope; fails if `aad` does not match the encryption context.
pub fn decrypt_v3_public(b64: &str, key: &[u8; 32], aad: &[u8]) -> Result<Vec<u8>, String> {
    imp::decrypt_v3(b64, key, aad)
}

/// Base64 decode (exposed for callers that need to peek at the envelope).
pub fn base64_decode_public(b64: &str) -> Result<Vec<u8>, String> {
    imp::base64_decode(b64)
}

/// Encrypt `plaintext` with `passphrase` using the current v4 envelope: a
/// random per-message 16-byte salt and the default 600k PBKDF2 iterations.
/// Callers that hold a cached vault key should use [`encrypt_v4_with_key`]
/// instead to avoid re-deriving.
pub fn encrypt(plaintext: &[u8], passphrase: &str) -> Result<String, String> {
    imp::encrypt_v4_with_passphrase(plaintext, passphrase, &[])
}

/// Decrypt a base64 envelope produced by [`encrypt`] (v4), the legacy v1/v2
/// formats or a v4 envelope without AAD. Legacy blobs are transparently
/// decrypted with the legacy paths; one-time migration is the caller's
/// responsibility (see `MongoBackend`).
///
/// Only used for legacy migration and direct passphrase callers; normal
/// secure reads dispatch on the envelope version with a cached key instead.
pub fn decrypt(b64: &str, passphrase: &str) -> Result<Vec<u8>, String> {
    // Peek at the version byte without doing a full decode. The v1 envelope
    // starts with a 16-byte random salt (no fixed lead byte), so an envelope
    // whose first decoded byte is our explicit version marker is v2/v4;
    // otherwise fall back to the legacy v1 decoder.
    if let Ok(buf) = imp::base64_decode(b64) {
        match buf.first().copied() {
            Some(0x04) => {
                // A v1 envelope whose random salt happens to start with 0x04
                // (1/256) reaches this path; its integrity check fails there,
                // so fall through to the legacy decoder instead of erroring.
                if let Ok(out) = imp::decrypt_v4_with_passphrase(b64, passphrase, &[]) {
                    return Ok(out);
                }
            }
            Some(0x02) => {
                let key = imp::derive_key_v2(passphrase)?;
                // A v1 envelope whose random salt happens to start with 0x02
                // (1/256) reaches the v2 path; its hash check fails there, so
                // fall through to the legacy decoder instead of erroring out.
                if let Ok(out) = imp::decrypt_v2(b64, &key) {
                    return Ok(out);
                }
            }
            _ => {}
        }
    }
    imp::decrypt(b64, passphrase)
}

/// Encrypt-then-decrypt round trip on known data. Used at startup to fail
/// loudly (before any real data is touched) if the FFI wiring is wrong.
/// The test key is derived once and reused by every check so the self-test
/// stays cheap (the legacy `decrypt` fallback used to re-run PBKDF2 on each
/// rejected envelope).
pub fn self_test() -> Result<(), String> {
    if !imp::is_supported() {
        return Err("crypto not supported on this platform".into());
    }
    let passphrase = "self-test-passphrase";
    let pt = b"key-monitor e2e self-test payload";
    let key = derive_key_v2(passphrase)?;
    // v2 envelope round trip and wrong-key rejection.
    let ct = encrypt_v2_public(pt, &key)?;
    if decrypt_v2_public(&ct, &key)? != pt {
        return Err("self-test mismatch: decrypted bytes differ from plaintext".into());
    }
    let mut wrong_key = key;
    wrong_key[0] ^= 0xff;
    if decrypt_v2_public(&ct, &wrong_key).is_ok() {
        return Err("self-test failure: wrong key was accepted".into());
    }
    // v2 envelope integrity: a tampered ciphertext must be rejected.
    let mut tampered = ct.clone();
    if let Some(last) = tampered.chars().last() {
        let flipped = if last == 'A' { 'B' } else { 'A' };
        tampered.pop();
        tampered.push(flipped);
    }
    if decrypt_v2_public(&tampered, &key).is_ok() {
        return Err("self-test failure: tampered v2 envelope was accepted".into());
    }
    // v3 AAD binding: same key and ciphertext must only open under the same
    // context, and a tampered blob must be rejected.
    let bound = encrypt_v3_public(pt, &key, b"device-a\0date-1")?;
    if decrypt_v3_public(&bound, &key, b"device-a\0date-1")? != pt {
        return Err("self-test failure: v3 round trip mismatch".into());
    }
    if decrypt_v3_public(&bound, &key, b"device-b\0date-1").is_ok() {
        return Err("self-test failure: v3 accepted a different AAD context".into());
    }
    let mut tampered_v3 = bound.clone();
    if let Some(last) = tampered_v3.chars().last() {
        let flipped = if last == 'A' { 'B' } else { 'A' };
        tampered_v3.pop();
        tampered_v3.push(flipped);
    }
    if decrypt_v3_public(&tampered_v3, &key, b"device-a\0date-1").is_ok() {
        return Err("self-test failure: tampered v3 envelope was accepted".into());
    }
    // v4 envelope round trip (cached vault key) with header + AAD binding.
    let salt = [0x5au8; 16];
    let v4 = encrypt_v4_with_key(pt, &key, &salt, DEFAULT_V4_ITERATIONS, b"v4-context")?;
    if decrypt_v4_with_key(&v4, &key, b"v4-context")? != pt {
        return Err("self-test failure: v4 round trip mismatch".into());
    }
    if decrypt_v4_with_key(&v4, &key, b"other-context").is_ok() {
        return Err("self-test failure: v4 accepted a different AAD context".into());
    }
    let mut tampered_v4 = v4.clone();
    if let Some(last) = tampered_v4.chars().last() {
        let flipped = if last == 'A' { 'B' } else { 'A' };
        tampered_v4.pop();
        tampered_v4.push(flipped);
    }
    if decrypt_v4_with_key(&tampered_v4, &key, b"v4-context").is_ok() {
        return Err("self-test failure: tampered v4 envelope was accepted".into());
    }
    Ok(())
}

/// Explicit id wins; otherwise generate once and persist under `data_dir`.
/// A failure is an error, never a fresh ephemeral id (which would split one
/// machine into several E2E device namespaces).
pub fn load_or_create_device_id(explicit: Option<&str>, data_dir: Option<&std::path::Path>) -> Result<String, String> {
    if let Some(id) = explicit {
        if !id.trim().is_empty() {
            return Ok(id.trim().to_string());
        }
    }
    let path = data_dir
        .map(|d| d.join(".device_id"))
        .unwrap_or_else(|| std::path::PathBuf::from(".device_id"));
    if let Ok(existing) = std::fs::read_to_string(&path) {
        let id = existing.trim();
        if !id.is_empty() {
            return Ok(id.to_string());
        }
    }
    let generated = format!("dev-{:08x}{:08x}", rand_u32(), rand_u32());
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("无法创建设备标识目录 {}: {}", parent.display(), e))?;
    }
    std::fs::write(&path, &generated)
        .map_err(|e| format!("无法保存设备标识 {}: {}", path.display(), e))?;
    Ok(generated)
}

#[cfg(windows)]
fn rand_u32() -> u32 {
    let mut buf = [0u8; 4];
    unsafe {
        let mut h: windows_sys::Win32::Security::Cryptography::BCRYPT_ALG_HANDLE =
            std::ptr::null_mut();
        if windows_sys::Win32::Security::Cryptography::BCryptOpenAlgorithmProvider(
            &mut h,
            windows_sys::Win32::Security::Cryptography::BCRYPT_RNG_ALGORITHM,
            std::ptr::null_mut(),
            0,
        ) == 0
        {
            let _ = windows_sys::Win32::Security::Cryptography::BCryptGenRandom(
                h,
                buf.as_mut_ptr(),
                4,
                0,
            );
            windows_sys::Win32::Security::Cryptography::BCryptCloseAlgorithmProvider(h, 0);
        }
    }
    u32::from_le_bytes(buf)
}

#[cfg(not(windows))]
fn rand_u32() -> u32 {
    // Fallback only used when no device id file is available on non-Windows
    // (E2E itself is unsupported there anyway).
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    nanos ^ 0x9e3779b9
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// PBKDF2 derivations are counted process-wide; serialize every crypto test
    /// that derives a key so the counter assertions are deterministic.
    static DERIVE_TEST_LOCK: Mutex<()> = Mutex::new(());

    fn derive_lock() -> std::sync::MutexGuard<'static, ()> {
        DERIVE_TEST_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn encode_b64(input: &[u8]) -> String {
        const CHARS: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::with_capacity((input.len() + 2) / 3 * 4);
        for chunk in input.chunks(3) {
            let b0 = chunk[0] as u32;
            let b1 = *chunk.get(1).unwrap_or(&0) as u32;
            let b2 = *chunk.get(2).unwrap_or(&0) as u32;
            let n = (b0 << 16) | (b1 << 8) | b2;
            out.push(CHARS[((n >> 18) & 63) as usize] as char);
            out.push(CHARS[((n >> 12) & 63) as usize] as char);
            if chunk.len() > 1 {
                out.push(CHARS[((n >> 6) & 63) as usize] as char);
            } else {
                out.push('=');
            }
            if chunk.len() > 2 {
                out.push(CHARS[(n & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
        out
    }

    #[test]
    fn self_test_passes_with_aad_binding() {
        if !is_supported() {
            return;
        }
        let _guard = derive_lock();
        self_test().unwrap();
    }

    #[test]
    fn self_test_derives_key_once() {
        if !is_supported() {
            return;
        }
        let _guard = derive_lock();
        let before = key_derivation_count();
        self_test().unwrap();
        assert_eq!(
            key_derivation_count() - before,
            1,
            "self_test must derive its test key once and reuse it"
        );
    }

    #[test]
    fn v3_aad_roundtrip_binds_context() {
        if !is_supported() {
            return;
        }
        let _guard = derive_lock();
        let key = derive_key_v2("test-passphrase").unwrap();
        let blob = encrypt_v3_public(b"payload", &key, b"stats\0dev-a\02026-01-01").unwrap();
        assert_eq!(
            decrypt_v3_public(&blob, &key, b"stats\0dev-a\02026-01-01").unwrap(),
            b"payload"
        );
        assert!(decrypt_v3_public(&blob, &key, b"stats\0dev-b\02026-01-01").is_err());
        assert!(
            decrypt_v2_public(&blob, &key).is_err(),
            "a v3 envelope must not open as v2"
        );
    }

    #[test]
    fn v4_key_derivation_depends_on_salt_and_iterations() {
        if !is_supported() {
            return;
        }
        let _guard = derive_lock();
        let salt_a = [0x11u8; 16];
        let salt_b = [0x22u8; 16];
        let base = derive_key_v4("test-passphrase", &salt_a, 100_000).unwrap();
        assert_eq!(
            base,
            derive_key_v4("test-passphrase", &salt_a, 100_000).unwrap(),
            "same salt/iterations must be deterministic"
        );
        let other_salt = derive_key_v4("test-passphrase", &salt_b, 100_000).unwrap();
        assert_ne!(base, other_salt, "different salt must derive a different key");
        let other_iterations = derive_key_v4("test-passphrase", &salt_a, 100_001).unwrap();
        assert_ne!(
            base, other_iterations,
            "different iteration count must derive a different key"
        );
        assert!(derive_key_v4("test-passphrase", &[0u8; 8], 100_000).is_err());
        assert!(derive_key_v4("test-passphrase", &salt_a, 50_000).is_err());
    }

    #[test]
    fn v4_roundtrip_rejects_wrong_key_salt_or_aad() {
        if !is_supported() {
            return;
        }
        let _guard = derive_lock();
        let salt = [0x33u8; 16];
        let iterations = 100_000u32;
        let key = derive_key_v4("test-passphrase", &salt, iterations).unwrap();
        let aad = b"stats\0dev-a\02026-01-01";
        let blob = encrypt_v4_with_key(b"v4 payload", &key, &salt, iterations, aad).unwrap();
        let raw = base64_decode_public(&blob).unwrap();
        assert_eq!(raw.first().copied(), Some(0x04));
        assert_eq!(&raw[1..17], &salt[..]);
        assert_eq!(
            u32::from_be_bytes(raw[17..21].try_into().unwrap()),
            iterations
        );
        assert_eq!(decrypt_v4_with_key(&blob, &key, aad).unwrap(), b"v4 payload");
        assert!(decrypt_v4_with_key(&blob, &key, b"stats\0dev-b\02026-01-01").is_err());
        let wrong_salt_key =
            derive_key_v4("test-passphrase", &[0x44u8; 16], iterations).unwrap();
        assert!(
            decrypt_v4_with_key(&blob, &wrong_salt_key, aad).is_err(),
            "a key derived from another salt must not decrypt the blob"
        );
        // The passphrase API derives from the salt/iterations in the header.
        assert_eq!(
            decrypt_v4_public(&blob, "test-passphrase", aad).unwrap(),
            b"v4 payload"
        );
        assert!(decrypt_v4_public(&blob, "wrong-passphrase", aad).is_err());
        // Tampering with the recorded salt must be rejected.
        let mut tampered = raw.clone();
        tampered[1] ^= 0xff;
        let tampered_b64 = encode_b64(&tampered);
        assert!(decrypt_v4_with_key(&tampered_b64, &key, aad).is_err());
        assert!(decrypt_v4_public(&tampered_b64, "test-passphrase", aad).is_err());
    }

    #[test]
    fn legacy_v1_v2_v3_blobs_still_decrypt() {
        if !is_supported() {
            return;
        }
        let _guard = derive_lock();
        let passphrase = "test-passphrase";
        let key = derive_key_v2(passphrase).unwrap();
        // v1 (random-salt, per-record PBKDF2)
        let v1 = imp::encrypt(b"legacy v1", passphrase).unwrap();
        assert_eq!(decrypt(&v1, passphrase).unwrap(), b"legacy v1");
        // v2 fixed-salt envelope
        let v2 = encrypt_v2_public(b"legacy v2", &key).unwrap();
        assert_eq!(decrypt(&v2, passphrase).unwrap(), b"legacy v2");
        assert_eq!(decrypt_v2_public(&v2, &key).unwrap(), b"legacy v2");
        // v3 fixed-salt + AAD envelope
        let v3 = encrypt_v3_public(b"legacy v3", &key, b"aad").unwrap();
        assert_eq!(decrypt_v3_public(&v3, &key, b"aad").unwrap(), b"legacy v3");
        assert!(decrypt_v3_public(&v3, &key, b"other").is_err());
    }
}
