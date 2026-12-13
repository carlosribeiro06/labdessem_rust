//! Variable naming functions for model construction and result extraction.

use labdessem_core::system::OperationalLimitVariable;

use crate::row_layout::BoundSide;

/// Format period number for display (1-indexed).
#[inline]
pub fn display_period(period: usize) -> usize {
    period + 1
}

// =============================================================================
// Thermal variable names
// =============================================================================

pub fn thermal_generation_name(plant_name: &str, unit_name: &str, period: usize) -> String {
    format!(
        "thermal_generation[p={},u={},t={}]",
        plant_name,
        unit_name,
        display_period(period)
    )
}

pub fn thermal_commitment_name(plant_name: &str, unit_name: &str, period: usize) -> String {
    format!(
        "thermal_on[p={},u={},t={}]",
        plant_name,
        unit_name,
        display_period(period)
    )
}

pub fn thermal_startup_name(plant_name: &str, unit_name: &str, period: usize) -> String {
    format!(
        "thermal_startup[p={},u={},t={}]",
        plant_name,
        unit_name,
        display_period(period)
    )
}

pub fn thermal_shutdown_name(plant_name: &str, unit_name: &str, period: usize) -> String {
    format!(
        "thermal_shutdown[p={},u={},t={}]",
        plant_name,
        unit_name,
        display_period(period)
    )
}

// =============================================================================
// Hydro variable names
// =============================================================================

pub fn hydro_generation_name(
    plant_name: &str,
    group_name: &str,
    unit_name: &str,
    period: usize,
) -> String {
    format!(
        "hydro_generation[p={},g={},u={},t={}]",
        plant_name,
        group_name,
        unit_name,
        display_period(period)
    )
}

pub fn hydro_turbining_name(
    plant_name: &str,
    group_name: &str,
    unit_name: &str,
    period: usize,
) -> String {
    format!(
        "hydro_turbining[p={},g={},u={},t={}]",
        plant_name,
        group_name,
        unit_name,
        display_period(period)
    )
}

pub fn hydro_commitment_name(
    plant_name: &str,
    group_name: &str,
    unit_name: &str,
    period: usize,
) -> String {
    format!(
        "hydro_on[p={},g={},u={},t={}]",
        plant_name,
        group_name,
        unit_name,
        display_period(period)
    )
}

pub fn hydro_spillage_name(plant_name: &str, period: usize) -> String {
    format!(
        "hydro_spillage[p={},t={}]",
        plant_name,
        display_period(period)
    )
}

pub fn hydro_diversion_name(plant_name: &str, period: usize) -> String {
    format!(
        "hydro_diversion[p={},t={}]",
        plant_name,
        display_period(period)
    )
}

pub fn hydro_volume_name(plant_name: &str, period: usize) -> String {
    format!("hydro_volume[p={plant_name},t={period}]")
}

// =============================================================================
// Pumping variable names
// =============================================================================

pub fn pumping_name(plant_name: &str, period: usize) -> String {
    format!("pumping[p={},t={}]", plant_name, display_period(period))
}

pub fn pumping_consumption_name(plant_name: &str, period: usize) -> String {
    format!(
        "pumping_consumption[p={},t={}]",
        plant_name,
        display_period(period)
    )
}

// =============================================================================
// Renewable variable names
// =============================================================================

pub fn renewable_generation_name(plant_name: &str, period: usize) -> String {
    format!(
        "renewable_generation[p={},t={}]",
        plant_name,
        display_period(period)
    )
}

// =============================================================================
// Constraint names (for dual extraction)
// =============================================================================

pub fn demand_balance_constraint_name(submarket_name: &str, period: usize) -> String {
    format!(
        "demand_balance[submarket={},t={}]",
        submarket_name,
        display_period(period)
    )
}

pub fn hydro_balance_constraint_name(plant_name: &str, period: usize) -> String {
    format!(
        "hydro_balance[p={},t={}]",
        plant_name,
        display_period(period)
    )
}

pub fn max_swallowing_constraint_name(plant_name: &str, period: usize) -> String {
    format!("engmax[p={},t={}]", plant_name, display_period(period))
}

