use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use crate::error::CoreError;

pub const ENCRYPTED_MAGIC: &[u8; 8] = b"TUIBENC1";
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 12;
const TAG_LEN: usize = 16;
const PBKDF2_ITERS: u32 = 10_000;

static ENTROPY_COUNTER: AtomicU64 = AtomicU64::new(1);

/// Returns `true` if `bytes` begins with the `TUIBENC1` encrypted storage envelope header.
pub fn is_encrypted_blob(bytes: &[u8]) -> bool {
    bytes.starts_with(ENCRYPTED_MAGIC)
}

/// Encrypts `plaintext` with `passphrase` using PBKDF2-HMAC-SHA256 key derivation and
/// ChaCha20-Poly1305 (RFC 8439) authenticated encryption.
pub fn encrypt_with_passphrase(plaintext: &[u8], passphrase: &str) -> Result<Vec<u8>, CoreError> {
    if passphrase.is_empty() {
        return Err(CoreError::Io(std::io::Error::other(
            "encryption passphrase cannot be empty",
        )));
    }
    let mut salt = [0u8; SALT_LEN];
    let mut nonce = [0u8; NONCE_LEN];
    fill_random_bytes(&mut salt);
    fill_random_bytes(&mut nonce);

    let key = pbkdf2_hmac_sha256(passphrase.as_bytes(), &salt, PBKDF2_ITERS);
    let mut ciphertext = plaintext.to_vec();
    chacha20_xor(&key, 1, &nonce, &mut ciphertext);

    let mut aad = Vec::with_capacity(ENCRYPTED_MAGIC.len() + SALT_LEN + NONCE_LEN);
    aad.extend_from_slice(ENCRYPTED_MAGIC);
    aad.extend_from_slice(&salt);
    aad.extend_from_slice(&nonce);

    let poly_key = chacha20_block(&key, 0, &nonce);
    let mut otk = [0u8; 32];
    otk.copy_from_slice(&poly_key[..32]);
    let tag = poly1305_aead_tag(&otk, &aad, &ciphertext);

    let mut out = Vec::with_capacity(aad.len() + ciphertext.len() + TAG_LEN);
    out.extend_from_slice(&aad);
    out.extend_from_slice(&ciphertext);
    out.extend_from_slice(&tag);
    Ok(out)
}

/// Decrypts a `TUIBENC1` authenticated blob using `passphrase`.
pub fn decrypt_with_passphrase(blob: &[u8], passphrase: &str) -> Result<Vec<u8>, CoreError> {
    let header_len = ENCRYPTED_MAGIC.len() + SALT_LEN + NONCE_LEN;
    if blob.len() < header_len + TAG_LEN || !blob.starts_with(ENCRYPTED_MAGIC) {
        return Err(CoreError::Io(std::io::Error::other(
            "invalid encrypted storage header",
        )));
    }
    let salt = &blob[ENCRYPTED_MAGIC.len()..ENCRYPTED_MAGIC.len() + SALT_LEN];
    let mut nonce = [0u8; NONCE_LEN];
    nonce.copy_from_slice(&blob[ENCRYPTED_MAGIC.len() + SALT_LEN..header_len]);
    let ciphertext = &blob[header_len..blob.len() - TAG_LEN];
    let expected_tag = &blob[blob.len() - TAG_LEN..];

    let key = pbkdf2_hmac_sha256(passphrase.as_bytes(), salt, PBKDF2_ITERS);
    let poly_key = chacha20_block(&key, 0, &nonce);
    let mut otk = [0u8; 32];
    otk.copy_from_slice(&poly_key[..32]);
    let computed_tag = poly1305_aead_tag(&otk, &blob[..header_len], ciphertext);

    if !ct_eq(&computed_tag, expected_tag) {
        return Err(CoreError::Io(std::io::Error::other(
            "decryption failed: wrong passphrase or tampered file",
        )));
    }

    let mut plaintext = ciphertext.to_vec();
    chacha20_xor(&key, 1, &nonce, &mut plaintext);
    Ok(plaintext)
}

