//! Small text helpers shared by the JPG and MP4 code.

/// Trims, drops an empty value, as the rest of HeaderCrab does.
pub fn clean(text: &str) -> Option<String> {
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

/// Splits a list stored as one string (e.g. "Konata; Kagami"), trims each
/// item and drops empty and repeated ones (ignoring case), keeping order.
pub fn split_list(text: &str, separators: &[char]) -> Vec<String> {
    unique(text.split(separators).map(str::to_string))
}

/// Trims and drops empty and repeated items (ignoring case), keeping order.
pub fn unique(items: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    let mut out = Vec::new();
    for item in items {
        let item = item.trim();
        if item.is_empty() {
            continue;
        }
        let key = item.to_lowercase();
        if !seen.contains(&key) {
            seen.push(key);
            out.push(item.to_string());
        }
    }
    out
}

/// UTF-16 little-endian, stopping at the first NUL.
pub fn from_utf16le(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .take_while(|&u| u != 0)
        .collect();
    String::from_utf16_lossy(&units)
}

/// UTF-16 big-endian, stopping at the first NUL.
pub fn from_utf16be(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|c| u16::from_be_bytes([c[0], c[1]]))
        .take_while(|&u| u != 0)
        .collect();
    String::from_utf16_lossy(&units)
}

/// UTF-16 little-endian with a terminating NUL.
pub fn to_utf16le_nul(text: &str) -> Vec<u8> {
    text.encode_utf16()
        .chain(std::iter::once(0))
        .flat_map(u16::to_le_bytes)
        .collect()
}

/// Text stored as bytes that should be UTF-8 but may be Latin-1 (older
/// cameras and programs), without trailing NULs.
pub fn from_bytes(bytes: &[u8]) -> String {
    let end = bytes.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
    let bytes = &bytes[..end];
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_string(),
        Err(_) => bytes.iter().map(|&b| b as char).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_are_split_trimmed_and_deduplicated() {
        assert_eq!(
            split_list(" Blue hair; Smug ;blue HAIR;; ", &[';']),
            ["Blue hair", "Smug"]
        );
    }

    #[test]
    fn utf16_round_trips_and_stops_at_nul() {
        let bytes = to_utf16le_nul("コメント ñ");
        assert_eq!(from_utf16le(&bytes), "コメント ñ");
        assert_eq!(from_utf16le(&[b'a', 0, 0, 0, b'b', 0]), "a");
    }

    #[test]
    fn bytes_fall_back_to_latin1() {
        assert_eq!(from_bytes("日本\0\0".as_bytes()), "日本");
        assert_eq!(from_bytes(&[b'C', 0xE9, 0]), "Cé");
    }
}
