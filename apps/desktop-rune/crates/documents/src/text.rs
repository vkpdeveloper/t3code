//! Bytes to text, in whatever encoding a spreadsheet program left them.

use std::borrow::Cow;

use crate::state::Failure;

/// Byte order marks decide first, then UTF-8, then Windows-1252 for old exports. Bytes that are
/// plainly not text are refused.
pub fn decode(bytes: &[u8]) -> Result<Cow<'_, str>, Failure> {
    if let Some((encoding, mark)) = encoding_rs::Encoding::for_bom(bytes) {
        let (text, broken) = encoding.decode_without_bom_handling(&bytes[mark..]);
        return if broken { Err(NOT_TEXT.into()) } else { Ok(text) };
    }
    let head = &bytes[..bytes.len().min(8192)];
    if head.contains(&0) {
        let zeros = |odd: usize| head.iter().skip(odd).step_by(2).filter(|&&b| b == 0).count();
        let half = head.len() / 2;
        // Latin text in UTF-16 has a zero in every other byte.
        let wide = match (zeros(0) * 10 > half * 7, zeros(1) * 10 > half * 7) {
            (true, false) => encoding_rs::UTF_16BE,
            (false, true) => encoding_rs::UTF_16LE,
            _ => return Err("This file contains binary data.".into()),
        };
        let (text, broken) = wide.decode_without_bom_handling(bytes);
        return if broken { Err(NOT_TEXT.into()) } else { Ok(text) };
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        return Ok(text.into());
    }
    let controls = head.iter().filter(|b| b.is_ascii_control() && !b"\t\r\n\x0c".contains(b));
    if controls.count() > 0 {
        return Err(NOT_TEXT.into());
    }
    Ok(encoding_rs::WINDOWS_1252.decode_without_bom_handling(bytes).0)
}

/// The only addresses a file may open, and only when its link is pressed.
pub fn is_web(address: &str) -> bool {
    let starts = |scheme: &str| {
        address.get(..scheme.len()).is_some_and(|start| start.eq_ignore_ascii_case(scheme))
    };
    (starts("http://") || starts("https://"))
        && address.len() <= 8192
        && !address.contains(|c: char| c.is_control() || c.is_whitespace())
}

const NOT_TEXT: &str = "This file is not UTF-8 text. Open it in another app to view its contents.";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_encoding() {
        assert_eq!(decode("\u{feff}é".as_bytes()).unwrap(), "é");
        assert_eq!(decode(b"\xff\xfea\0,\0b\0").unwrap(), "a,b");
        assert_eq!(decode(b"a\0,\0b\0\n\0").unwrap(), "a,b\n");
        assert_eq!(decode(b"caf\xe9").unwrap(), "café");
        assert!(decode(b"\x7fELF\0\x01\x02\0\0\0").is_err());
    }
}
