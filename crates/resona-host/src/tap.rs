//! Audio-thread tap for "Hear yourself" and live monitoring: copies each block's input (before)
//! and output (after) into a lock-free ring, only while someone is listening. Real-time safe:
//! `rtrb` push never allocates or blocks; if the ring is full the block is dropped.

use resona_engine::BlockProcessor;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub const BLOCK: usize = 480;

pub struct Tapped<P> {
    pub inner: P,
    tx: rtrb::Producer<f32>,
    enabled: Arc<AtomicBool>,
}

impl<P> Tapped<P> {
    /// Returns the wrapper, the consumer of interleaved (before, after) pairs, and the switch.
    pub fn new(inner: P, seconds: f32) -> (Self, rtrb::Consumer<f32>, Arc<AtomicBool>) {
        let (tx, rx) = rtrb::RingBuffer::new((48_000.0 * seconds) as usize * 2);
        let enabled = Arc::new(AtomicBool::new(false));
        (
            Self {
                inner,
                tx,
                enabled: enabled.clone(),
            },
            rx,
            enabled,
        )
    }
}

impl<P: BlockProcessor> BlockProcessor for Tapped<P> {
    fn prepare_thread(&mut self) {
        self.inner.prepare_thread();
    }
    #[inline]
    fn process_block(&mut self, input: &[f32], output: &mut [f32]) {
        self.inner.process_block(input, output);
        if self.enabled.load(Ordering::Relaxed) && self.tx.slots() >= input.len() * 2 {
            if let Ok(mut chunk) = self.tx.write_chunk_uninit(input.len() * 2) {
                let (a, b) = chunk.as_mut_slices();
                for (i, slot) in a.iter_mut().chain(b.iter_mut()).enumerate() {
                    let k = i / 2;
                    let v = if i % 2 == 0 {
                        input[k]
                    } else {
                        output.get(k).copied().unwrap_or(0.0)
                    };
                    slot.write(v);
                }
                // SAFETY: every slot of the chunk was initialised above.
                unsafe { chunk.commit_all() };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Gain;
    impl BlockProcessor for Gain {
        fn process_block(&mut self, i: &[f32], o: &mut [f32]) {
            for (o, i) in o.iter_mut().zip(i) {
                *o = i * 2.0;
            }
        }
    }

    #[test]
    fn taps_pairs_only_when_enabled() {
        let (mut t, mut rx, on) = Tapped::new(Gain, 0.05);
        let inp = [0.25f32; BLOCK];
        let mut out = [0.0f32; BLOCK];
        t.process_block(&inp, &mut out);
        assert_eq!(rx.slots(), 0);
        on.store(true, Ordering::Relaxed);
        t.process_block(&inp, &mut out);
        assert_eq!(rx.slots(), BLOCK * 2);
        assert_eq!(rx.pop().unwrap(), 0.25);
        assert_eq!(rx.pop().unwrap(), 0.5);
        // Fill past capacity: blocks are dropped, never blocking.
        for _ in 0..20 {
            t.process_block(&inp, &mut out);
        }
        assert!(rx.slots() <= 48_000 * 2 / 20);
    }
}
