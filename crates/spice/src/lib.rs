//! A circuit simulator: reads LTspice and ngspice netlists, says in plain words what is wrong with a circuit, and
//! works out operating points, sweeps, small signals and time.

// Noise and forward current are worked out there and not asked for yet.
#[allow(dead_code)]
mod device;
pub mod expr;
mod matrix;
pub mod meas;
mod netlist;
mod num;
mod sim;
pub mod step;
mod units;

pub use netlist::{Analysis, Circuit, Fault, Files, Scale, Sweep, Used, models_used};
pub use num::C64;
pub use sim::{Plot, ROUGH, Series, doubts, look, run, run_noted};
pub use units::{eng, is_unit, parse_number};
