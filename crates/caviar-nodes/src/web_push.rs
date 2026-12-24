//! Web Push message encryption (RFC 8291, `aes128gcm`), which some UnifiedPush servers
//! require of every message with a body.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ring::rand::{SecureRandom, SystemRandom};
use ring::{aead, agreement, hkdf};

/// One record holds the whole message.
const RECORD_SIZE: u32 = 4096;
const SALT_LEN: usize = 16;

#[derive(Debug, PartialEq, Eq)]
pub struct EncryptionError(&'static str);

impl std::fmt::Display for EncryptionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

const FAILED: EncryptionError = EncryptionError("could not encrypt the message");

/// Encrypts `message` for a subscriber. `p256dh` (its public key) and `auth` (its secret) are
/// base64url. The result is the body of a request with `Content-Encoding: aes128gcm`.
pub fn encrypt(message: &[u8], p256dh: &str, auth: &str) -> Result<Vec<u8>, EncryptionError> {
    let decode = |key: &str| {
        URL_SAFE_NO_PAD
            .decode(key.trim_end_matches('='))
            .map_err(|_| EncryptionError("the device's push keys are malformed"))
    };
    let (receiver, auth) = (decode(p256dh)?, decode(auth)?);

    let rng = SystemRandom::new();
    let mut salt = [0; SALT_LEN];
    rng.fill(&mut salt).map_err(|_| FAILED)?;
    let private = agreement::EphemeralPrivateKey::generate(&agreement::ECDH_P256, &rng)
        .map_err(|_| FAILED)?;
    let sender = private.compute_public_key().map_err(|_| FAILED)?;
    let peer = agreement::UnparsedPublicKey::new(&agreement::ECDH_P256, &receiver);
    let (key, nonce) = agreement::agree_ephemeral(private, &peer, |shared| {
        derive(shared, &auth, &receiver, sender.as_ref(), &salt)
    })
    .map_err(|_| EncryptionError("the device's public push key is invalid"))??;
    seal(message, &salt, sender.as_ref(), &key, nonce)
}

type KeyAndNonce = ([u8; 16], [u8; 12]);

fn derive(
    shared: &[u8],
    auth: &[u8],
    receiver: &[u8],
    sender: &[u8],
    salt: &[u8],
) -> Result<KeyAndNonce, EncryptionError> {
    let mut secret = [0; 32];
    expand(
        auth,
        shared,
        &[b"WebPush: info\0", receiver, sender],
        &mut secret,
    )?;
    let (mut key, mut nonce) = ([0; 16], [0; 12]);
    expand(salt, &secret, &[b"Content-Encoding: aes128gcm\0"], &mut key)?;
    expand(salt, &secret, &[b"Content-Encoding: nonce\0"], &mut nonce)?;
    Ok((key, nonce))
}

/// HKDF-SHA-256 filling `out`.
fn expand(
    salt: &[u8],
    secret: &[u8],
    info: &[&[u8]],
    out: &mut [u8],
) -> Result<(), EncryptionError> {
    struct Length(usize);
    impl hkdf::KeyType for Length {
        fn len(&self) -> usize {
            self.0
        }
    }
    hkdf::Salt::new(hkdf::HKDF_SHA256, salt)
        .extract(secret)
        .expand(info, Length(out.len()))
        .and_then(|okm| okm.fill(out))
        .map_err(|_| FAILED)
}

fn seal(
    message: &[u8],
    salt: &[u8; SALT_LEN],
    sender: &[u8],
    key: &[u8; 16],
    nonce: [u8; 12],
) -> Result<Vec<u8>, EncryptionError> {
    let key = aead::UnboundKey::new(&aead::AES_128_GCM, key).map_err(|_| FAILED)?;
    let mut record = message.to_vec();
    record.push(2); // Marks the last record.
    aead::LessSafeKey::new(key)
        .seal_in_place_append_tag(
            aead::Nonce::assume_unique_for_key(nonce),
            aead::Aad::empty(),
            &mut record,
        )
        .map_err(|_| FAILED)?;
    let sender_len = u8::try_from(sender.len()).map_err(|_| FAILED)?;
    let mut body = Vec::with_capacity(SALT_LEN + 5 + sender.len() + record.len());
    body.extend_from_slice(salt);
    body.extend_from_slice(&RECORD_SIZE.to_be_bytes());
    body.push(sender_len);
    body.extend_from_slice(sender);
    body.extend_from_slice(&record);
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b64(text: &str) -> Vec<u8> {
        URL_SAFE_NO_PAD.decode(text).unwrap()
    }

    /// The worked example of RFC 8291, appendix A.
    #[test]
    fn matches_the_rfc_example() {
        let receiver = b64(
            "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4",
        );
        let sender = b64(
            "BP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8",
        );
        let salt: [u8; 16] = b64("DGv6ra1nlYgDCS1FRnbzlw").try_into().unwrap();
        let (key, nonce) = derive(
            &b64("kyrL1jIIOHEzg3sM2ZWRHDRB62YACZhhSlknJ672kSs"),
            &b64("BTBZMqHH6r4Tts7J_aSIgg"),
            &receiver,
            &sender,
            &salt,
        )
        .unwrap();
        assert_eq!(key.to_vec(), b64("oIhVW04MRdy2XN9CiKLxTg"));
        assert_eq!(nonce.to_vec(), b64("4h_95klXJ5E_qnoN"));
        let body = seal(
            b"When I grow up, I want to be a watermelon",
            &salt,
            &sender,
            &key,
            nonce,
        )
        .unwrap();
        let expected = "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMo\
                        ZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A_yl95bQpu6cVPTpK4Mqgkf\
                        1CXztLVBSt2Ks3oZwbuwXPXLWyouBWLVWGNWQexSgSxsj_Qulcy4a-fN";
        assert_eq!(URL_SAFE_NO_PAD.encode(body), expected);
    }

    #[test]
    fn the_receiver_can_decrypt() {
        let rng = SystemRandom::new();
        let private =
            agreement::EphemeralPrivateKey::generate(&agreement::ECDH_P256, &rng).unwrap();
        let receiver = private.compute_public_key().unwrap();
        let auth = [7; 16];
        let body = encrypt(
            b"ping",
            &URL_SAFE_NO_PAD.encode(receiver.as_ref()),
            &URL_SAFE_NO_PAD.encode(auth),
        )
        .unwrap();
        let (salt, sender) = (&body[..16], &body[21..86]);
        let peer = agreement::UnparsedPublicKey::new(&agreement::ECDH_P256, sender);
        let (key, nonce) = agreement::agree_ephemeral(private, &peer, |shared| {
            derive(shared, &auth, receiver.as_ref(), sender, salt)
        })
        .unwrap()
        .unwrap();
        let key = aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_128_GCM, &key).unwrap());
        let mut record = body[86..].to_vec();
        let plain = key
            .open_in_place(
                aead::Nonce::assume_unique_for_key(nonce),
                aead::Aad::empty(),
                &mut record,
            )
            .unwrap();
        assert_eq!(plain, b"ping\x02");
    }

    #[test]
    fn rejects_bad_keys() {
        assert!(encrypt(b"x", "not base64!", "AAAA").is_err());
        let off_curve = URL_SAFE_NO_PAD.encode([4; 65]);
        assert!(encrypt(b"x", &off_curve, "BTBZMqHH6r4Tts7J_aSIgg").is_err());
    }
}
