//! Borrowed, 22-byte inline, or heap-owned immutable string (`24` bytes on 64-bit targets).

use alloc::boxed::Box;
use alloc::string::String;
use core::cmp::Ordering;
use core::fmt;
use core::hash::{Hash, Hasher};

/// Maximum UTF-8 byte length stored inline inside [`FlexStr`] on 64-bit targets
/// while keeping `size_of::<FlexStr<'_>>() == 24`.
const FLEX_INLINE_CAP: usize = 22;

/// Borrowed, inline (up to 22 UTF-8 bytes), or heap-owned immutable string.
///
/// Equality, ordering, hashing, and `Debug` are strictly defined over
/// [`FlexStr::as_str`] so representation differences are unobservable.
#[derive(Clone)]
pub(crate) enum FlexStr<'a> {
    Borrowed(&'a str),
    Inline { len: u8, buf: [u8; FLEX_INLINE_CAP] },
    Owned(Box<str>),
}

impl<'a> FlexStr<'a> {
    /// Wraps a borrowed slice without copying.
    #[inline]
    pub(crate) const fn from_borrowed(text: &'a str) -> Self {
        Self::Borrowed(text)
    }

    /// Stores `text` inline when `text.len() <= FLEX_INLINE_CAP`, otherwise
    /// shrinks into a `Box<str>` reusing the existing buffer when possible.
    #[inline]
    pub(crate) fn from_string(text: String) -> FlexStr<'static> {
        if let Some(inline) = try_inline(&text) {
            return inline;
        }
        FlexStr::Owned(text.into_boxed_str())
    }

    /// Returns the string slice regardless of backing storage.
    #[inline]
    pub(crate) fn as_str(&self) -> &str {
        match self {
            Self::Borrowed(s) => s,
            Self::Inline { len, buf } => buf
                .get(..usize::from(*len))
                .and_then(|bytes| core::str::from_utf8(bytes).ok())
                .unwrap_or_default(),
            Self::Owned(s) => s,
        }
    }

    /// Detaches any borrowed slice into a `'static` representation, storing
    /// strings up to [`FLEX_INLINE_CAP`] bytes inline with zero heap allocation.
    #[inline]
    pub(crate) fn into_static(self) -> FlexStr<'static> {
        match self {
            Self::Borrowed(s) => try_inline(s).unwrap_or_else(|| FlexStr::Owned(Box::from(s))),
            Self::Inline { len, buf } => FlexStr::Inline { len, buf },
            Self::Owned(s) => FlexStr::Owned(s),
        }
    }
}

#[inline]
fn try_inline(text: &str) -> Option<FlexStr<'static>> {
    let bytes = text.as_bytes();
    let mut buf = [0_u8; FLEX_INLINE_CAP];
    let dst = buf.get_mut(..bytes.len())?;
    dst.copy_from_slice(bytes);
    let len = u8::try_from(bytes.len()).unwrap_or_default();
    Some(FlexStr::Inline { len, buf })
}

impl PartialEq for FlexStr<'_> {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.as_str() == other.as_str()
    }
}

impl Eq for FlexStr<'_> {}

impl PartialOrd for FlexStr<'_> {
    #[inline]
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for FlexStr<'_> {
    #[inline]
    fn cmp(&self, other: &Self) -> Ordering {
        self.as_str().cmp(other.as_str())
    }
}

impl Hash for FlexStr<'_> {
    #[inline]
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.as_str().hash(state);
    }
}

impl fmt::Debug for FlexStr<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_str(), f)
    }
}

#[cfg(test)]
pub(super) mod tests {
    #[cfg(target_arch = "wasm32")]
    use wasm_bindgen_test::wasm_bindgen_test as test;

    use alloc::boxed::Box;
    use alloc::format;
    use alloc::string::String;
    use core::cmp::Ordering;
    use core::hash::{Hash, Hasher};