// =============================================================================
// Flow cut constraint names (for CMB dual extraction)
// =============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlowCutDirection {
    Upper,
    Lower,
}

pub fn flow_cut_upper_name(branch_name: &str, period: usize) -> String {
    format!("flow_cut_upper[branch={branch_name},t={period}]")
}

pub fn flow_cut_lower_name(branch_name: &str, period: usize) -> String {
    format!("flow_cut_lower[branch={branch_name},t={period}]")
}

pub fn flow_cut_name(branch_name: &str, period: usize, direction: FlowCutDirection) -> String {
    match direction {
        FlowCutDirection::Upper => flow_cut_upper_name(branch_name, period),
        FlowCutDirection::Lower => flow_cut_lower_name(branch_name, period),
    }
}

// =============================================================================
// Operational limit names
// =============================================================================

pub fn operational_limit_variable_label(variable: OperationalLimitVariable) -> &'static str {
    match variable {
        OperationalLimitVariable::Generation => "GER",
        OperationalLimitVariable::Spillage => "VERT",
        OperationalLimitVariable::Volume => "VOL",
        OperationalLimitVariable::Defluence => "DEFLU",
        OperationalLimitVariable::Turbining => "TURB",
        OperationalLimitVariable::Diversion => "QDES",
        OperationalLimitVariable::Pumping => "QBOM",
    }
}

/// Name of the slack of the operational limit row on `side` of `variable` of `plant_name` in
/// `period` (0-based): the row name with `operational_limit_slack` in place of `operational_limit`.
pub fn operational_limit_slack_name(
    plant_name: &str,
    variable: OperationalLimitVariable,
    period: usize,
    side: BoundSide,
) -> String {
    let side = match side {
        BoundSide::Lower => "lower",
        BoundSide::Upper => "upper",
    };
    format!(
        "operational_limit_slack_{side}[p={plant_name},var={},t={}]",
        operational_limit_variable_label(variable),
        display_period(period)
    )
}

#[cfg(test)]
mod tests {
    use super::{
        FlowCutDirection, flow_cut_lower_name, flow_cut_name, flow_cut_upper_name,
        operational_limit_slack_name,
    };
    use crate::row_layout::BoundSide;
    use labdessem_core::system::OperationalLimitVariable;

    #[test]
    fn test_flow_cut_upper_name() {
        assert_eq!(
            flow_cut_upper_name("L001", 1),
            "flow_cut_upper[branch=L001,t=1]"
        );
        assert_eq!(
            flow_cut_upper_name("L001", 24),
            "flow_cut_upper[branch=L001,t=24]"
        );
    }

    #[test]
    fn test_flow_cut_lower_name() {
        assert_eq!(
            flow_cut_lower_name("L001", 1),
            "flow_cut_lower[branch=L001,t=1]"
        );
    }

    #[test]
    fn test_flow_cut_name_delegates_correctly() {
        assert_eq!(
            flow_cut_name("L001", 5, FlowCutDirection::Upper),
            flow_cut_upper_name("L001", 5)
        );
        assert_eq!(
            flow_cut_name("L001", 5, FlowCutDirection::Lower),
            flow_cut_lower_name("L001", 5)
        );
    }

    #[test]
    fn operational_limit_slack_name_matches_row_suffix() {
        let generation = OperationalLimitVariable::Generation;
        assert_eq!(
            operational_limit_slack_name("TERM-1", generation, 0, BoundSide::Lower),
            "operational_limit_slack_lower[p=TERM-1,var=GER,t=1]"
        );
        assert_eq!(
            operational_limit_slack_name("TERM-1", generation, 0, BoundSide::Upper),
            "operational_limit_slack_upper[p=TERM-1,var=GER,t=1]"
        );
        assert_eq!(
            operational_limit_slack_name(
                "HYDRO-2",
                OperationalLimitVariable::Volume,
                3,
                BoundSide::Upper
            ),
            "operational_limit_slack_upper[p=HYDRO-2,var=VOL,t=4]"
        );
    }
}
