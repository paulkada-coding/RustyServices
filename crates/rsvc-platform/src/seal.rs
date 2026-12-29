//! The key of the project, which says that a new version is ours. Only the public half is here; how the other one is kept is
//! in `docs/distribution.md`.

use rsvc_core::update::{SIGNATURE_LENGTH, Seal, from_hex};
use windows::Win32::Security::Cryptography::{
    BCRYPT_ECCPUBLIC_BLOB, BCRYPT_ECDSA_P256_ALG_HANDLE, BCRYPT_ECDSA_PUBLIC_P256_MAGIC, BCRYPT_FLAGS,
    BCRYPT_KEY_HANDLE, BCRYPT_SHA256_ALG_HANDLE, BCryptDestroyKey, BCryptHash, BCryptImportKeyPair,
    BCryptVerifySignature,
};

/// The two coordinates of the point, 32 bytes each, in hexadecimal.
#[cfg(not(feature = "update-test"))]
const KEY: &str = include_str!("../update-key.txt");
/// For the test of an update from one version to the next: a key made for that moment, and thrown away.
#[cfg(feature = "update-test")]
const KEY: &str = match option_env!("RSVC_TEST_UPDATE_KEY") {
    Some(key) => key,
    None => "",
};

const HALF: usize = 32;

/// ECDSA on the curve P-256 with SHA-256, made by Windows.
pub struct ProjectSeal(Option<[u8; 2 * HALF]>);

impl ProjectSeal {
    pub fn new() -> Self {
        Self::with_key(KEY)
    }

    fn with_key(key: &str) -> Self {
        Self(from_hex(key.trim()).and_then(|key| key.try_into().ok()))
    }

    /// Otherwise nothing is ours, and there is no reason to look for new versions.
    pub fn has_key(&self) -> bool {
        self.0.is_some()
    }
}

impl Default for ProjectSeal {
    fn default() -> Self {
        Self::new()
    }
}

impl Seal for ProjectSeal {
    fn is_ours(&self, text: &[u8], signature: &[u8]) -> bool {
        let (Some(key), Some(hash)) = (&self.0, self.sha256(text)) else { return false };
        if signature.len() != SIGNATURE_LENGTH {
            return false;
        }
        // The header says which curve it is, and how long each half is.
        let mut blob = Vec::from(BCRYPT_ECDSA_PUBLIC_P256_MAGIC.to_le_bytes());
        blob.extend((HALF as u32).to_le_bytes());
        blob.extend(key);
        let mut handle = BCRYPT_KEY_HANDLE::default();
        // SAFETY: the buffers live until the end of the calls, which know their length. The key is destroyed once.
        unsafe {
            let made = BCryptImportKeyPair(
                BCRYPT_ECDSA_P256_ALG_HANDLE,
                None,
                BCRYPT_ECCPUBLIC_BLOB,
                &mut handle,
                &blob,
                0,
            );
            if made.is_err() {
                return false;
            }
            let result = BCryptVerifySignature(handle, None, &hash, signature, BCRYPT_FLAGS(0));
            let _ = BCryptDestroyKey(handle);
            result.is_ok()
        }
    }

    fn sha256(&self, bytes: &[u8]) -> Option<[u8; 32]> {
        let mut hash = [0; 32];
        // SAFETY: the buffers live until the end of the call, which knows their length.
        unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, bytes, &mut hash) }.is_ok().then_some(hash)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rsvc_core::update::{Release, hex};

    // The example of RFC 6979, A.2.5: P-256, SHA-256, message "sample".
    const X: &str = "60fed4ba255a9d31c961eb74c6356d68c049b8923b61fa6ce669622e60f29fb6";
    const Y: &str = "7903fe1008b8bc99a41ae9e95628bc64f2f1b20c2d7e9f5177a3c294d4462299";
    const R: &str = "efd48b2aacb6a8fd1140dd9cd45e81d69d2c877b56aaf991c34d0ea84eaf3716";
    const S: &str = "f7cb1c942d657c41d436c7a1b6e29f65f3e900dbb9aff4064dc4ab2f843acda8";

    #[test]
    fn a_published_example_is_good_and_nothing_else_is() {
        let seal = ProjectSeal::with_key(&format!("{X}{Y}\r\n"));
        let signature = from_hex(&format!("{R}{S}")).unwrap();
        assert!(seal.has_key() && seal.is_ours(b"sample", &signature));
        assert!(!seal.is_ours(b"samplE", &signature));
        assert!(!seal.is_ours(b"sample", &signature[1..]));
        assert!(!seal.is_ours(b"sample", &[0; 64]));
        for at in [0, 31, 32, 63] {
            let mut wrong = signature.clone();
            wrong[at] ^= 1;
            assert!(!seal.is_ours(b"sample", &wrong), "{at}");
        }
        assert!(!ProjectSeal::with_key(&format!("{Y}{X}")).is_ours(b"sample", &signature), "another key");
    }

    /// Made with `tools/release/key.ps1` and a key that was not kept.
    #[test]
    fn what_the_release_script_signs_is_good() {
        let key = "2c022213f2aafa79d0827f27cc666f5f17e77a49607d995109a65fead3010e9e\
                   100e9fac64db9bb680dc3df3c6962f4f559485c769086fe801ea4c6db2253877";
        let signature = "ac27b447ea277222efe01e5cb2582b456136e262efd947d65d78b7316a12bae2\
                         ce9571c3b625882bf53e91151555770d9b132b5fa57ecb284337db09e7383f3d";
        let text = concat!(
            r#"{"app":"RustyWinAdmin","version":"9.9.9","size":98304,"sha256":"#,
            r#""23240ef9f8b0a9a324110b1c2331de31dc1b0e08f5359cb707e51a939af56cd3"}"#
        );
        let (seal, signature) = (ProjectSeal::with_key(key), from_hex(signature).unwrap());
        let installed = "9.9.8".parse().unwrap();
        let release = Release::read(&seal, text.as_bytes(), &signature, installed).unwrap();
        assert_eq!((release.version.to_string(), release.size), ("9.9.9".to_owned(), 98304));
    }

    #[test]
    fn without_a_key_nothing_is_ours() {
        for key in ["", "00", "not a key"] {
            let seal = ProjectSeal::with_key(key);
            assert!(!seal.has_key() && !seal.is_ours(b"sample", &[0; 64]), "{key}");
        }
    }

    #[test]
    fn the_known_hash_of_a_text() {
        let hash = ProjectSeal::new().sha256(b"abc").unwrap();
        assert_eq!(hex(&hash), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
}
