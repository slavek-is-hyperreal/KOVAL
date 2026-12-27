//! Signs the tokens of the tests. It shares nothing with `jwt.rs`, which reads
//! them, and is itself held against published examples below.

use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine as _};
use ring::rand::SystemRandom;
use ring::signature::{EcdsaKeyPair, EcdsaSigningAlgorithm, RsaKeyPair, ECDSA_P256_SHA256_FIXED_SIGNING, ECDSA_P384_SHA384_FIXED_SIGNING, RSA_PKCS1_SHA256};
use ring::{hmac, rand::SecureRandom};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Alg {
    ES256,
    ES384,
    RS256,
    HS256,
}

/// `key`: PKCS #8 for ES256 and ES384, the PKCS #1 DER for RS256, the secret
/// itself for HS256.
fn signature(alg: Alg, key: &[u8], signed: &[u8]) -> Vec<u8> {
    let random: &dyn SecureRandom = &SystemRandom::new();
    let ec = |a: &'static EcdsaSigningAlgorithm| EcdsaKeyPair::from_pkcs8(a, key, random).unwrap().sign(random, signed).unwrap().as_ref().to_vec();
    match alg {
        Alg::ES256 => ec(&ECDSA_P256_SHA256_FIXED_SIGNING),
        Alg::ES384 => ec(&ECDSA_P384_SHA384_FIXED_SIGNING),
        Alg::RS256 => {
            let key = RsaKeyPair::from_der(key).unwrap();
            let mut out = vec![0; key.public().modulus_len()];
            key.sign(&RSA_PKCS1_SHA256, random, signed, &mut out).unwrap();
            out
        }
        Alg::HS256 => hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, key), signed).as_ref().to_vec(),
    }
}

fn token(alg: Alg, key: &[u8], header: &[u8], claims: &[u8]) -> String {
    let signed = format!("{}.{}", B64.encode(header), B64.encode(claims));
    let signature = signature(alg, key, signed.as_bytes());
    format!("{signed}.{}", B64.encode(signature))
}

/// A token as a provider makes it.
pub(crate) fn mint(alg: Alg, kid: &str, key: &[u8], claims: &serde_json::Value) -> String {
    let header = serde_json::json!({ "typ": "JWT", "alg": format!("{alg:?}"), "kid": kid });
    token(alg, key, header.to_string().as_bytes(), claims.to_string().as_bytes())
}

mod tests {
    use super::*;
    use ring::signature::{UnparsedPublicKey, VerificationAlgorithm, ECDSA_P256_SHA256_FIXED, ECDSA_P384_SHA384_FIXED};

