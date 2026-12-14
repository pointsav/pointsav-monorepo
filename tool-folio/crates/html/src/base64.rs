// SPDX-License-Identifier: Apache-2.0
// SPDX-FileCopyrightText: 2026 Woodfine Capital Projects Inc.

//! Standard base64 (RFC 4648, with padding) for `data:` URIs.

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Length of the encoding of `n` bytes, or `None` on overflow.
pub(crate) fn encoded_len(n: usize) -> Option<usize> {
    n.checked_add(2)?.checked_div(3)?.checked_mul(4)
}

fn sym(index: u32) -> char {
    let i = usize::try_from(index & 63).unwrap_or(0);
    ALPHABET.get(i).map_or('A', |b| char::from(*b))
}

/// Encode `data` as base64 text.
pub(crate) fn encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(encoded_len(data.len()).unwrap_or(0));
    for chunk in data.chunks(3) {
        let at = |i: usize| chunk.get(i).copied().unwrap_or(0);
        let n = u32::from_be_bytes([0, at(0), at(1), at(2)]);
        out.push(sym(n.wrapping_shr(18)));
        out.push(sym(n.wrapping_shr(12)));
        out.push(if chunk.len() > 1 {
            sym(n.wrapping_shr(6))
        } else {
            '='
        });
        out.push(if chunk.len() > 2 { sym(n) } else { '=' });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{encode, encoded_len};

    // REQ: FOLIO-REQ-100
    #[test]
    fn rfc_4648_vectors() {
        let v = [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ];
        for (plain, coded) in v {
            assert_eq!(encode(plain.as_bytes()), coded);
            assert_eq!(encoded_len(plain.len()), Some(coded.len()));
        }
    }

    // REQ: FOLIO-REQ-100
    #[test]
    fn every_byte_value_uses_the_full_alphabet() {
        let all: Vec<u8> = (0..=255).collect();
        let text = encode(&all);
        assert_eq!(text.len(), encoded_len(256).unwrap());
        assert!(text.starts_with("AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8gISIjJCUm"));
        assert!(text.ends_with("+/w=="), "{text}");
        assert_eq!(encoded_len(usize::MAX), None);
    }
}