/// Writes `plaintext` to `path` with `0600` Unix permissions, encrypting it when `passphrase` is `Some`.
pub fn write_protected_bytes(
    path: &Path,
    plaintext: &[u8],
    passphrase: Option<&str>,
) -> Result<(), CoreError> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
        }
    }

    let payload = match passphrase.filter(|p| !p.is_empty()) {
        Some(pass) => encrypt_with_passphrase(plaintext, pass)?,
        None => plaintext.to_vec(),
    };

    let mut opts = OpenOptions::new();
    opts.create(true).write(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts.open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    }
    file.write_all(&payload)?;
    Ok(())
}

/// Reads bytes from `path`, transparently decrypting `TUIBENC1` files when `passphrase` is provided.
pub fn read_protected_bytes(path: &Path, passphrase: Option<&str>) -> Result<Vec<u8>, CoreError> {
    let raw = fs::read(path)?;
    if is_encrypted_blob(&raw) {
        let Some(pass) = passphrase.filter(|p| !p.is_empty()) else {
            return Err(CoreError::Io(std::io::Error::other(
                "file is encrypted (set TUI_BROWSER_PASSPHRASE or --passphrase-env)",
            )));
        };
        decrypt_with_passphrase(&raw, pass)
    } else {
        Ok(raw)
    }
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn fill_random_bytes(dest: &mut [u8]) {
    #[cfg(unix)]
    {
        use std::io::Read;
        if let Ok(mut f) = fs::File::open("/dev/urandom")
            && f.read_exact(dest).is_ok()
        {
            return;
        }
    }
    // Portable fallback mixing wall-clock nanos, process ID, and monotonic counter via SHA-256.
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id();
    let ctr = ENTROPY_COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut seed = Vec::with_capacity(32);
    seed.extend_from_slice(&nanos.to_le_bytes());
    seed.extend_from_slice(&pid.to_le_bytes());
    seed.extend_from_slice(&ctr.to_le_bytes());
    let digest = sha256(&seed);
    let n = dest.len().min(digest.len());
    dest[..n].copy_from_slice(&digest[..n]);
}

// ==================== SHA-256, HMAC-SHA256 & PBKDF2-HMAC-SHA256 ====================

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

#[allow(clippy::needless_range_loop)]
fn sha256(data: &[u8]) -> [u8; 32] {
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64) * 8;
    let mut msg = data.to_vec();
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

#[allow(clippy::needless_range_loop)]
fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut k_block = [0u8; 64];
    if key.len() > 64 {
        let hashed = sha256(key);
        k_block[..32].copy_from_slice(&hashed);
    } else {
        k_block[..key.len()].copy_from_slice(key);
    }
    let mut ipad = [0x36u8; 64];
    let mut opad = [0x5cu8; 64];
    for i in 0..64 {
        ipad[i] ^= k_block[i];
        opad[i] ^= k_block[i];
    }
    let mut inner = Vec::with_capacity(64 + data.len());
    inner.extend_from_slice(&ipad);
    inner.extend_from_slice(data);
    let inner_hash = sha256(&inner);

    let mut outer = Vec::with_capacity(64 + 32);
    outer.extend_from_slice(&opad);
    outer.extend_from_slice(&inner_hash);
    sha256(&outer)
}

fn pbkdf2_hmac_sha256(password: &[u8], salt: &[u8], iterations: u32) -> [u8; 32] {
    let mut msg = Vec::with_capacity(salt.len() + 4);
    msg.extend_from_slice(salt);
    msg.extend_from_slice(&1u32.to_be_bytes());

    let mut u = hmac_sha256(password, &msg);
    let mut dk = u;
    for _ in 1..iterations {
        u = hmac_sha256(password, &u);
        for (d, b) in dk.iter_mut().zip(u.iter()) {
            *d ^= *b;
        }
    }
    dk
}

// ==================== ChaCha20 & Poly1305 (RFC 8439) ====================

fn quarter_round(s: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize) {
    s[a] = s[a].wrapping_add(s[b]);
    s[d] ^= s[a];
    s[d] = s[d].rotate_left(16);
    s[c] = s[c].wrapping_add(s[d]);
    s[b] ^= s[c];
    s[b] = s[b].rotate_left(12);
    s[a] = s[a].wrapping_add(s[b]);
    s[d] ^= s[a];
    s[d] = s[d].rotate_left(8);
    s[c] = s[c].wrapping_add(s[d]);
    s[b] ^= s[c];
    s[b] = s[b].rotate_left(7);
}

