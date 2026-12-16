
use biquad::{Biquad, BiquadTypes};


#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BandEqGains {
    pub low: f32,
    pub mid: f32,
    pub high: f32,
}



pub struct BandEq {
    sample_rate: f32,
    low_shelf: Biquad,
    high_shelf: Biquad,
    mid_shelf: Biquad,
}


impl BandEq {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate,
            low_shelf: Biquad::new(sample_rate, 0.0, BiquadTypes::Low, None),
            mid_shelf: Biquad::new(sample_rate, 0.0, BiquadTypes::Mid, None),
            high_shelf: Biquad::new(sample_rate, 0.0, BiquadTypes::High, None),
        }
    }
    pub fn set_gains(&mut self, gains: BandEqGains) {
        self.low_shelf.set_gain_db(gains.low);
        self.mid_shelf.set_gain_db(gains.mid);
        self.high_shelf.set_gain_db(gains.high);
    }

    pub fn process(&mut self, sample: &mut f32) {
        self.low_shelf.process(sample);
        self.mid_shelf.process(sample);
        self.high_shelf.process(sample);
        *sample = sample.clamp(-1.0, 1.0);
    }
}
