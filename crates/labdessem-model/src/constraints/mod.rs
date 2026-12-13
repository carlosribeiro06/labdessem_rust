//! Model constraints organized by domain.
//!
//! Constraints are split into submodules by type:
//! - [`thermal`] - Thermal unit commitment, ramps, min up/down times
//! - [`hydro`] - Hydraulic balance, FPHA, turbining limits
//! - [`demand`] - Demand balance and interchange limits
//! - [`limits`] - Operational limits and future cost cuts

mod constraint_set;
mod demand;
mod hydro;
mod limits;
mod thermal;
mod types;

use crate::layout::{VarFamily, VarRef};
use crate::row_layout::RowRef;

pub use constraint_set::ConstraintSet;
pub use demand::{build_demand_balance_constraints, build_interchange_limit_constraints};
pub use hydro::{
    build_hydro_balance_constraints, build_hydro_commitment_channeling_constraints,
    build_hydro_fpha_constraints, build_hydro_generation_turbining_coupling_constraints,
    build_hydro_productivity_constraints, build_hydro_spillage_nonnegativity_constraints,
    build_hydro_turbining_limit_constraints, build_max_swallowing_constraints,
};
pub use limits::{build_future_cost_constraints, build_operational_limit_constraints};
pub use thermal::{build_thermal_min_up_down_constraints, build_thermal_ramp_constraints};
pub use types::{ConstraintSense, LinearConstraint, LinearTerm};

pub(crate) fn term(var: VarRef, coefficient: f64) -> LinearTerm {
    LinearTerm { var, coefficient }
}

fn uc_family(family: labdessem_uc::UcVarFamily) -> VarFamily {
    match family {
        labdessem_uc::UcVarFamily::ThermalGeneration => VarFamily::ThermalGeneration,
        labdessem_uc::UcVarFamily::ThermalCommitment => VarFamily::ThermalCommitment,
        labdessem_uc::UcVarFamily::ThermalStartup => VarFamily::ThermalStartup,
        labdessem_uc::UcVarFamily::ThermalShutdown => VarFamily::ThermalShutdown,
        labdessem_uc::UcVarFamily::HydroGeneration => VarFamily::HydroGeneration,
        labdessem_uc::UcVarFamily::HydroCommitment => VarFamily::HydroCommitment,
    }
}

pub(crate) fn uc_constraint_to_linear(uc: labdessem_uc::UcConstraint) -> LinearConstraint {
    let sense = match uc.sense {
        labdessem_uc::ConstraintSense::LessOrEqual => ConstraintSense::LessOrEqual,
        labdessem_uc::ConstraintSense::GreaterOrEqual => ConstraintSense::GreaterOrEqual,
        labdessem_uc::ConstraintSense::Equal => ConstraintSense::Equal,
    };
    LinearConstraint {
        row: RowRef::Uc(uc.row),
        name: uc.name,
        terms: uc
            .terms
            .into_iter()
            .map(|t| LinearTerm {
                var: VarRef::new(uc_family(t.var.family), t.var.idx()),
                coefficient: t.coefficient,
            })
            .collect(),
        sense,
        rhs: uc.rhs,
    }
}

pub(crate) fn display_period(period: usize) -> usize {
    period + 1
}
