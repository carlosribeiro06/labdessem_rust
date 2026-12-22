//! Generic linear algebra utilities.

pub mod invert;
pub mod matrix;
pub mod multiply;
#[cfg(test)]
pub(crate) mod reference;
pub mod solve;
pub mod utils;

pub use invert::invert_matrix;
pub use matrix::Matrix;
pub use multiply::multiply_matrices;
pub use solve::solve_linear_system;
pub use utils::{dot, round_to_digits};