    // RFC 7515, appendix A.1 (HS256), A.2 (RS256, its key written as PKCS #1) and A.3 (ES256).
    const HS256_KEY: &str = "AyM1SysPpbyDfgZld3umj1qzKObwVMkoqQ-EstJQLr_T-1qS0gZH75aKtMN3Yj0iPS4hcgUuTwjAzZr1Z9CAow";
    const HS256: &str = "eyJ0eXAiOiJKV1QiLA0KICJhbGciOiJIUzI1NiJ9.eyJpc3MiOiJqb2UiLA0KICJleHAiOjEzMDA4MTkzODAsDQogImh0dHA6Ly9leGFtcGxlLmNvbS9pc19\
     yb290Ijp0cnVlfQ.dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
    const RS256_KEY: &str = "MIIEowIBAAKCAQEAofgWCuLjybRlzo0tZWJjNiuSfb4p4fAkd_wWJcyQoTbji9k0l8W26mPddxHmfHQp-Vaw-4qPCJrcS2mJPMEzP1Pt0Bm4d4QlL-yRT-\
     SFd2lZS-pCgNMsD1W_YpRPEwOWvG6b32690r2jZ47soMZo9wGzjb_7OMg0LOL-bSf63kpaSHSXndS5z5rexMdbBYUsLA9e-KXBdQOS-\
     UTo7WTBEMa2R2CapHg665xsmtdVMTBQY4uDZlxvb3qCo5ZwKh9kG4LT6_I5IhlJH7aGhyxXFvUK-\
     DWNmoudF8NAco9_h9iaGNj8q2ethFkMLs91kzk2PAcDTW9gb54h4FRWyuXpoQIDAQABAoIBABKucaRpzQorw35SbEUAVx8dYXUdZOlJcHtiWQ-dC6V8ljxAH\
     j_PLyzTveyI5QO_xkObCyjIL303l2cfUhPu2MFaJdjVzqACXuOrLot_eSFvxjvqVidTtAZExqFRJ9mylUVAoLvhowVWmC1On95fZCXxTUtxNEG1Xcc7m0rtz\
     JKs45J-N_V9DP1edYH6USyPSWGp6wuA-KgHRnKKVf9GRx80JQY7nVNkL17eHoTWEwga-lwi0FEoW9Y7lDtWXYmKBWhUE-\
     U8PGxlJf8f40493HDw1WRQ_aSLoS4QTp3rn7gYgeHEvfJdkkf0UMhlknlo53M09EFPdadQ4TlUbjqKc50CgYEA4BzEEOtIpmVdVEZNCqS7baC4crd0pqnRH_\
     5IB3jw3bcxGn6QLvnEtfdUdiYrqBdss1l58BQ3KhooKeQTa9AB0Hw_Py5PJdTJNPY8cQn7ouZ2KKDcmnPGBY5t7yLc1QlQ5xHdwW1VhvKn-\
     nXqhJTBgIPgtldC-KDV5z-y2XDwGUcCgYEAuQPEfgmVtjL0Uyyx88GZFF1fOunH3-\
     7cepKmtH4pxhtCoHqpWmT8YAmZxaewHgHAjLYsp1ZSe7zFYHj7C6ul7TjeLQeZD_YwD66t62wDmpe_HlB-TnBA-\
     njbglfIsRLtXlnDzQkv5dTltRJ11BKBBypeeF6689rjcJIDEz9RWdcCgYAHAp9XcCSrn8wVkMVkKdb7DOX4IKjzdahm-\
     ctDAJN4O_y7OW5FKebvUjdAIt2GuoTZ71iTG-7F0F-lP88jtjP4U4qe7VHoewl4MKOfXZKTe-\
     YCS1XbNvfgwJ3Ltyl1OH9hWvu2yza7q-d5PCsDzqtm27kxuvULVeya-TEdAB1ijQKBgQCH_3r6YrVH_uCWGy6bzV1nGNOdjKc9tmkfOJmN54dxdixdpozCQ6\
     U4OxZrsj3FcOhHBsqAHvX2uuYjagqvo3cOj1TRqNocX40omfCCMx3bD1yPPf_6TI2XECva_ggqEY2mYzmIiA5LVVmc5nrybr-lssFKneeyxN2Wq93S0iJMdQ\
     KBgCGHewxzoa1r8ZMD0LETNrToK423K377UCYqXfg5XMclbrjPbEC3YI1ZNqMtuhdBJqUnBi6tjKMF-\
     34Xf0CUN8ncuXGO2CAYvO8PdyCixHX52ybaDjy1FtCE6yUXjoKNXKvUm7MWGsAYH6f4IegOetN5NvmUMFStCSkh7ixZLkN1";
    const RS256: &str = "eyJhbGciOiJSUzI1NiJ9.eyJpc3MiOiJqb2UiLA0KICJleHAiOjEzMDA4MTkzODAsDQogImh0dHA6Ly9leGFtcGxlLmNvbS9pc19yb290Ijp0cnVlfQ.cC4h\
     iUPoj9Eetdgtv3hF80EGrhuB__dzERat0XF9g2VtQgr9PJbu3XOiZj5RZmh7AAuHIm4Bh-\
     0Qc_lF5YKt_O8W2Fp5jujGbds9uJdbF9CUAr7t1dnZcAcQjbKBYNX4BAynRFdiuB--\
     f_nZLgrnbyTyWzO75vRK5h6xBArLIARNPvkSjtQBMHlb1L07Qe7K0GarZRmB_eSN9383LcOLn6_dO--xi12jzDwusC-\
     eOkHWEsqtFZESc6BfI7noOPqvhJ1phCnvWh6IeYI2w9QOYEUipUTI8np6LbgGY9Fs98rqVt5AXLIhWkWywlVmtVrBp0igcN_IoypGlUPQGe77Rw";
    const ES256_XY: [&str; 2] = ["f83OJ3D2xF1Bg8vub9tLe1gHMzV76e8Tus9uPHvRVEU", "x_FEzRu9m36HLN_tue659LNpXW6pCyStikYjKIWI5a0"];
    const ES256: &str = "eyJhbGciOiJFUzI1NiJ9.eyJpc3MiOiJqb2UiLA0KICJleHAiOjEzMDA4MTkzODAsDQogImh0dHA6Ly9leGFtcGxlLmNvbS9pc19yb290Ijp0cnVlfQ.DtEh\
     U3ljbEg8L38VWAfUAqOyKAM6-Xx-F4GawxaepmXFCgfTjDxw5djxLa8ISlSApmWQxfKTUJqPP3-Kg6NU1Q";
    // RFC 6979, appendix A.2.6: P-384 with SHA-384 over the text "sample".
    const P384_XY: &str = "ec3a4e415b4e19a4568618029f427fa5da9a8bc4ae92e02e06aae5286b300c64def8f0ea9055866064a254515480bc138015d9b72d7d57244ea8ef9a\
     c0c621896708a59367f9dfb9f54ca84b3f1c9db1288b231c3ae0d4fe7344fd2533264720";
    const P384_RS: &str = "94edbb92a5ecb8aad4736e56c691916b3f88140666ce9fa73d64c4ea95ad133c81a648152e44acf96e36dd1e80fabe4699ef4aeb15f178cea1fe40db\
     2603138f130e740a19624526203b6351d0a3a94fa329c145786e679e7b82c71a38628ac8";

