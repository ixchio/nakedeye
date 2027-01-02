// Prints public keys, shared secrets and signatures for fixed private keys: the release build's copy
// of ring has to print exactly what the original prints (see tune_test.py).
#![allow(deprecated)]
use ring::{agreement::{self, EphemeralPrivateKey, X25519, ECDH_P256, agree_ephemeral}, digest, signature::{self, *}, test::rand::FixedSliceRandom};

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn main() {
    let count: u32 = std::env::args().nth(1).and_then(|n| n.parse().ok()).unwrap_or(2000);
    let mut keys: Vec<[u8; 32]> = vec![];
    // small, sparse and dense numbers, and the ones next to the order of P-256
    for bit in 0..256 {
        let mut k = [0u8; 32];
        k[31 - bit / 8] = 1 << (bit % 8);
        keys.push(k);
        for less in [1u8, 2, 3] {
            let mut m = k;
            let mut i = 31;
            let mut take = less;
            loop {
                let (v, under) = m[i].overflowing_sub(take);
                m[i] = v;
                if !under || i == 0 { break }
                take = 1;
                i -= 1;
            }
            keys.push(m);
        }
    }
    let order = [0xffu8, 0xff, 0xff, 0xff, 0, 0, 0, 0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
        0xbc, 0xe6, 0xfa, 0xad, 0xa7, 0x17, 0x9e, 0x84, 0xf3, 0xb9, 0xca, 0xc2, 0xfc, 0x63, 0x25, 0x51];
    for less in 0..60u8 {
        let mut k = order;
        k[31] = k[31].wrapping_sub(less);
        keys.push(k);
    }
    for i in 0..count {
        keys.push(digest::digest(&digest::SHA256, &i.to_be_bytes()).as_ref().try_into().unwrap());
    }
    let (mut made, mut signed, mut refused) = (0, 0, 0);
    let mut last: Option<[u8; 32]> = None;
    for k in &keys {
        let rng = FixedSliceRandom { bytes: k };
        for (name, alg) in [("x25519", &X25519), ("p256", &ECDH_P256)] {
            match EphemeralPrivateKey::generate(alg, &rng) {
                Ok(private) => {
                    let public = private.compute_public_key().unwrap();
                    print!("{name} {} {}", hex(k), hex(public.as_ref()));
                    if let Some(other) = last {
                        let other = FixedSliceRandom { bytes: &other };
                        let theirs = EphemeralPrivateKey::generate(alg, &other).unwrap();
                        let their_public = theirs.compute_public_key().unwrap();
                        let a = agree_ephemeral(private, &agreement::UnparsedPublicKey::new(alg, their_public.as_ref()), |s| hex(s)).unwrap();
                        let b = agree_ephemeral(theirs, &agreement::UnparsedPublicKey::new(alg, public.as_ref()), |s| hex(s)).unwrap();
                        assert_eq!(a, b);
                        print!(" {a}");
                    }
                    println!();
                    made += 1;
                    if name == "p256" {
                        let pair = EcdsaKeyPair::from_private_key_and_public_key(&ECDSA_P256_SHA256_ASN1_SIGNING, k, public.as_ref(), &rng).unwrap();
                        let text = &k[..7];
                        let s = pair.sign(&rng, text).unwrap();
                        let check = signature::UnparsedPublicKey::new(&ECDSA_P256_SHA256_ASN1, public.as_ref());
                        check.verify(text, s.as_ref()).unwrap();
                        assert!(check.verify(&k[1..8], s.as_ref()).is_err() || k[..7] == k[1..8]);
                        println!("signed {}", hex(s.as_ref()));
                        signed += 1;
                        last = Some(*k);
                    }
                }
                Err(_) => {
                    println!("{name} {} refused", hex(k));
                    refused += 1;
                }
            }
        }
    }
    eprintln!("{made} keys made, {signed} signatures made and checked, {refused} numbers refused");
}
