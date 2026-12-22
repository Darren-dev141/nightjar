//! Shared GF(2^16) Leopard-RS coding for video. Each side owns its shard storage and
//! decides when to send or reconstruct. Keep rate selection, symbol layout and the
//! final partial 64-byte chunk in `reed-solomon-simd` on all CPUs.
//!
//! The cached, reshaped coder follows Punktfunk (punktfunk-core/src/fec/gf16.rs),
//! Copyright (c) 2026 unom - Enrico Bühler, MIT (<https://github.com/punktfunk/punktfunk>).
//! Adapted for shared encoding and decoding on 2026-12-21 by RamazanKara's Rubylight
//! (<https://github.com/RamazanKara/Rubylight>).

use reed_solomon_simd::{
    EncoderResult, Error,
    rate::{DefaultRateEncoder, RateEncoder},
};
use rubylight_protocol::fec_gf16;
use std::fmt;

mod engine;
use engine::{FastGf16DecoderState, FastGf16Engine};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FecError {
    /// Fewer shards or a shorter shard than the code needs.
    BadShards,
    /// More shards are missing than parity shards were received.
    TooFewShards,
}

impl fmt::Display for FecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            FecError::BadShards => "invalid shard set",
            FecError::TooFewShards => "too few shards to recover the data",
        })
    }
}

impl std::error::Error for FecError {}

/// Cached Leopard encoder with runtime CPU dispatch. The caller can disable GFNI
/// independently of the available instruction set.
pub struct Gf16Encoder {
    encoder: DefaultRateEncoder<FastGf16Engine>,
    allow_gfni: bool,
}

impl Gf16Encoder {
    pub fn new(data: usize, parity: usize, bytes: usize, allow_gfni: bool) -> Result<Self, Error> {
        Ok(Self {
            encoder: DefaultRateEncoder::new(
                data,
                parity,
                bytes,
                FastGf16Engine::new(allow_gfni),
                None,
            )?,
            allow_gfni,
        })
    }

    /// Reuse storage for an independent block. A live setting change must also reach
    /// encoders cached on worker threads.
    pub fn reset(
        &mut self,
        data: usize,
        parity: usize,
        bytes: usize,
        allow_gfni: bool,
    ) -> Result<(), Error> {
        // DefaultRateEncoder takes its inner coder before validating the new
        // shard length. Reject bad lengths first so a later valid reset can reuse it.
        if !fec_gf16::shard_bytes_ok(bytes) {
            return Err(Error::InvalidShardSize { shard_bytes: bytes });
        }
        if self.allow_gfni != allow_gfni {
            *self = Self::new(data, parity, bytes, allow_gfni)?;
            Ok(())
        } else {
            self.encoder.reset(data, parity, bytes)
        }
    }

    pub fn add_original_shard(&mut self, shard: &[u8]) -> Result<(), Error> {
        self.encoder.add_original_shard(shard)
    }

    pub fn encode(&mut self) -> Result<EncoderResult<'_>, Error> {
        self.encoder.encode()
    }
}

/// Rebuilds lost data shards, keeping one decoder across blocks and reshaping it for each.
#[derive(Default)]
pub struct Gf16Decoder {
    state: FastGf16DecoderState,
}

impl Gf16Decoder {
    /// Fills the data shards `have` marks missing, from those present and the parity shards in
    /// `recovery` (`(parity index, bytes)`, each index below `parity_count`). Every shard is
    /// `data[0].len()` bytes, an even number. Present shards are left as they are.
    pub fn reconstruct(
        &mut self,
        parity_count: usize,
        data: &mut [&mut [u8]],
        have: &[bool],
        recovery: &[(usize, &[u8])],
    ) -> Result<(), FecError> {
        let len = data.first().map_or(0, |shard| shard.len());
        if data.is_empty()
            || have.len() != data.len()
            || !fec_gf16::shard_bytes_ok(len)
            || data.iter().any(|shard| shard.len() != len)
            || recovery
                .iter()
                .any(|&(j, bytes)| j >= parity_count || bytes.len() != len)
        {
            return Err(FecError::BadShards);
        }
        let missing = have.iter().filter(|present| !**present).count();
        if missing == 0 {
            return Ok(());
        }
        if missing > recovery.len() {
            return Err(FecError::TooFewShards);
        }
        self.state
            .reconstruct_slices(parity_count, data, have, recovery)
    }

