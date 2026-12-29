//! Settings that somebody has packed into a link.

use std::io::Read;

use flate2::read::ZlibDecoder;

/// Reads base64 in the form for addresses as well as in the usual one, with or without its end.
pub fn base64(text: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::with_capacity(text.len() / 4 * 3);

    let (mut held, mut bits) = (0_u32, 0);

    for letter in text.trim().trim_end_matches('=').bytes() {
        let value = match letter {
            b'A'..=b'Z' => letter - b'A',
            b'a'..=b'z' => letter - b'a' + 26,
            b'0'..=b'9' => letter - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        };

        held = held << 6 | u32::from(value);
        bits += 6;

        if bits >= 8 {
            bits -= 8;

            bytes.push((held >> bits) as u8);

            held &= (1 << bits) - 1;
        }
    }

    // a single letter at the end holds less than a byte
    (bits < 6).then_some(bytes)
}

/// Unpacks what zlib has packed, unless that is larger than `most`.
pub fn inflate(bytes: &[u8], most: u64) -> Option<Vec<u8>> {
    let mut whole = Vec::new();

    ZlibDecoder::new(bytes).take(most + 1).read_to_end(&mut whole).ok()?;

    (whole.len() as u64 <= most).then_some(whole)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_way_to_write_base64_is_read() {
        assert_eq!(base64("aGk="), Some(b"hi".to_vec()));
        assert_eq!(base64("aGk"), Some(b"hi".to_vec()));
        assert_eq!(base64("aGkh\n"), Some(b"hi!".to_vec()));
        assert_eq!((base64("-_-_"), base64("+/+/")), (Some(vec![251, 255, 191]), Some(vec![251, 255, 191])));
        assert_eq!((base64(""), base64("a b"), base64("aGkhA")), (Some(Vec::new()), None, None));
    }

    #[test]
    fn what_unpacks_to_too_much_is_refused() {
        let packed = base64("eJxLTCQMAPx+DaU=").unwrap();

        assert_eq!(inflate(&packed, 1000), Some(vec![b'a'; 36]));
        assert_eq!((inflate(&packed, 35), inflate(b"nothing", 1000)), (None, None));
    }
}
