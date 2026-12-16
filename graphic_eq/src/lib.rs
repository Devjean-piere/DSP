use biquad::{Biquad, BiquadTypes};



pub struct GraphicEq {
    sample_rate: f32,
    bands: Vec<(f32, Biquad)>,
}
impl GraphicEq {
    pub fn new(sample_rate: f32, frequencies: &[f32]) -> Self {
        let bands = frequencies
            .iter()
            .map(|&freq| {
                // Erstelle den Filter mit dem Custom-Typ für die jeweilige Frequenz
                let filter = Biquad::new(sample_rate, 0.0, BiquadTypes::Custom(freq), None);

                // Das Tupel muss exakt (f32, Biquad) sein
                (freq, filter)
            })
            .collect();
        Self { sample_rate, bands }
    }
    pub fn set_gains(&mut self, gains: &[f32]) {
        for ((_, filter), &gain_db) in self.bands.iter_mut().zip(gains) {
            filter.set_gain_db(gain_db);
        }
    }
    pub fn process(&mut self, input: &mut f32) {
        for (_, filter) in &mut self.bands {
            filter.process(input);
        }
        *input = input.clamp(-1.0, 1.0);
    }
}
