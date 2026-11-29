//! One LZ4 block made of blocks compressed apart, so a rectangle can be compressed in bands on
//! several threads and still go out as the single block the host and page expect.
//!
//! An LZ4 block is a run of sequences (literals, then a match) and always ends with a sequence
//! of literals only. A part's matches never reach back before its own start, so parts stay
//! valid back to back once each seam is rewritten: the literals ending one part join the
//! literals starting the next under one token.

use std::ops::Range;

/// Where a block's first and last sequences are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Seams {
    /// The first sequence's literals.
    first_literals: Range<usize>,
    /// The first sequence's match length nibble.
    first_match: u8,
    /// Where the last sequence's token is; 0 when the block is that one sequence.
    last_token: usize,
    /// Where the last sequence's literals start; they run to the end of the block.
    last_literals: usize,
}

impl Seams {
    fn is_literals_only(&self) -> bool {
        self.last_token == 0
    }
}

/// Walks the sequences of `block` (no size prefix); `None` when it is not a whole LZ4 block.
pub(crate) fn seams(block: &[u8]) -> Option<Seams> {
    let mut at = 0;
    let mut first: Option<(Range<usize>, u8)> = None;
    loop {
        let token_at = at;
        let token = *block.get(at)?;
        at += 1;
        let mut literals = usize::from(token >> 4);
        if literals == 15 {
            loop {
                let byte = *block.get(at)?;
                at += 1;
                literals += usize::from(byte);
                if byte != 255 {
                    break;
                }
            }
        }
        let literals_at = at;
        at = at.checked_add(literals)?;
        if at > block.len() {
            return None;
        }
        let (first_literals, first_match) =
            first.get_or_insert((literals_at..at, token & 15)).clone();
        if at == block.len() {
            return Some(Seams {
                first_literals,
                first_match,
                last_token: token_at,
                last_literals: literals_at,
            });
        }
        // The match offset, then any more of its length.
        at += 2;
        if token & 15 == 15 {
            loop {
                let byte = *block.get(at)?;
                at += 1;
                if byte != 255 {
                    break;
                }
            }
        }
        // A block never ends on a match.
        if at >= block.len() {
            return None;
        }
    }
}

/// Appends one block (no size prefix) that unpacks to the parts' bytes one after another.
pub(crate) fn join(parts: &[(&[u8], &Seams)], out: &mut Vec<u8>) {
    let mut carried: Vec<&[u8]> = Vec::new();
    for (block, seams) in parts {
        if seams.is_literals_only() {
            carried.push(&block[seams.first_literals.clone()]);
            continue;
        }
        let head = &block[seams.first_literals.clone()];
        let literals = carried.iter().map(|part| part.len()).sum::<usize>() + head.len();
        put_token(out, literals, seams.first_match);
        for part in carried.drain(..) {
            out.extend_from_slice(part);
        }
        out.extend_from_slice(head);
        // From the first match's offset to just before the last sequence, unchanged.
        out.extend_from_slice(&block[seams.first_literals.end..seams.last_token]);
        carried.push(&block[seams.last_literals..]);
    }
    put_token(out, carried.iter().map(|part| part.len()).sum(), 0);
    for part in carried {
        out.extend_from_slice(part);
    }
}

fn put_token(out: &mut Vec<u8>, literals: usize, match_nibble: u8) {
    out.push(((literals.min(15) as u8) << 4) | match_nibble);
    if literals >= 15 {
        let mut rest = literals - 15;
        while rest >= 255 {
            out.push(255);
            rest -= 255;
        }
        out.push(rest as u8);
    }
}

#[cfg(test)]
mod tests {
    use lz4_flex::block::{compress, decompress};

    use super::*;

    /// A small xorshift, so the tests need no extra crate.
    struct Noise(u64);

    impl Noise {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }

