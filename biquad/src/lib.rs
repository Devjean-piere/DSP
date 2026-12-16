use std::f32::consts::TAU;

pub enum BiquadTypes {
    Low,
    High,
    Mid,
    Custom(f32)
}

pub struct Biquad {
    // Filter coefficients
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    // Delay line states (history buffers)
    x1: f32,
    x2: f32,
    y1: f32,
    y2: f32,
    // Filter parameters
    sample_rate: f32,
    freq: f32,
    gain_db: f32,
    biquad_type: BiquadTypes,
    q: f32,
    // Cached intermediate calculation values
    a: f32,
    beta: f32,
    cos_w: f32,
    alpha: f32,
}

impl Biquad {
    pub fn new(sample_rate: f32, gain_db: f32, biquad_type: BiquadTypes, q_factor: Option<f32>) -> Self {
        let freq = match biquad_type {
            BiquadTypes::Low => 250.0,
            BiquadTypes::High => 4000.0,
            BiquadTypes::Mid => 1000.0,
            BiquadTypes::Custom(freq) => freq
        };


        let mut filter = Self {
            b0: 0.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
            x1: 0.0,
            x2: 0.0,
            y1: 0.0,
            y2: 0.0,
            sample_rate,
            freq,
            gain_db,
            biquad_type,
            q:q_factor.unwrap_or(0.707),
            a: 0.0,
            beta: 0.0,
            cos_w: 0.0,
            alpha: 0.0,
        };

        // Calculate initial coefficients so the filter is ready to use
        filter.recalculate();
        filter
    }

    pub fn set_q_factor(&mut self, q_factor: f32) {
        self.q = q_factor;
        self.recalculate();
    }

    pub fn set_gain_db(&mut self, gain_db: f32) {
        self.gain_db = gain_db;
        self.recalculate();
    }

    pub fn set_freq(&mut self, freq: f32) {
        self.freq = freq;
        if let BiquadTypes::Custom(_) = self.biquad_type {
            self.biquad_type = BiquadTypes::Custom(freq);
        }
        self.recalculate();
    }

    pub fn recalculate(&mut self) {
        let a = 10f32.powf(self.gain_db / 40.0);
        let w = TAU * self.freq / self.sample_rate;
        let cos_w = w.cos();
        let alpha = w.sin() / (2.0 * self.q);
        let beta = 2.0 * a.sqrt() * alpha;

        self.a = a;
        self.beta = beta;
        self.cos_w = cos_w;
        self.alpha = alpha;

        match self.biquad_type {
            BiquadTypes::High => self.update_high_shelf(),
            BiquadTypes::Low => self.update_low_shelf(),
            BiquadTypes::Mid => self.update_peaking(),
            BiquadTypes::Custom(_) => self.update_peaking()
        }
    }

    pub fn update_high_shelf(&mut self) {
        let a = self.a;
        let cos_w = self.cos_w;
        let beta = self.beta;

        // Coefficient calculations
        let a0 = (a + 1.0) - (a - 1.0) * cos_w + beta;
        self.b0 = (a * ((a + 1.0) + (a - 1.0) * cos_w + beta)) / a0;
        self.b1 = (-2.0 * a * ((a - 1.0) + (a + 1.0) * cos_w)) / a0;
        self.b2 = (a * ((a + 1.0) + (a - 1.0) * cos_w - beta)) / a0;
        self.a1 = (2.0 * ((a - 1.0) - (a + 1.0) * cos_w)) / a0;
        self.a2 = ((a + 1.0) - (a - 1.0) * cos_w - beta) / a0;
    }

    pub fn update_low_shelf(&mut self) {
        let a = self.a;
        let cos_w = self.cos_w;
        let beta = self.beta;

        // Coefficient calculations
        let a0 = (a + 1.0) + (a - 1.0) * cos_w + beta;
        self.b0 = (a * ((a + 1.0) - (a - 1.0) * cos_w + beta)) / a0;
        self.b1 = (2.0 * a * ((a - 1.0) - (a + 1.0) * cos_w)) / a0;
        self.b2 = (a * ((a + 1.0) - (a - 1.0) * cos_w - beta)) / a0;
        self.a1 = (-2.0 * ((a - 1.0) + (a + 1.0) * cos_w)) / a0;
        self.a2 = ((a + 1.0) + (a - 1.0) * cos_w - beta) / a0;
    }

    pub fn update_peaking(&mut self) {
        let a = self.a;
        let cos_w = self.cos_w;
        let alpha = self.alpha;

        // Coefficient calculations
        let a0 = 1.0 + alpha / a;
        self.b0 = (1.0 + alpha * a) / a0;
        self.b1 = (-2.0 * cos_w) / a0;
        self.b2 = (1.0 - alpha * a) / a0;
        self.a1 = (-2.0 * cos_w) / a0;
        self.a2 = (1.0 - alpha / a) / a0;
    }

    pub fn process(&mut self, input: &mut f32) {
        let input_in = *input;

        let output = self.b0 * input_in
            + self.b1 * self.x1
            + self.b2 * self.x2
            - self.a1 * self.y1
            - self.a2 * self.y2;

        self.x2 = self.x1;
        self.x1 = input_in;
        self.y2 = self.y1;
        self.y1 = output;

        *input = output;
    }
}
