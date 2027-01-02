//! Byte-level ASCII predicates and stack integer formatting.

/// Bitmask for TSV structural control bytes: `\t` (9), `\n` (10), `\r` (13).
const TSV_CONTROL_MASK: u64 = (1_u64 << b'\t') + (1_u64 << b'\n') + (1_u64 << b'\r');

/// Returns `true` if `byte` is a TSV cell or line delimiter (`\t`, `\n`, `\r`).
#[inline]
const fn is_tsv_control(byte: u8) -> bool {
    byte < 64 && (TSV_CONTROL_MASK & (1_u64 << byte)) != 0
}

/// Returns the byte offset of the first tab, carriage return, or line feed in `text`.
#[inline]
pub(crate) fn find_control(text: &str) -> Option<usize> {
    text.as_bytes().iter().position(|&b| is_tsv_control(b))
}

/// Returns `true` if a parameter field value requires surrounding double quotes
/// when serialized (`','`, `'['`, `']'`, `'|'`, or leading/trailing ASCII space).
#[inline]
pub(crate) fn needs_param_quotes(text: &str) -> bool {
    let bytes = text.as_bytes();
    if matches!(bytes.first(), Some(&b' ')) || matches!(bytes.last(), Some(&b' ')) {
        return true;
    }
    bytes
        .iter()
        .any(|&b| matches!(b, b',' | b'[' | b']' | b'|'))
}

/// Returns `true` if `byte` must be escaped inside a JSON string literal
/// (RFC 8259 control bytes `0x00..=0x1F`, `'"'`, or `'\\'`).
#[cfg(feature = "json")]
#[inline]
pub(crate) const fn is_json_escape(byte: u8) -> bool {
    byte < 0x20 || byte == b'"' || byte == b'\\'
}

/// Stack-formatted ASCII decimal integer (at most 11 bytes: `"-2147483648"`).
pub(crate) struct StackInt {
    buf: [u8; 11],
    start: u8,
}

impl StackInt {
    /// Returns the formatted decimal string slice.
    #[inline]
    pub(crate) fn as_str(&self) -> &str {
        let tail = self.buf.get(usize::from(self.start)..).unwrap_or_default();
        core::str::from_utf8(tail).unwrap_or_default()
    }
}

/// Formats an unsigned 32-bit integer into a stack buffer without `core::fmt`.
#[inline]
pub(crate) fn fmt_u32(mut n: u32) -> StackInt {
    let mut buf = [0_u8; 11];
    let mut pos = buf.len();
    loop {
        pos -= 1;
        let digit = u8::try_from(n % 10).unwrap_or(0);
        buf.get_mut(pos)
            .into_iter()
            .for_each(|slot| *slot = b'0' + digit);
        n /= 10;
        if n == 0 {
            break;
        }
    }
    StackInt {
        buf,
        start: u8::try_from(pos).unwrap_or(11),
    }
}

/// Formats a signed 32-bit integer into a stack buffer without `core::fmt`.
#[inline]
pub(crate) fn fmt_i32(n: i32) -> StackInt {
    let mut out = fmt_u32(n.unsigned_abs());
    if n < 0 {
        let pos = usize::from(out.start).saturating_sub(1);
        out.buf
            .get_mut(pos)
            .into_iter()
            .for_each(|slot| *slot = b'-');
        out.start = u8::try_from(pos).unwrap_or(0);
    }
    out
}

#[cfg(test)]
mod tests {
    #[cfg(target_arch = "wasm32")]
    use wasm_bindgen_test::wasm_bindgen_test as test;

    use alloc::string::ToString as _;

    use super::{find_control, fmt_i32, fmt_u32, needs_param_quotes};

    #[test]
    fn control_detection_handles_boundaries_and_utf8() {
        assert_eq!(find_control(""), None, "empty");
        assert_eq!(find_control("abc é 😀"), None, "utf8 without controls");
        assert_eq!(
            find_control("\x08\x0b\x0c\x0e\x7f"),
            None,
            "adjacent non-controls"
        );
        assert_eq!(find_control("a\tb"), Some(1), "tab");
        assert_eq!(find_control("a\nb"), Some(1), "lf");
        assert_eq!(find_control("a\rb"), Some(1), "cr");
        assert_eq!(
            find_control("é\t"),
            Some(2),
            "byte offset after 2-byte char"
        );
        // Ensure bytes >= 64 never alias low mask bits via shift wrapping.
        assert_eq!(find_control("@IJM"), None, "64 + control byte values");
    }

    #[test]
    fn param_quote_detection_covers_delimiters_and_edge_spaces() {
        assert!(!needs_param_quotes(""), "empty");
        assert!(!needs_param_quotes("hello world"), "inner space");
        assert!(!needs_param_quotes("MS:1001477"), "curie");
        assert!(needs_param_quotes(" lead"), "leading space");
        assert!(needs_param_quotes("trail "), "trailing space");
        assert!(needs_param_quotes("a,b"), "comma");
        assert!(needs_param_quotes("a[b"), "open bracket");
        assert!(needs_param_quotes("a]b"), "close bracket");
        assert!(needs_param_quotes("a|b"), "pipe");
    }

    #[test]
    fn stack_int_matches_display_across_boundaries() {
        for n in [0_u32, 1, 9, 10, 99, 100, 999, 1000, u32::MAX] {
            assert_eq!(fmt_u32(n).as_str(), n.to_string(), "u32 {n}");
        }
        for n in [i32::MIN, -100, -10, -9, -1, 0, 1, 9, 10, 100, i32::MAX] {
            assert_eq!(fmt_i32(n).as_str(), n.to_string(), "i32 {n}");
        }
    }

    #[cfg(feature = "json")]
    #[test]
    fn json_escape_predicate_matches_rfc8259_boundaries() {
        use super::is_json_escape;
        for byte in 0_u8..=0x1F {
            assert!(is_json_escape(byte), "control 0x{byte:02x}");
        }
        assert!(is_json_escape(b'"'));
        assert!(is_json_escape(b'\\'));
        for byte in [b' ', b'!', b'#', b'[', b']', b'~', 0x80, 0xFF] {
            assert!(!is_json_escape(byte), "unescaped 0x{byte:02x}");
        }
    }
}
