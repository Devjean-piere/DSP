use schem_protocol::define_protocol;

define_protocol!(GainPackage, "schemas/gain_package.json");

pub use GainPackage::*;