    fn parts(token: &str) -> [Vec<u8>; 3] {
        let parts: Vec<Vec<u8>> = token.split('.').map(|p| B64.decode(p).unwrap()).collect();
        parts.try_into().unwrap()
    }

    /// These two signatures have no chance in them: the same token, byte by byte.
    #[test]
    fn the_signer_makes_the_published_tokens() {
        for (alg, key, published) in [(Alg::HS256, HS256_KEY, HS256), (Alg::RS256, RS256_KEY, RS256)] {
            let [header, claims, _] = parts(published);
            assert_eq!(token(alg, &B64.decode(key).unwrap(), &header, &claims), published, "{alg:?}");
        }
    }

    /// ECDSA signs with a random number. So one check has to accept the published
    /// signature and that of the signer, and neither over another text.
    #[test]
    fn the_signer_agrees_with_the_published_signatures() {
        let one = |alg: Alg, signing: &'static EcdsaSigningAlgorithm, check: &'static dyn VerificationAlgorithm, public: Vec<u8>, signed: &[u8], published: &[u8]| {
            let holds = |public: &[u8], signed: &[u8], signature: &[u8]| UnparsedPublicKey::new(check, public).verify(signed, signature).is_ok();
            assert!(holds(&public, signed, published) && !holds(&public, b"another", published), "{alg:?}");
            let random = SystemRandom::new();
            let key = EcdsaKeyPair::generate_pkcs8(signing, &random).unwrap();
            let own = ring::signature::KeyPair::public_key(&EcdsaKeyPair::from_pkcs8(signing, key.as_ref(), &random).unwrap()).as_ref().to_vec();
            let made = signature(alg, key.as_ref(), signed);
            assert!(holds(&own, signed, &made) && !holds(&own, b"another", &made) && !holds(&public, signed, &made), "{alg:?}");
        };
        let public = [vec![4], B64.decode(ES256_XY[0]).unwrap(), B64.decode(ES256_XY[1]).unwrap()].concat();
        let (signed, _) = ES256.rsplit_once('.').unwrap();
        one(Alg::ES256, &ECDSA_P256_SHA256_FIXED_SIGNING, &ECDSA_P256_SHA256_FIXED, public, signed.as_bytes(), &parts(ES256)[2]);
        let bytes = |hex: &str| (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect::<Vec<u8>>();
        one(Alg::ES384, &ECDSA_P384_SHA384_FIXED_SIGNING, &ECDSA_P384_SHA384_FIXED, [vec![4], bytes(P384_XY)].concat(), b"sample", &bytes(P384_RS));
    }

    #[test]
    fn a_minted_token_says_what_it_was_given() {
        let claims = serde_json::json!({ "sub": "u", "exp": 5 });
        let [header, said, _] = parts(&mint(Alg::HS256, "k1", b"s", &claims));
        let read = |b: &[u8]| serde_json::from_slice::<serde_json::Value>(b).unwrap();
        assert_eq!((read(&header), read(&said)), (serde_json::json!({ "typ": "JWT", "alg": "HS256", "kid": "k1" }), claims));
    }
}