        fn below(&mut self, limit: usize) -> usize {
            (self.next() % limit as u64) as usize
        }
    }

    /// Bytes from pure noise to long runs, with UI-like repeated rows in between.
    fn data(noise: &mut Noise, len: usize) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(len);
        while bytes.len() < len {
            let run = 1 + noise.below(600);
            match noise.below(4) {
                0 => bytes.extend((0..run).map(|_| noise.next() as u8)),
                1 => bytes.extend(std::iter::repeat_n(noise.next() as u8, run)),
                2 if bytes.len() > 64 => {
                    let from = noise.below(bytes.len() - 32);
                    let take = run.min(bytes.len() - from);
                    bytes.extend_from_within(from..from + take);
                }
                _ => bytes.extend([255, 255, 255, 255].repeat(run)),
            }
        }
        bytes.truncate(len);
        bytes
    }

    fn joined(pieces: &[&[u8]]) -> Vec<u8> {
        let blocks: Vec<Vec<u8>> = pieces.iter().map(|piece| compress(piece)).collect();
        let seams: Vec<Seams> = blocks.iter().map(|block| seams(block).unwrap()).collect();
        let parts: Vec<(&[u8], &Seams)> = blocks
            .iter()
            .zip(&seams)
            .map(|(block, seams)| (block.as_slice(), seams))
            .collect();
        let mut out = Vec::new();
        join(&parts, &mut out);
        out
    }

    fn check(pieces: &[&[u8]]) {
        let whole: Vec<u8> = pieces.concat();
        let block = joined(pieces);
        assert_eq!(decompress(&block, whole.len()).unwrap(), whole);
        assert!(seams(&block).is_some());
    }

    #[test]
    fn finds_the_first_and_last_sequences() {
        let block = compress(&[7u8; 400]);
        let found = seams(&block).unwrap();
        assert!(!found.is_literals_only());
        assert_eq!(found.first_literals.len(), 1);
        assert!(found.last_literals <= block.len());

        let noise: Vec<u8> = (0..40u8).map(|byte| byte.wrapping_mul(97)).collect();
        let found = seams(&compress(&noise)).unwrap();
        assert!(found.is_literals_only());
        assert_eq!(found.first_literals.len(), 40);
    }

    #[test]
    fn refuses_what_is_not_a_whole_block() {
        assert_eq!(seams(&[]), None);
        let block = compress(&[3u8; 1000]);
        // Cut inside the last literals, and right after a match.
        assert_eq!(seams(&block[..block.len() - 1]), None);
        let first = seams(&block).unwrap();
        assert_eq!(seams(&block[..first.last_token]), None);
        // Literals claiming more than there is.
        assert_eq!(seams(&[0xF0, 255]), None);
        assert_eq!(seams(&[0x50, 1, 2]), None);
    }

    #[test]
    fn joins_parts_that_unpack_to_the_whole() {
        let mut noise = Noise(0x9E37_79B9_7F4A_7C15);
        for round in 0..300 {
            let len = 1 + noise.below(if round % 3 == 0 { 300_000 } else { 20_000 });
            let whole = data(&mut noise, len);
            let mut cuts: Vec<usize> = (0..noise.below(8)).map(|_| noise.below(len)).collect();
            cuts.extend([0, len]);
            cuts.sort_unstable();
            cuts.dedup();
            let pieces: Vec<&[u8]> = cuts.windows(2).map(|cut| &whole[cut[0]..cut[1]]).collect();
            check(&pieces);
        }
    }

    #[test]
    fn joins_literal_only_parts_in_any_order() {
        let noise_part: Vec<u8> = (0..300u32)
            .map(|index| (index * 7919 % 251) as u8)
            .collect();
        let runs = vec![0u8; 5000];
        let tiny = [1u8, 2, 3];
        for pieces in [
            vec![&noise_part[..], &runs[..]],
            vec![&runs[..], &noise_part[..]],
            vec![&noise_part[..], &noise_part[..], &noise_part[..]],
            vec![&runs[..], &tiny[..], &tiny[..], &runs[..]],
            vec![&tiny[..]],
            vec![&runs[..]],
        ] {
            check(&pieces);
        }
    }

    #[test]
    fn writes_literal_lengths_across_the_15_and_255_boundaries() {
        let mut noise = Noise(42);
        let runs = vec![9u8; 2000];
        for literals in [1, 13, 14, 15, 16, 268, 269, 270, 271, 524, 525, 526, 600] {
            let head: Vec<u8> = (0..literals).map(|_| noise.next() as u8 | 1).collect();
            check(&[&runs, &head, &runs]);
            check(&[&head, &head, &runs]);
        }
    }

    #[test]
    fn the_page_and_host_decoder_reads_a_joined_rectangle() {
        let mut noise = Noise(7);
        let pixels = data(&mut noise, 64 * 48 * 4);
        let (top, bottom) = pixels.split_at(64 * 20 * 4);
        let mut block = ((pixels.len()) as u32).to_le_bytes().to_vec();
        block.extend(joined(&[top, bottom]));
        assert_eq!(
            cm_desktop_wire::unpack_rect(&block, 64, 48).unwrap(),
            pixels
        );
    }
}
