//! Silero VAD v6.2 (MIT), 16 kHz, 512-sample windows with 64 samples of context, run with tract.
//! The upstream graph's shape-only `If` nodes are frozen out by `models/tools/silero_inline_if.py`.

use crate::{models, Vad};
use tract_onnx::prelude::*;

const WIN: usize = 512;
const CTX: usize = 64;

type Plan = SimplePlan<TypedFact, Box<dyn TypedOp>, Graph<TypedFact, Box<dyn TypedOp>>>;

pub struct SileroVad {
    plan: Plan,
    state: Tensor,
    sr: Tensor,
    input: Tensor,
    pending: [f32; WIN],
    npending: usize,
    context: [f32; CTX],
    pub last_prob: f32,
}

impl SileroVad {
    pub fn new() -> anyhow::Result<Self> {
        let plan = tract_onnx::onnx()
            .model_for_read(&mut std::io::Cursor::new(models::SILERO_FROZEN))?
            .with_input_fact(0, f32::fact([1, WIN + CTX]).into())?
            .with_input_fact(1, f32::fact([2, 1, 128]).into())?
            .with_input_fact(2, i64::fact([0usize; 0]).into())?
            .into_optimized()?
            .into_runnable()?;
        Ok(Self {
            plan,
            state: Tensor::zero::<f32>(&[2, 1, 128])?,
            sr: tensor0(16_000i64),
            input: Tensor::zero::<f32>(&[1, WIN + CTX])?,
            pending: [0.0; WIN],
            npending: 0,
            context: [0.0; CTX],
            last_prob: 0.0,
        })
    }

    fn run(&mut self) -> anyhow::Result<f32> {
        {
            let s = self.input.as_slice_mut::<f32>()?;
            s[..CTX].copy_from_slice(&self.context);
            s[CTX..].copy_from_slice(&self.pending);
        }
        self.context.copy_from_slice(&self.pending[WIN - CTX..]);
        let out = self.plan.run(tvec!(
            self.input.clone().into(),
            self.state.clone().into(),
            self.sr.clone().into()
        ))?;
        let p = *out[0].to_array_view::<f32>()?.iter().next().unwrap_or(&0.0);
        self.state = out[1].clone().into_tensor();
        Ok(p)
    }
}

impl Vad for SileroVad {
    fn push(&mut self, samples: &[f32]) -> Option<f32> {
        let mut result = None;
        for &x in samples {
            self.pending[self.npending] = if x.is_finite() {
                x.clamp(-1.0, 1.0)
            } else {
                0.0
            };
            self.npending += 1;
            if self.npending == WIN {
                self.npending = 0;
                match self.run() {
                    Ok(p) if p.is_finite() => {
                        self.last_prob = p;
                        result = Some(p);
                    }
                    _ => {
                        let _ = self.reset_state();
                    }
                }
            }
        }
        result
    }
    fn reset(&mut self) {
        let _ = self.reset_state();
        self.npending = 0;
        self.context = [0.0; CTX];
        self.last_prob = 0.0;
    }
}

impl SileroVad {
    fn reset_state(&mut self) -> anyhow::Result<()> {
        self.state = Tensor::zero::<f32>(&[2, 1, 128])?;
        Ok(())
    }
}