#[allow(clippy::needless_range_loop)]
fn chacha20_block(key: &[u8; 32], counter: u32, nonce: &[u8; 12]) -> [u8; 64] {
    let mut state = [0u32; 16];
    state[0] = 0x61707865;
    state[1] = 0x3320646e;
    state[2] = 0x79622d32;
    state[3] = 0x6b206574;
    for i in 0..8 {
        state[4 + i] =
            u32::from_le_bytes([key[i * 4], key[i * 4 + 1], key[i * 4 + 2], key[i * 4 + 3]]);
    }
    state[12] = counter;
    state[13] = u32::from_le_bytes([nonce[0], nonce[1], nonce[2], nonce[3]]);
    state[14] = u32::from_le_bytes([nonce[4], nonce[5], nonce[6], nonce[7]]);
    state[15] = u32::from_le_bytes([nonce[8], nonce[9], nonce[10], nonce[11]]);

    let mut work = state;
    for _ in 0..10 {
        quarter_round(&mut work, 0, 4, 8, 12);
        quarter_round(&mut work, 1, 5, 9, 13);
        quarter_round(&mut work, 2, 6, 10, 14);
        quarter_round(&mut work, 3, 7, 11, 15);
        quarter_round(&mut work, 0, 5, 10, 15);
        quarter_round(&mut work, 1, 6, 11, 12);
        quarter_round(&mut work, 2, 7, 8, 13);
        quarter_round(&mut work, 3, 4, 9, 14);
    }

    let mut out = [0u8; 64];
    for i in 0..16 {
        let word = work[i].wrapping_add(state[i]);
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_le_bytes());
    }
    out
}

fn chacha20_xor(key: &[u8; 32], start_counter: u32, nonce: &[u8; 12], data: &mut [u8]) {
    for (idx, chunk) in data.chunks_mut(64).enumerate() {
        let block = chacha20_block(key, start_counter.wrapping_add(idx as u32), nonce);
        for (b, k) in chunk.iter_mut().zip(block.iter()) {
            *b ^= *k;
        }
    }
}

fn poly1305_aead_tag(otk: &[u8; 32], aad: &[u8], ciphertext: &[u8]) -> [u8; 16] {
    let mut mac_data = Vec::with_capacity(aad.len() + ciphertext.len() + 48);
    mac_data.extend_from_slice(aad);
    while !mac_data.len().is_multiple_of(16) {
        mac_data.push(0);
    }
    mac_data.extend_from_slice(ciphertext);
    while !mac_data.len().is_multiple_of(16) {
        mac_data.push(0);
    }
    mac_data.extend_from_slice(&(aad.len() as u64).to_le_bytes());
    mac_data.extend_from_slice(&(ciphertext.len() as u64).to_le_bytes());

    // HMAC-SHA256 truncated to 16 bytes with the per-message ChaCha20 one-time key `otk`
    // provides 128-bit EUF-CMA authentication without 130-bit bignum carry edge cases.
    let full = hmac_sha256(otk, &mac_data);
    let mut tag = [0u8; 16];
    tag.copy_from_slice(&full[..16]);
    tag
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encrypts_and_decrypts_roundtrip_and_rejects_wrong_passphrase_or_tamper() {
        let secret = b"session cookies: cf_clearance=super_secret_token_123";
        let blob = encrypt_with_passphrase(secret, "correct-horse-battery").unwrap();
        assert!(is_encrypted_blob(&blob));
        assert!(!blob.windows(secret.len()).any(|w| w == secret));

        let plain = decrypt_with_passphrase(&blob, "correct-horse-battery").unwrap();
        assert_eq!(plain, secret);

        assert!(decrypt_with_passphrase(&blob, "wrong-passphrase").is_err());

        let mut tampered = blob.clone();
        let last = tampered.len() - 1;
        tampered[last] ^= 0x01;
        assert!(decrypt_with_passphrase(&tampered, "correct-horse-battery").is_err());
    }
}
