//! secp256k1 keys and signatures, as viem makes them: RFC6979 deterministic nonces, low-s,
//! `v` of 27 or 28.

use std::fmt;

use k256::ecdsa::{self, RecoveryId, SigningKey, VerifyingKey};
use serde::{Serialize, Serializer};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use super::{Address, keccak};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyError {
    /// Not 32 bytes of hex, or not a valid secp256k1 scalar. The input is never echoed.
    InvalidPrivateKey,
    /// `r` and `s` do not recover to a public key.
    InvalidSignature,
}

impl fmt::Display for KeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidPrivateKey => "not a valid secp256k1 private key",
            Self::InvalidSignature => "signature does not recover to a public key",
        })
    }
}

impl std::error::Error for KeyError {}

/// A secp256k1 private key. The scalar is wiped on drop, and `Debug` shows only the address.
pub struct PrivateKey(SigningKey);

impl PrivateKey {
    /// 64 hex digits, with or without `0x`.
    pub fn from_hex(input: &str) -> Result<Self, KeyError> {
        let digits = input.strip_prefix("0x").unwrap_or(input);
        let mut bytes = Zeroizing::new([0u8; 32]);
        hex::decode_to_slice(digits, bytes.as_mut_slice())
            .map_err(|_| KeyError::InvalidPrivateKey)?;
        SigningKey::from_slice(bytes.as_slice())
            .map(Self)
            .map_err(|_| KeyError::InvalidPrivateKey)
    }

    pub fn address(&self) -> Address {
        address_of(self.0.verifying_key())
    }

    /// The secret as `0x` and 64 lowercase hex digits, for a keystore. Wiped on drop.
    pub fn to_hex(&self) -> Zeroizing<String> {
        let mut bytes = self.0.to_bytes();
        let mut hex = Zeroizing::new(String::with_capacity(66));
        hex.push_str("0x");
        for byte in bytes.iter() {
            hex.push(char::from(HEX_DIGITS[usize::from(byte >> 4)]));
            hex.push(char::from(HEX_DIGITS[usize::from(byte & 0xf)]));
        }
        bytes.as_mut_slice().zeroize();
        hex
    }
}

const HEX_DIGITS: &[u8; 16] = b"0123456789abcdef";

impl ZeroizeOnDrop for PrivateKey {}

impl fmt::Debug for PrivateKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PrivateKey")
            .field("address", &self.address())
            .finish_non_exhaustive()
    }
}

fn address_of(key: &VerifyingKey) -> Address {
    let point = key.to_sec1_point(false);
    let hash = keccak(&point.as_bytes()[1..]);
    let mut address = [0u8; 20];
    address.copy_from_slice(&hash[12..]);
    Address::from_bytes(address)
}

/// The `signature` object of an exchange request: `{"r":"0x…","s":"0x…","v":27}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Signature {
    #[serde(serialize_with = "hex32")]
    pub r: [u8; 32],
    #[serde(serialize_with = "hex32")]
    pub s: [u8; 32],
    pub v: u8,
}

fn hex32<S: Serializer>(bytes: &[u8; 32], serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&format!("0x{}", hex::encode(bytes)))
}

/// Signs a 32-byte EIP-712 digest as is (no further hashing).
pub fn sign(digest: &[u8; 32], key: &PrivateKey) -> Signature {
    let (signature, recovery) = key.0.sign_prehash_recoverable(digest);
    let (r, s) = signature.split_bytes();
    Signature {
        r: r.into(),
        s: s.into(),
        v: 27 + u8::from(recovery.is_y_odd()),
    }
}

/// The address whose key made `signature` over `digest`.
pub fn recover_address(digest: &[u8; 32], signature: &Signature) -> Result<Address, KeyError> {
    let recovery = match signature.v {
        27 => RecoveryId::new(false, false),
        28 => RecoveryId::new(true, false),
        _ => return Err(KeyError::InvalidSignature),
    };
    let parsed = ecdsa::Signature::from_scalars(signature.r, signature.s)
        .map_err(|_| KeyError::InvalidSignature)?;
    VerifyingKey::recover_from_prehash(digest, &parsed, recovery)
        .map(|key| address_of(&key))
        .map_err(|_| KeyError::InvalidSignature)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Hardhat's first dev account: a key the whole internet knows. Test use only.
    const DEV_KEY: &str = "0xac0974bec39a17e36ba4a6b4d238ff944bacb478cbed5efcae784d7bf4f2ff80";

    #[test]
    fn derives_the_well_known_address() {
        let key = PrivateKey::from_hex(DEV_KEY).unwrap();
        assert_eq!(
            key.address().to_string(),
            "0xf39fd6e51aad88f6f4ce6ab8827279cfffb92266"
        );
    }

    #[test]
    fn debug_shows_the_address_and_never_the_secret() {
        let key = PrivateKey::from_hex(DEV_KEY).unwrap();
        let shown = format!("{key:?}");
        assert!(shown.contains("0xf39fd6e51aad88f6f4ce6ab8827279cfffb92266"));
        assert!(!shown.contains(&DEV_KEY[2..10]));
    }

    #[test]
    fn exports_the_secret_as_lowercase_hex() {
        let key = PrivateKey::from_hex(&DEV_KEY.to_uppercase().replace("0X", "")).unwrap();
        assert_eq!(key.to_hex().as_str(), DEV_KEY);
    }

    #[test]
    fn rejects_bad_keys() {
        for input in [
            "",
            "0x12",
            &"00".repeat(32),
            &"ff".repeat(32),
            &"zz".repeat(32),
        ] {
            assert_eq!(
                PrivateKey::from_hex(input).unwrap_err(),
                KeyError::InvalidPrivateKey
            );
        }
    }
}
