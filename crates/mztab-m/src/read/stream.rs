//! Push-based streaming TSV reader ([`StreamReader`]).

use alloc::vec::Vec;

use super::event::Event;
use super::typer::{Typer, feed_str_lines, strip_ending};
use crate::model::layout::LineEnding;

/// A push-based reader: feed it chunks of bytes, get events for every
/// complete line.
///
/// It owns only a buffer for the line that straddles two chunks, so memory
/// stays proportional to the longest line. Events borrow from the chunk (or
/// that buffer) and live only for the callback; call `into_owned` on an
/// event to keep it.
///
/// Chunk boundaries never change the events: feeding a document in any
/// split produces the same events as [`parse_bytes`](crate::parse_bytes) sees.
///
/// # Examples
///
/// ```
/// use mztab_m::{Event, StreamReader};
///
/// let mut reader = StreamReader::new();
/// let mut rows = 0;
/// let mut count = |event: Event<'_>| rows += usize::from(matches!(event, Event::Smf(..)));
/// reader.push(b"MTD\tmzTab-version\t2.1.0-M\nSFH\tSMF_ID\nSMF\t1\nSM", &mut count);
/// reader.push(b"F\t2", &mut count);
/// reader.finish(&mut count);
/// assert_eq!(rows, 2);
/// ```
#[derive(Debug, Default)]
pub struct StreamReader {
    typer: Typer,
    pending: Vec<u8>,
}

const MAX_PENDING_CAPACITY: usize = 65_536;

impl StreamReader {
    /// A reader at the start of a document.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Reads `chunk`, calling `on` for the events of every line it completes.
    pub fn push(&mut self, chunk: &[u8], on: &mut dyn FnMut(Event<'_>)) {
        let Some(last_nl) = chunk.iter().rposition(|&b| b == b'\n') else {
            self.pending.extend_from_slice(chunk);
            return;
        };
        let split = last_nl + 1;
        let mut complete = chunk.get(..split).unwrap_or_default();
        let tail = chunk.get(split..).unwrap_or_default();
        if !self.pending.is_empty() {
            let first_nl = complete.iter().position(|&b| b == b'\n').unwrap_or(0);
            let head_end = first_nl + 1;
            self.pending
                .extend_from_slice(complete.get(..head_end).unwrap_or_default());
            let mut line = core::mem::take(&mut self.pending);
            let (text, ending) = strip_ending(&line, true);
            self.typer.line_bytes(text, ending, on);
            line.clear();
            line.shrink_to(MAX_PENDING_CAPACITY);
            self.pending = line;
            complete = complete.get(head_end..).unwrap_or_default();
        }
        if !complete.is_empty() {
            if let Ok(text) = core::str::from_utf8(complete) {
                feed_str_lines(&mut self.typer, text, on);
            } else {
                for piece in complete.split_inclusive(|&b| b == b'\n') {
                    let (text, ending) = strip_ending(piece, true);
                    self.typer.line_bytes(text, ending, on);
                }
            }
        }
        if !tail.is_empty() {
            self.pending.extend_from_slice(tail);
        }
    }

    /// Ends the document, reading a last line that has no line break.
    pub fn finish(mut self, on: &mut dyn FnMut(Event<'_>)) {
        if !self.pending.is_empty() {
            let line = core::mem::take(&mut self.pending);
            self.typer.line_bytes(&line, LineEnding::None, on);
        }
    }
}

#[cfg(test)]
mod tests {
    #[cfg(target_arch = "wasm32")]
    use wasm_bindgen_test::wasm_bindgen_test as test;

    use alloc::vec::Vec;

    use super::{Event, MAX_PENDING_CAPACITY, StreamReader};
    use crate::model::document::MzTab;
    use crate::owned::IntoOwned;
    use crate::read::event::Parsed;

    #[test]
    fn oversized_straddling_line_shrinks_pending_capacity() {
        let mut events = 0_usize;
        let mut on = |_: Event<'_>| events += 1;

        let mut reader = StreamReader::new();
        let mut prefix = b"MTD\ttitle\t".to_vec();
        prefix.resize(MAX_PENDING_CAPACITY + 1024, b'a');
        reader.push(&prefix, &mut on);
        let grown = reader.pending.capacity();
        assert!(grown > MAX_PENDING_CAPACITY);

        reader.push(b"\n", &mut on);
        assert_eq!(reader.pending.capacity(), MAX_PENDING_CAPACITY);

        // Exactly at the limit leaves capacity untouched; below keeps smaller capacity.
        let mut small = StreamReader::new();
        small.push(&[b'x'; 32], &mut on);
        small.push(b"\n", &mut on);
        assert!(small.pending.capacity() < MAX_PENDING_CAPACITY);

        let mut at_limit = StreamReader::new();
        let mut exact = Vec::with_capacity(MAX_PENDING_CAPACITY);
        exact.resize(MAX_PENDING_CAPACITY - 1, b'y');
        at_limit.pending = exact;
        at_limit.push(b"\n", &mut on);
        assert_eq!(at_limit.pending.capacity(), MAX_PENDING_CAPACITY);
        assert_eq!(events, 5);
    }

    #[test]
    fn chunk_fast_path_matches_parse_bytes_for_utf8_splits_and_invalid_chunks() {
        let doc = b"\xEF\xBB\xBFMTD\tmzTab-ID\tID-1\r\nMTD\ttitle\tcaf\xC3\xA9 \xF0\x9F\x98\x80\nMTD\tdescription\tbad\xFFbyte\nMTD\ttitle\ta\r";
        let expected = crate::parse_bytes(doc).into_owned();
        // Split right inside 2-byte `é` and inside 4-byte emoji.
        for split in 1..doc.len() {
            let mut events = Vec::new();
            let mut reader = StreamReader::new();
            let (left, right) = doc.split_at(split);
            reader.push(left, &mut |e| events.push(e.into_owned()));
            reader.push(right, &mut |e| events.push(e.into_owned()));
            reader.finish(&mut |e| events.push(e.into_owned()));
            let actual: Parsed<'static> = events.into_iter().collect();
            assert_eq!(actual, expected, "split at byte {split}");
        }
        let empty = crate::parse("");
        assert_eq!(empty.mztab, MzTab::default());
        assert!(empty.findings.is_empty());
        assert_eq!(
            crate::parse("\n").mztab.layout.lines.len(),
            1,
            "single lf produces one empty line"
        );
    }
}
