use aes::Aes128;
use aes::cipher::generic_array::GenericArray;
use aes::cipher::{BlockEncrypt, KeyInit};

pub const TAG_LEN: usize = 16;
pub const IV_LEN: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GcmError {
    BadIvLength,
    TooShort,
    TagMismatch,
}

impl std::fmt::Display for GcmError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            GcmError::BadIvLength => "the IV must be 12 bytes",
            GcmError::TooShort => "the data is shorter than the authentication tag",
            GcmError::TagMismatch => "authentication failed: wrong key or tampered data",
        })
    }
}

impl std::error::Error for GcmError {}

fn gmul(x: u128, y: u128) -> u128 {
    let mut z = 0u128;
    let mut v = y;
    for i in 0..128 {
        if (x >> (127 - i)) & 1 == 1 {
            z ^= v;
        }
        let lsb = v & 1;
        v >>= 1;
        if lsb == 1 {
            v ^= 0xE1u128 << 120;
        }
    }
    z
}

fn block_of(chunk: &[u8]) -> u128 {
    let mut b = [0u8; 16];
    b[..chunk.len()].copy_from_slice(chunk);
    u128::from_be_bytes(b)
}

fn ghash(h: u128, ciphertext: &[u8]) -> u128 {
    let mut y = 0u128;
    for chunk in ciphertext.chunks(16) {
        y = gmul(y ^ block_of(chunk), h);
    }
    let lens = ciphertext.len() as u128 * 8;
    gmul(y ^ lens, h)
}

fn encrypt_block(cipher: &Aes128, block: u128) -> u128 {
    let mut b = GenericArray::clone_from_slice(&block.to_be_bytes());
    cipher.encrypt_block(&mut b);
    u128::from_be_bytes(b.into())
}

fn counter_block(iv: &[u8], counter: u32) -> u128 {
    let mut b = [0u8; 16];
    b[..12].copy_from_slice(iv);
    b[12..].copy_from_slice(&counter.to_be_bytes());
    u128::from_be_bytes(b)
}

fn ctr_apply(cipher: &Aes128, iv: &[u8], data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    for (i, chunk) in data.chunks(16).enumerate() {
        let ks =
            encrypt_block(cipher, counter_block(iv, 2u32.wrapping_add(i as u32))).to_be_bytes();
        out.extend(chunk.iter().zip(ks.iter()).map(|(a, b)| a ^ b));
    }
    out
}

fn tag_for(cipher: &Aes128, iv: &[u8], ciphertext: &[u8]) -> [u8; 16] {
    let h = encrypt_block(cipher, 0);
    let s = ghash(h, ciphertext);
    (encrypt_block(cipher, counter_block(iv, 1)) ^ s).to_be_bytes()
}

pub fn encrypt(key: &[u8; 16], iv: &[u8], plaintext: &[u8]) -> Result<Vec<u8>, GcmError> {
    if iv.len() != IV_LEN {
        return Err(GcmError::BadIvLength);
    }
    let cipher = Aes128::new(GenericArray::from_slice(key));
    let mut out = ctr_apply(&cipher, iv, plaintext);
    let tag = tag_for(&cipher, iv, &out);
    out.extend_from_slice(&tag);
    Ok(out)
}

pub fn decrypt(key: &[u8; 16], iv: &[u8], data: &[u8]) -> Result<Vec<u8>, GcmError> {
    if iv.len() != IV_LEN {
        return Err(GcmError::BadIvLength);
    }
    if data.len() < TAG_LEN {
        return Err(GcmError::TooShort);
    }
    let (ciphertext, tag) = data.split_at(data.len() - TAG_LEN);
    let cipher = Aes128::new(GenericArray::from_slice(key));
    let expected = tag_for(&cipher, iv, ciphertext);
    let diff = expected
        .iter()
        .zip(tag.iter())
        .fold(0u8, |acc, (a, b)| acc | (a ^ b));
    if diff != 0 {
        return Err(GcmError::TagMismatch);
    }
    Ok(ctr_apply(&cipher, iv, ciphertext))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unhex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn nist_case_1_empty_plaintext() {
        let out = encrypt(&[0; 16], &[0; 12], &[]).unwrap();
        assert_eq!(out, unhex("58e2fccefa7e3061367f1d57a4e7455a"));
    }

    #[test]
    fn nist_case_2_one_zero_block() {
        let out = encrypt(&[0; 16], &[0; 12], &[0; 16]).unwrap();
        assert_eq!(
            out,
            unhex("0388dace60b6a392f328c2b971b2fe78ab6e47d42cec13bdf53a67b21257bddf")
        );
    }

    #[test]
    fn nist_case_3_four_blocks() {
        let key: [u8; 16] = unhex("feffe9928665731c6d6a8f9467308308")
            .try_into()
            .unwrap();
        let iv = unhex("cafebabefacedbaddecaf888");
        let plain = unhex(
            "d9313225f88406e5a55909c5aff5269a86a7a9531534f7da2e4c303d8a318a721c3c0c95956809532fcf0e2449a6b525b16aedf5aa0de657ba637b391aafd255",
        );
        let expected = unhex(
            "42831ec2217774244b7221b784d0d49ce3aa212f2c02a4e035c17e2329aca12e21d514b25466931c7d8f6a5aac84aa051ba30b396a0aac973d58e091473f59854d5c2af327cd64a62cf35abd2ba6fab4",
        );
        assert_eq!(encrypt(&key, &iv, &plain).unwrap(), expected);
        assert_eq!(decrypt(&key, &iv, &expected).unwrap(), plain);
    }

    #[test]
    fn partial_block_roundtrip() {
        let key = [7u8; 16];
        let iv = [9u8; 12];
        let msg = b"seventeen bytes!!";
        let sealed = encrypt(&key, &iv, msg).unwrap();
        assert_eq!(sealed.len(), msg.len() + TAG_LEN);
        assert_eq!(decrypt(&key, &iv, &sealed).unwrap(), msg);
    }

    #[test]
    fn tampering_is_rejected() {
        let key = [1u8; 16];
        let iv = [2u8; 12];
        let mut sealed = encrypt(&key, &iv, b"hello").unwrap();
        sealed[0] ^= 1;
        assert_eq!(decrypt(&key, &iv, &sealed), Err(GcmError::TagMismatch));
        assert_eq!(
            decrypt(&[3u8; 16], &iv, &sealed),
            Err(GcmError::TagMismatch)
        );
    }

    #[test]
    fn rejects_bad_lengths() {
        assert_eq!(
            decrypt(&[0; 16], &[0; 8], &[0; 20]),
            Err(GcmError::BadIvLength)
        );
        assert_eq!(
            decrypt(&[0; 16], &[0; 12], &[0; 4]),
            Err(GcmError::TooShort)
        );
    }
}
