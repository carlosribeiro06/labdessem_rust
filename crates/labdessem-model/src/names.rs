//! Variable naming functions for model construction and result extraction.

use labdessem_core::system::OperationalLimitVariable;
use labdessem_uc::UcRowKind;

use crate::row_layout::BoundSide;

/// Format period number for display (1-indexed).
#[inline]
pub fn display_period(period: usize) -> usize {
    period + 1
}

fn side_label(side: BoundSide) -> &'static str {
    match side {
        BoundSide::Lower => "lower",
        BoundSide::Upper => "upper",
    }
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
// Future cost, interchange and network slack variable names
// =============================================================================

pub fn future_cost_name() -> String {
    "future_cost".to_string()
}

pub fn interchange_name(from_name: &str, to_name: &str, period: usize) -> String {
    format!(
        "interchange[from={from_name},to={to_name},t={}]",
        display_period(period)
    )
}

pub fn network_flow_slack_name(branch_name: &str, period: usize, side: BoundSide) -> String {
    format!(
        "flow_slack_{}[branch={branch_name},t={}]",
        side_label(side),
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

pub fn interchange_limit_constraint_name(from_name: &str, to_name: &str, period: usize) -> String {
    format!(
        "interchange_limit[from={from_name},to={to_name},t={}]",
        display_period(period)
    )
}

pub fn hydro_turbining_limit_constraint_name(
    plant_name: &str,
    group_name: &str,
    unit_name: &str,
    period: usize,
    side: BoundSide,
) -> String {
    format!(
        "hydro_turbining_{}[p={plant_name},g={group_name},u={unit_name},t={}]",
        side_label(side),
        display_period(period)
    )
}

pub fn hydro_spillage_nonnegative_constraint_name(plant_name: &str, period: usize) -> String {
    format!(
        "hydro_spillage_nonnegative[p={plant_name},t={}]",
        display_period(period)
    )
}

pub fn hydro_fpha_constraint_name(plant_name: &str, segment: usize, period: usize) -> String {
    format!(
        "hydro_fpha[p={plant_name},seg={segment},t={}]",
        display_period(period)
    )
}

pub fn hydro_generation_turbining_coupling_constraint_name(
    plant_name: &str,
    group_name: &str,
    unit_name: &str,
    period: usize,
) -> String {
    format!(
        "hydro_generation_turbining_coupling[p={plant_name},g={group_name},u={unit_name},t={}]",
        display_period(period)
    )
}

pub fn hydro_productivity_constraint_name(plant_name: &str, period: usize) -> String {
    format!(
        "hydro_productivity[p={plant_name},t={}]",
        display_period(period)
    )
}

pub fn future_cost_cut_constraint_name(stage_id: usize, cut_id: u64) -> String {
    format!("future_cost_cut[stage={stage_id},cut={cut_id}]")
}

pub fn network_flow_cuts_marker_name() -> String {
    "__network_flow_cuts_marker__".to_string()
}

pub fn unit_commitment_marker_name() -> String {
    "unit_commitment".to_string()
}

// =============================================================================
// Unit commitment constraint names
// =============================================================================

pub fn uc_row_label(kind: UcRowKind) -> &'static str {
    match kind {
        UcRowKind::ThermalInitialOnFix => "thermal_initial_on_fix",
        UcRowKind::ThermalInitialOffFix => "thermal_initial_off_fix",
        UcRowKind::ThermalMinUp => "thermal_min_up",
        UcRowKind::ThermalMinDown => "thermal_min_down",
        UcRowKind::ThermalTransition => "thermal_transition",
        UcRowKind::ThermalStartupShutdownExclusive => "thermal_startup_shutdown_exclusive",
        UcRowKind::ThermalRampLower => "thermal_ramp_lower",
        UcRowKind::ThermalRampUpper => "thermal_ramp_upper",
        UcRowKind::HydroChannelingUpper => "channeling_hydro_upper",
        UcRowKind::HydroChannelingLower => "channeling_hydro_lower",
    }
}

/// Name of a thermal UC row; `label` is `uc_row_label` of one of the thermal kinds.
pub fn thermal_unit_constraint_name(
    label: &str,
    plant_name: &str,
    unit_name: &str,
    period: usize,
) -> String {
    format!(
        "{label}[p={plant_name},u={unit_name},t={}]",
        display_period(period)
    )
}

/// Name of a hydro UC row; `label` is `uc_row_label` of one of the hydro kinds.
pub fn hydro_unit_constraint_name(
    label: &str,
    plant_name: &str,
    group_name: &str,
    unit_name: &str,
    period: usize,
) -> String {
    format!(
        "{label}[p={plant_name},g={group_name},u={unit_name},t={}]",
        display_period(period)
    )
}

// =============================================================================
// Flow cut constraint names (for CMB dual extraction)
// =============================================================================

pub fn flow_cut_name(branch_name: &str, period: usize, side: BoundSide) -> String {
    format!(
        "flow_cut_{}[branch={branch_name},t={}]",
        side_label(side),
        display_period(period)
    )
}

// =============================================================================
// Operational limit names
// =============================================================================

/// Short code of an operational limit variable, as it appears in row and slack names.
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

pub fn operational_limit_constraint_name(
    plant_name: &str,
    variable: OperationalLimitVariable,
    period: usize,
    side: BoundSide,
) -> String {
    format!(
        "operational_limit_{}[p={plant_name},var={},t={}]",
        side_label(side),
        operational_limit_variable_label(variable),
        display_period(period)
    )
}

/// Name of the slack of the operational limit row on `side` of `variable` of `plant_name` in
/// `period` (0-based): the row name with `operational_limit_slack` in place of `operational_limit`.
pub fn operational_limit_slack_name(
    plant_name: &str,
    variable: OperationalLimitVariable,
    period: usize,
    side: BoundSide,
) -> String {
    format!(
        "operational_limit_slack_{}[p={plant_name},var={},t={}]",
        side_label(side),
        operational_limit_variable_label(variable),
        display_period(period)
    )
}

#[cfg(test)]
mod tests {
    use super::{flow_cut_name, network_flow_slack_name, operational_limit_slack_name};
    use crate::row_layout::BoundSide;
    use labdessem_core::system::OperationalLimitVariable;

    #[test]
    fn flow_cut_name_shows_the_period_from_one() {
        assert_eq!(
            flow_cut_name("L001", 0, BoundSide::Upper),
            "flow_cut_upper[branch=L001,t=1]"
        );
        assert_eq!(
            flow_cut_name("L001", 23, BoundSide::Lower),
            "flow_cut_lower[branch=L001,t=24]"
        );
    }

    #[test]
    fn network_flow_slack_name_shows_the_period_from_one() {
        assert_eq!(
            network_flow_slack_name("L001", 0, BoundSide::Upper),
            "flow_slack_upper[branch=L001,t=1]"
        );
        assert_eq!(
            network_flow_slack_name("L001", 23, BoundSide::Lower),
            "flow_slack_lower[branch=L001,t=24]"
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