    /// Flat-buffer variant of [`Self::reconstruct`] for a completed frame block: operates directly on
    /// contiguous `data` and `parity` slabs with zero per-recovery `Vec` allocations.
    pub fn reconstruct_flat(
        &mut self,
        shard_bytes: usize,
        data: &mut [u8],
        have: &[bool],
        parity: &[u8],
        parity_have: &[bool],
    ) -> Result<(), FecError> {
        let data_shards = have.len();
        let parity_shards = parity_have.len();
        if data_shards == 0
            || !fec_gf16::shard_bytes_ok(shard_bytes)
            || data_shards.checked_mul(shard_bytes) != Some(data.len())
            || parity_shards.checked_mul(shard_bytes) != Some(parity.len())
        {
            return Err(FecError::BadShards);
        }
        let missing = have.iter().filter(|present| !**present).count();
        if missing == 0 {
            return Ok(());
        }
        let parity_present = parity_have.iter().filter(|present| **present).count();
        if missing > parity_present {
            return Err(FecError::TooFewShards);
        }
        self.state
            .reconstruct_flat(shard_bytes, data, have, parity, parity_have)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reed_solomon_simd::ReedSolomonEncoder;

    #[test]
    fn cached_encoder_matches_reference_across_rates_tails_and_setting_changes() {
        let mut encoder = Gf16Encoder::new(1, 1, 2, true).unwrap();
        let mut decoder = Gf16Decoder::default();
        for (data, parity, bytes) in [
            (1, 1, 2),
            (4, 2, 64),
            (8, 2, 66),
            (32, 7, 1368),
            (65, 33, 258),
            (100, 80, 254),
            (512, 103, 384),
            (512, 512, 66),
            (8192, 1, 2),
        ] {
            let input: Vec<_> = (0..data * bytes)
                .map(|i| (i * 13 + (i >> 7) * 31 + (i >> 11)) as u8)
                .collect();
            let mut reference = ReedSolomonEncoder::new(data, parity, bytes).unwrap();
            for shard in input.chunks_exact(bytes) {
                reference.add_original_shard(shard).unwrap();
            }
            let expected = reference.encode().unwrap();
            for allow_gfni in [true, false, false, true] {
                encoder.reset(data, parity, bytes, allow_gfni).unwrap();
                for shard in input.chunks_exact(bytes) {
                    encoder.add_original_shard(shard).unwrap();
                }
                let actual = encoder.encode().unwrap();
                assert!(
                    actual.recovery_iter().eq(expected.recovery_iter()),
                    "shape {data}+{parity}, {bytes} bytes, GFNI allowed {allow_gfni}"
                );
            }
            // Recover from just the last parity shard, including a partial final symbol group.
            let mut have = vec![true; data];
            have[data / 2] = false;
            let mut damaged = input.clone();
            damaged[data / 2 * bytes..(data / 2 + 1) * bytes].fill(0);
            let mut parity_have = vec![false; parity];
            parity_have[parity - 1] = true;
            let recovery: Vec<_> = expected.recovery_iter().flatten().copied().collect();
            decoder
                .reconstruct_flat(bytes, &mut damaged, &have, &recovery, &parity_have)
                .unwrap();
            assert!(damaged == input, "shape {data}+{parity}, {bytes} bytes");
        }
    }

    #[test]
    fn invalid_lengths_are_rejected_before_using_cached_coders() {
        let mut encoder = Gf16Encoder::new(8, 2, 64, true).unwrap();
        for bytes in [0, 1, 65] {
            assert!(matches!(
                encoder.reset(8, 2, bytes, true),
                Err(Error::InvalidShardSize { .. })
            ));
        }
        encoder.reset(8, 2, 64, true).unwrap();
        let mut decoder = Gf16Decoder::default();
        assert_eq!(
            decoder.reconstruct_flat(
                usize::MAX / 2 + 1,
                &mut [],
                &[false, false],
                &[],
                &[true, true]
            ),
            Err(FecError::BadShards)
        );
        assert_eq!(
            decoder.reconstruct_flat(2, &mut [0; 2], &[false], &[1], &[true]),
            Err(FecError::BadShards)
        );
        assert_eq!(
            decoder.reconstruct_flat(2, &mut [0; 2], &[false], &[1; 2], &[false]),
            Err(FecError::TooFewShards)
        );
    }
}
