//! Fixed-capacity delay line with a variable (integer) delay.

#[derive(Clone, Debug)]
pub struct DelayLine {
    buf: Vec<f32>,
    pos: usize,
    delay: usize,
}

impl DelayLine {
    pub fn new(max_delay: usize, delay: usize) -> Self {
        Self {
            buf: vec![0.0; max_delay + 1],
            pos: 0,
            delay: delay.min(max_delay),
        }
    }
    pub fn delay(&self) -> usize {
        self.delay
    }
    pub fn set_delay(&mut self, d: usize) {
        self.delay = d.min(self.buf.len() - 1);
    }
    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        let len = self.buf.len();
        self.buf[self.pos] = x;
        let y = self.buf[(self.pos + len - self.delay) % len];
        self.pos = (self.pos + 1) % len;
        y
    }
    /// Delay `src` into `dst`.
    pub fn process(&mut self, src: &[f32], dst: &mut [f32]) {
        for (d, &s) in dst.iter_mut().zip(src) {
            *d = self.tick(s);
        }
    }
    pub fn clear(&mut self) {
        self.buf.iter_mut().for_each(|v| *v = 0.0);
    }
}