    use super::{FLEX_INLINE_CAP, FlexStr};

    #[derive(Default)]
    struct TestHasher(u64);

    impl Hasher for TestHasher {
        fn finish(&self) -> u64 {
            self.0
        }

        fn write(&mut self, bytes: &[u8]) {
            for &b in bytes {
                self.0 = (self.0 ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3);
            }
        }
    }

    pub(in crate::value) fn test_hash<T: Hash>(value: &T) -> u64 {
        let mut h = TestHasher(0xcbf2_9ce4_8422_2325);
        value.hash(&mut h);
        h.finish()
    }

    fn hash_of(s: &FlexStr<'_>) -> u64 {
        test_hash(s)
    }

    #[test]
    #[cfg(target_pointer_width = "64")]
    fn flex_str_is_24_bytes() {
        assert_eq!(size_of::<FlexStr<'static>>(), 24, "FlexStr size");
    }

    #[test]
    fn inline_and_owned_boundaries() {
        let empty = FlexStr::from_string(String::new());
        assert!(matches!(empty, FlexStr::Inline { len: 0, .. }));
        assert_eq!(empty.as_str(), "");

        let exact = "a".repeat(FLEX_INLINE_CAP);
        let inline = FlexStr::from_string(exact.clone());
        assert!(matches!(inline, FlexStr::Inline { len: 22, .. }));
        assert_eq!(inline.as_str(), exact);

        let over = "b".repeat(FLEX_INLINE_CAP + 1);
        let owned = FlexStr::from_string(over.clone());
        assert!(matches!(owned, FlexStr::Owned(_)));
        assert_eq!(owned.as_str(), over);

        let borrowed_exact = FlexStr::from_borrowed(&exact).into_static();
        assert!(matches!(borrowed_exact, FlexStr::Inline { len: 22, .. }));
        assert_eq!(borrowed_exact.as_str(), exact);

        let borrowed_over = FlexStr::from_borrowed(&over).into_static();
        assert!(matches!(borrowed_over, FlexStr::Owned(_)));
        assert_eq!(borrowed_over.as_str(), over);

        // Existing Inline and Owned remain intact under into_static.
        assert_eq!(inline.clone().into_static().as_str(), exact);
        assert_eq!(owned.clone().into_static().as_str(), over);

        // Multi-byte UTF-8 boundary (11 * 2 = 22 bytes fits inline; 24 bytes spills).
        let utf8_22 = "é".repeat(11);
        assert_eq!(utf8_22.len(), 22);
        let u_in = FlexStr::from_string(utf8_22.clone());
        assert!(matches!(u_in, FlexStr::Inline { len: 22, .. }));
        assert_eq!(u_in.as_str(), utf8_22);
        let utf8_24 = "é".repeat(12);
        assert_eq!(utf8_24.len(), 24);
        assert!(matches!(FlexStr::from_string(utf8_24), FlexStr::Owned(_)));
    }

    #[test]
    fn traits_ignore_representation() {
        let b = FlexStr::from_borrowed("metabolite");
        let i = FlexStr::from_string(String::from("metabolite"));
        let o = FlexStr::Owned(Box::from("metabolite"));
        assert_eq!(b, i);
        assert_eq!(i, o);
        assert_eq!(b.cmp(&o), Ordering::Equal);
        assert_eq!(hash_of(&b), hash_of(&i));
        assert_eq!(hash_of(&i), hash_of(&o));
        assert_eq!(format!("{b:?}"), "\"metabolite\"");
        assert_eq!(format!("{i:?}"), "\"metabolite\"");
        assert_eq!(format!("{o:?}"), "\"metabolite\"");
        let alpha = FlexStr::from_borrowed("alpha");
        let beta = FlexStr::from_string(String::from("beta"));
        assert!(alpha < beta);
        assert_ne!(alpha, beta);
        assert_ne!(hash_of(&alpha), hash_of(&beta));
    }
}
