#[forbid(unsafe_code)]
pub mod constraints;
#[forbid(unsafe_code)]
mod error;
#[allow(unsafe_code)]
pub(crate) mod hull;
#[forbid(unsafe_code)]
pub mod hydro_geometry;
#[forbid(unsafe_code)]
pub mod indexing;
#[forbid(unsafe_code)]
pub mod layout;
#[forbid(unsafe_code)]
pub mod lazy_names;
#[forbid(unsafe_code)]
mod model;
#[forbid(unsafe_code)]
pub mod names;
#[forbid(unsafe_code)]
pub mod objective;
#[forbid(unsafe_code)]
pub mod production;
#[forbid(unsafe_code)]
pub mod row_layout;
#[forbid(unsafe_code)]
pub mod swallowing;
#[forbid(unsafe_code)]
pub mod variables;

pub use error::ModelError;
pub use layout::{ColumnLayout, VarFamily, VarRef};
pub use model::{Model, SolveMode};
pub use row_layout::{BoundSide, RowFamily, RowLayout, RowRef};

#[cfg(test)]
#[forbid(unsafe_code)]
mod tests;
