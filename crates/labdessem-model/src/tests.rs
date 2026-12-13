//! Model construction tests.

// Rationale: Tests use expect() for cleaner failure messages
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::indexing::Indexing;
use labdessem_uc::UcRowKind;
use std::collections::{BTreeMap, BTreeSet};

use crate::lazy_names::{column_name, row_name};
use crate::{
    BoundSide, Model, ModelError, RowFamily, RowLayout, RowRef, SolveMode, VarFamily, VarRef,
    constraints, names, objective,
};
use labdessem_core::{
    entities::{
        HydroFphaSegment, HydroGroup, HydroInitialCondition, HydroPlant, HydroUnit,
        MaxSwallowingBounds, RenewablePlant, Reservoir, ThermalInitialCondition, ThermalPlant,
        ThermalUnit, TurbineType,
    },
    ids::{
        BusId, HydroGroupId, HydroPlantId, HydroUnitId, PumpingPlantId, RenewablePlantId,
        SubmarketId, ThermalPlantId, ThermalUnitId,
    },
    system::{
        Bus, FutureCostCut, OperationalLimit, OperationalLimitTarget, OperationalLimitVariable,
        PumpingPlant, StudyHorizon, Submarket, System,
    },
};

fn var_name(model: &Model, system: &System, var: VarRef) -> String {
    column_name(model, system, var).expect("term variable must be inside its family")
}

fn term_name(model: &Model, system: &System, term: &constraints::LinearTerm) -> String {
    var_name(model, system, term.var)
}

fn row_is(model: &Model, system: &System, row: &constraints::LinearConstraint, name: &str) -> bool {
    row_name(model, system, row.row).as_deref() == Some(name)
}

fn fpha_segments() -> Vec<HydroFphaSegment> {
    vec![HydroFphaSegment {
        segment: 1,
        correction_factor: 1.0,
        rhs: 0.0,
        volume_coefficient: 0.0,
        turbining_coefficient: 2.5,
        lateral_flow_coefficient: 0.0,
    }]
}

fn build_system() -> System {
    System {
        horizon: StudyHorizon {
            periods: 2,
            period_duration_hours: 1.0,
            original_periods: 2,
            original_period_durations_hours: vec![1.0, 1.0],
            internal_to_original_period: vec![1, 2],
            internal_subperiod_index: vec![1, 1],
        },
        thermal_unit_commitment_enabled: true,
        hydro_unit_commitment_enabled: true,
        ton_residual_enabled: false,
        fpha_enabled: true,
        future_cost_enabled: false,
        residual_costs: vec![],
        future_cost_cuts: vec![],
        submarkets: vec![
            Submarket {
                id: SubmarketId(1),
                name: "SE".into(),
                demand_mw: vec![100.0, 105.0],
            },
            Submarket {
                id: SubmarketId(2),
                name: "S".into(),
                demand_mw: vec![60.0, 62.0],
            },
        ],
        interchange_limits: vec![
            labdessem_core::system::InterchangeLimit {
                from_submarket_id: SubmarketId(1),
                to_submarket_id: SubmarketId(2),
                max_flow_mw: 80.0,
                penalty_cost_per_mwh: 2.0,
            },
            labdessem_core::system::InterchangeLimit {
                from_submarket_id: SubmarketId(2),
                to_submarket_id: SubmarketId(1),
                max_flow_mw: 65.0,
                penalty_cost_per_mwh: 3.0,
            },
        ],
        operational_limits: vec![],
        buses: vec![
            Bus {
                id: BusId(1),
                name: "BUS-1".into(),
                submarket_id: SubmarketId(1),
                angle_reference: true,
                demand_mw: vec![40.0, 42.0],
            },
            Bus {
                id: BusId(2),
                name: "BUS-2".into(),
                submarket_id: SubmarketId(2),
                angle_reference: false,
                demand_mw: vec![60.0, 63.0],
            },
        ],
        branches: vec![],
        thermal_plants: vec![ThermalPlant {
            id: ThermalPlantId(1),
            name: "UTE-1".into(),
            submarket_id: SubmarketId(1),
            bus_id: BusId(1),
            units: vec![ThermalUnit {
                id: ThermalUnitId(1),
                name: "GT-1".into(),
                min_generation_mw: 20.0,
                max_generation_mw: 100.0,
                startup_trajectory_mw: vec![20.0, 40.0],
                shutdown_trajectory_mw: vec![40.0, 20.0],
                min_up_time: 1,
                min_down_time: 1,
                startup_cost: 10.0,
                shutdown_cost: 5.0,
                variable_cost_per_mwh: 100.0,
                initial_condition: ThermalInitialCondition {
                    is_on: true,
                    generation_mw: 20.0,
                    time_in_state: 1,
                    time_in_ramp: 1,
                    is_ramping_up: false,
                    is_ramping_down: false,
                },
            }],
        }],
        hydro_plants: vec![HydroPlant {
            id: HydroPlantId(1),
            name: "UHE-1".into(),
            submarket_id: SubmarketId(2),
            bus_id: BusId(2),
            upstream_plant_ids: vec![],
            downstream_plant_id: None,
            diversion_upstream_plant_ids: vec![],
            diversion_plant_id: None,
            fpha_segments: fpha_segments(),
            reservoir: Reservoir {
                min_volume_hm3: 1.0,
                max_volume_hm3: 10.0,
                initial_volume_hm3: 5.0,
            },
            natural_inflow_hm3: vec![1.0, 1.0],
            water_withdrawal_hm3: vec![0.0, 0.0],
            spillage_cost_per_hm3: 0.0,
            turbining_cost_per_hm3: 0.0,
            specific_productivity_mw_per_m3s: 1.0,
            hydraulic_loss_m: None,
            efficiency: None,
            groups: vec![HydroGroup {
                id: HydroGroupId(1),
                name: "CJ-1".into(),
                units: vec![HydroUnit {
                    id: HydroUnitId(1),
                    name: "UG-1".into(),
                    min_generation_mw: 5.0,
                    max_generation_mw: 50.0,
                    max_turbining_hm3: 20.0,
                    effective_head_m: 0.0,
                    initial_condition: HydroInitialCondition {
                        is_on: true,
                        generation_mw: 5.0,
                        time_in_state: 1,
                    },
                }],
            }],
            turbine_type: TurbineType::default(),
            volume_level_table: None,
            tailrace_coefficients: None,
        }],
        pumping_plants: Vec::new(),
        renewable_plants: vec![
            RenewablePlant {
                id: RenewablePlantId(1),
                name: "REN-1".into(),
                submarket_id: SubmarketId(1),
                bus_id: BusId(1),
                available_generation_mw: vec![10.0, 10.0],
            },
            RenewablePlant {
                id: RenewablePlantId(2),
                name: "REN-2".into(),
                submarket_id: SubmarketId(2),
                bus_id: BusId(2),
                available_generation_mw: vec![8.0, 7.0],
            },
        ],
        inflow_history: vec![],
    }
}

fn build_system_with_multiple_upstreams() -> System {
    System {
        horizon: StudyHorizon {
            periods: 1,
            period_duration_hours: 1.0,
            original_periods: 1,
            original_period_durations_hours: vec![1.0],
            internal_to_original_period: vec![1],
            internal_subperiod_index: vec![1],
        },
        thermal_unit_commitment_enabled: true,
        hydro_unit_commitment_enabled: true,
        ton_residual_enabled: false,
        fpha_enabled: true,
        future_cost_enabled: false,
        residual_costs: vec![],
        future_cost_cuts: vec![],
        submarkets: vec![Submarket {
            id: SubmarketId(1),
            name: "SE".into(),
            demand_mw: vec![0.0],
        }],
        interchange_limits: vec![],
        operational_limits: vec![],
        buses: vec![Bus {
            id: BusId(1),
            name: "BUS-1".into(),
            submarket_id: SubmarketId(1),
            angle_reference: true,
            demand_mw: vec![0.0],
        }],
        branches: vec![],
        thermal_plants: vec![],
        hydro_plants: vec![
            HydroPlant {
                id: HydroPlantId(1),
                name: "UHE-A".into(),
                submarket_id: SubmarketId(1),
                bus_id: BusId(1),
                upstream_plant_ids: vec![],
                downstream_plant_id: Some(HydroPlantId(3)),
                diversion_upstream_plant_ids: vec![],
                diversion_plant_id: None,
                fpha_segments: fpha_segments(),
                reservoir: Reservoir {
                    min_volume_hm3: 0.0,
                    max_volume_hm3: 10.0,
                    initial_volume_hm3: 1.0,
                },
                natural_inflow_hm3: vec![0.0],
                water_withdrawal_hm3: vec![0.0],
                spillage_cost_per_hm3: 0.0,
                turbining_cost_per_hm3: 0.0,
                specific_productivity_mw_per_m3s: 1.0,
                hydraulic_loss_m: None,
                efficiency: None,
                groups: vec![HydroGroup {
                    id: HydroGroupId(1),
                    name: "CJ-A".into(),
                    units: vec![HydroUnit {
                        id: HydroUnitId(1),
                        name: "UG-A".into(),
                        min_generation_mw: 1.0,
                        max_generation_mw: 10.0,
                        max_turbining_hm3: 5.0,
                        effective_head_m: 0.0,
                        initial_condition: HydroInitialCondition {
                            is_on: true,
                            generation_mw: 1.0,
                            time_in_state: 1,
                        },
                    }],
                }],
                turbine_type: TurbineType::default(),
                volume_level_table: None,
                tailrace_coefficients: None,
            },
            HydroPlant {
                id: HydroPlantId(2),
                name: "UHE-B".into(),
                submarket_id: SubmarketId(1),
                bus_id: BusId(1),
                upstream_plant_ids: vec![],
                downstream_plant_id: Some(HydroPlantId(3)),
                diversion_upstream_plant_ids: vec![],
                diversion_plant_id: None,
                fpha_segments: fpha_segments(),
                reservoir: Reservoir {
                    min_volume_hm3: 0.0,
                    max_volume_hm3: 10.0,
                    initial_volume_hm3: 1.0,
                },
                natural_inflow_hm3: vec![0.0],
                water_withdrawal_hm3: vec![0.0],
                spillage_cost_per_hm3: 0.0,
                turbining_cost_per_hm3: 0.0,
                specific_productivity_mw_per_m3s: 1.0,
                hydraulic_loss_m: None,
                efficiency: None,
                groups: vec![HydroGroup {
                    id: HydroGroupId(2),
                    name: "CJ-B".into(),
                    units: vec![HydroUnit {
                        id: HydroUnitId(2),
                        name: "UG-B".into(),
                        min_generation_mw: 1.0,
                        max_generation_mw: 10.0,
                        max_turbining_hm3: 5.0,
                        effective_head_m: 0.0,
                        initial_condition: HydroInitialCondition {
                            is_on: true,
                            generation_mw: 1.0,
                            time_in_state: 1,
                        },
                    }],
                }],
                turbine_type: TurbineType::default(),
                volume_level_table: None,
                tailrace_coefficients: None,
            },
            HydroPlant {
                id: HydroPlantId(3),
                name: "UHE-C".into(),
                submarket_id: SubmarketId(1),
                bus_id: BusId(1),
                upstream_plant_ids: vec![HydroPlantId(1), HydroPlantId(2)],
                downstream_plant_id: None,
                diversion_upstream_plant_ids: vec![],
                diversion_plant_id: None,
                fpha_segments: fpha_segments(),
                reservoir: Reservoir {
                    min_volume_hm3: 0.0,
                    max_volume_hm3: 20.0,
                    initial_volume_hm3: 5.0,
                },
                natural_inflow_hm3: vec![3.0],
                water_withdrawal_hm3: vec![0.0],
                spillage_cost_per_hm3: 0.0,
                turbining_cost_per_hm3: 0.0,
                specific_productivity_mw_per_m3s: 1.0,
                hydraulic_loss_m: None,
                efficiency: None,
                groups: vec![HydroGroup {
                    id: HydroGroupId(3),
                    name: "CJ-C".into(),
                    units: vec![HydroUnit {
                        id: HydroUnitId(3),
                        name: "UG-C".into(),
                        min_generation_mw: 1.0,
                        max_generation_mw: 10.0,
                        max_turbining_hm3: 5.0,
                        effective_head_m: 0.0,
                        initial_condition: HydroInitialCondition {
                            is_on: true,
                            generation_mw: 1.0,
                            time_in_state: 1,
                        },
                    }],
                }],
                turbine_type: TurbineType::default(),
                volume_level_table: None,
                tailrace_coefficients: None,
            },
        ],
        pumping_plants: Vec::new(),
        renewable_plants: vec![],
        inflow_history: vec![],
    }
}

#[test]
fn builds_model_skeleton() {
    let system = build_system();
    let model = Model::from_system(&system, SolveMode::MixedIntegerLinearProgramming);

    assert_eq!(model.indexing.thermal_units, 1);
    assert_eq!(model.indexing.hydro_units, 1);
    assert_eq!(model.variables.hydro_turbining.len(), 2);
    assert_eq!(model.variables.hydro_spillage.len(), 2);
    assert_eq!(model.variables.hydro_volume.len(), 3);
    assert_eq!(model.variables.interchange.len(), 4);
    assert_eq!(model.constraints.demand_balance().len(), 4);
    assert_eq!(model.constraints.hydro_balance().len(), 2);
    assert_eq!(model.constraints.interchange_limits().len(), 4);
    assert_eq!(model.constraints.hydro_turbining_limits().len(), 4);
    assert_eq!(model.constraints.hydro_spillage_nonnegativity().len(), 2);
    assert_eq!(model.constraints.hydro_fpha().len(), 2);
    let has_row = |name: &str| {
        model
            .constraints
            .linear_constraints
            .iter()
            .any(|row| row_is(&model, &system, row, name))
    };
    assert!(has_row("__network_flow_cuts_marker__"));
    assert!(has_row("unit_commitment"));
}

#[test]
fn switches_hydro_formulation_when_fpha_is_disabled() {
    let mut system = build_system();
    system.fpha_enabled = false;
    system.hydro_plants[0].fpha_segments.clear();
    let model = Model::from_system(&system, SolveMode::LinearProgramming);

    assert_eq!(model.constraints.hydro_fpha().len(), 0);
    assert_eq!(
        model
            .constraints
            .hydro_generation_turbining_coupling()
            .len(),
        0
    );
    assert_eq!(model.constraints.hydro_productivity().len(), 2);
}

#[test]
fn builds_demand_balance_by_submarket_and_period() {
    let system = build_system();
    let model = Model::from_system(&system, SolveMode::LinearProgramming);

    let balances = model.constraints.demand_balance();
    assert_eq!(balances.len(), 4);

    let first = &balances[0];
    assert!(row_is(
        &model,
        &system,
        first,
        "demand_balance[submarket=SE,t=1]"
    ));
    assert_eq!(first.rhs, 100.0);

    let term_names: Vec<_> = first
        .terms
        .iter()
        .map(|term| term_name(&model, &system, term))
        .collect();
    for expected in [
        "thermal_generation[p=UTE-1,u=GT-1,t=1]",
        "renewable_generation[p=REN-1,t=1]",
        "interchange[from=S,to=SE,t=1]",
        "interchange[from=SE,to=S,t=1]",
    ] {
        assert!(term_names.iter().any(|name| name == expected), "{expected}");
    }

    let incoming = first
        .terms
        .iter()
        .find(|term| term_name(&model, &system, term) == "interchange[from=S,to=SE,t=1]")
        .expect("incoming interchange term should exist");
    assert_eq!(incoming.coefficient, 1.0);

    let outgoing = first
        .terms
        .iter()
        .find(|term| term_name(&model, &system, term) == "interchange[from=SE,to=S,t=1]")
        .expect("outgoing interchange term should exist");
    assert_eq!(outgoing.coefficient, -1.0);
}

#[test]
fn builds_hydro_turbining_and_spillage_variables() {
    let system = build_system();
    let model = Model::from_system(&system, SolveMode::LinearProgramming);

    assert_eq!(
        var_name(&model, &system, VarRef::new(VarFamily::HydroTurbining, 0)),
        "hydro_turbining[p=UHE-1,g=CJ-1,u=UG-1,t=1]"
    );
    assert_eq!(model.variables.hydro_turbining[0].lower_bound, 0.0);
    assert_eq!(model.variables.hydro_turbining[0].upper_bound, Some(20.0));

    assert_eq!(
        var_name(&model, &system, VarRef::new(VarFamily::HydroSpillage, 0)),
        "hydro_spillage[p=UHE-1,t=1]"
    );
    assert_eq!(model.variables.hydro_spillage[0].lower_bound, 0.0);
    assert_eq!(model.variables.hydro_spillage[0].upper_bound, None);

    assert_eq!(
        var_name(&model, &system, VarRef::new(VarFamily::HydroVolume, 0)),
        "hydro_volume[p=UHE-1,t=0]"
    );
    assert_eq!(model.variables.hydro_volume[0].lower_bound, 1.0);
    assert_eq!(model.variables.hydro_volume[0].upper_bound, Some(10.0));
    assert_eq!(model.variables.hydro_volume[0].fixed_value, Some(5.0));
}

#[test]
fn adds_pumping_to_demand_and_hydro_balances() {
    let mut system = build_system_with_multiple_upstreams();
    system.pumping_plants = vec![PumpingPlant {
        id: PumpingPlantId(1),
        name: "USIE-1".into(),
        submarket_id: SubmarketId(1),
        bus_id: BusId(1),
        downstream_hydro_id: HydroPlantId(3),
        upstream_hydro_id: HydroPlantId(1),
        min_pumping_hm3: 0.0,
        max_pumping_hm3: 3.6,
        specific_consumption_mw_per_m3s: 0.5,
    }];

    let model = Model::from_system(&system, SolveMode::LinearProgramming);
    assert_eq!(model.variables.pumping.len(), 1);
    assert_eq!(
        var_name(&model, &system, VarRef::new(VarFamily::Pumping, 0)),
        "pumping[p=USIE-1,t=1]"
    );

    let demand = model.constraints.demand_balance()[0];
    let pumping_in_demand = demand
        .terms
        .iter()
        .find(|term| term_name(&model, &system, term) == "pumping[p=USIE-1,t=1]")
        .expect("pumping should enter demand balance");
    assert!((pumping_in_demand.coefficient + 0.5 / 0.0036).abs() < 1e-8);

    let hydro_balances = model.constraints.hydro_balance();
    let upstream_balance = hydro_balances
        .iter()
        .find(|constraint| row_is(&model, &system, constraint, "hydro_balance[p=UHE-A,t=1]"))
        .expect("upstream hydro balance should exist");
    assert!(
        upstream_balance
            .terms
            .iter()
            .any(
                |term| term_name(&model, &system, term) == "pumping[p=USIE-1,t=1]"
                    && term.coefficient == -1.0
            )
    );

    let downstream_balance = hydro_balances
        .iter()
        .find(|constraint| row_is(&model, &system, constraint, "hydro_balance[p=UHE-C,t=1]"))
        .expect("downstream hydro balance should exist");
    assert!(
        downstream_balance
            .terms
            .iter()
            .any(
                |term| term_name(&model, &system, term) == "pumping[p=USIE-1,t=1]"
                    && term.coefficient == 1.0
            )
    );
}

#[test]
fn builds_interchange_limit_constraints_with_directional_values() {
    let system = build_system();
    let model = Model::from_system(&system, SolveMode::LinearProgramming);

    let limits = model.constraints.interchange_limits();
    assert_eq!(limits.len(), 4);

    let se_to_s = limits
        .iter()
        .find(|constraint| {
            row_is(
                &model,
                &system,
                constraint,
                "interchange_limit[from=SE,to=S,t=1]",
            )
        })
        .expect("SE to S interchange limit should exist");
    assert_eq!(se_to_s.rhs, 80.0);

    let s_to_se = limits
        .iter()
        .find(|constraint| {
            row_is(
                &model,
                &system,
                constraint,
                "interchange_limit[from=S,to=SE,t=1]",
            )
        })
        .expect("S to SE interchange limit should exist");
    assert_eq!(s_to_se.rhs, 65.0);
}

#[test]
fn does_not_fix_hydro_volume_in_first_period() {
    let system = build_system();
    let model = Model::from_system(&system, SolveMode::LinearProgramming);
    assert!(!model.constraints.linear_constraints.iter().any(|row| {
        row_name(&model, &system, row.row)
            .is_some_and(|name| name.starts_with("initial_hydro_volume["))
    }));
}

#[test]
fn builds_hydro_balance_for_first_period_with_boundary_condition() {
    let system = build_system();
    let model = Model::from_system(&system, SolveMode::LinearProgramming);

    let first = model
        .constraints
        .hydro_balance()
        .into_iter()
        .find(|constraint| row_is(&model, &system, constraint, "hydro_balance[p=UHE-1,t=1]"))
        .expect("first-period hydro balance should exist");

    assert_eq!(first.sense, constraints::ConstraintSense::Equal);
    assert_eq!(first.rhs, 1.0);
    assert!(
        first
            .terms
            .iter()
            .any(
                |term| term_name(&model, &system, term) == "hydro_volume[p=UHE-1,t=1]"
                    && term.coefficient == 1.0
            )
    );
    assert!(
        first
            .terms
            .iter()
            .any(
                |term| term_name(&model, &system, term) == "hydro_volume[p=UHE-1,t=0]"
                    && term.coefficient == -1.0
            )
    );
    assert!(first.terms.iter().any(|term| {
        term_name(&model, &system, term) == "hydro_turbining[p=UHE-1,g=CJ-1,u=UG-1,t=1]"
            && term.coefficient == 1.0
    }));
    assert!(
        first
            .terms
            .iter()
            .any(
                |term| term_name(&model, &system, term) == "hydro_spillage[p=UHE-1,t=1]"
                    && term.coefficient == 1.0
            )
    );
    assert!(
        !first
            .terms
            .iter()
            .any(
                |term| term_name(&model, &system, term) == "hydro_volume[p=UHE-1,t=2]"
                    && term.coefficient == -1.0
            )
    );
}

#[test]
fn builds_hydro_balance_for_later_periods_with_previous_volume() {
    let system = build_system();
    let model = Model::from_system(&system, SolveMode::LinearProgramming);

    let second = model
        .constraints
        .hydro_balance()
        .into_iter()
        .find(|constraint| row_is(&model, &system, constraint, "hydro_balance[p=UHE-1,t=2]"))
        .expect("later-period hydro balance should exist");

    assert_eq!(second.sense, constraints::ConstraintSense::Equal);
    assert_eq!(second.rhs, 1.0);
    assert!(
        second
            .terms
            .iter()
            .any(
                |term| term_name(&model, &system, term) == "hydro_volume[p=UHE-1,t=2]"
                    && term.coefficient == 1.0
            )
    );
    assert!(
        second
            .terms
            .iter()
            .any(
                |term| term_name(&model, &system, term) == "hydro_volume[p=UHE-1,t=1]"
                    && term.coefficient == -1.0
            )
    );
}

#[test]
fn builds_hydro_turbining_spillage_and_fpha_constraints() {
    let system = build_system();
    let model = Model::from_system(&system, SolveMode::LinearProgramming);

    let turbining_upper = model
        .constraints
        .hydro_turbining_limits()
        .into_iter()
        .find(|constraint| {
            row_is(
                &model,
                &system,
                constraint,
                "hydro_turbining_upper[p=UHE-1,g=CJ-1,u=UG-1,t=1]",
            )
        })
        .expect("hydro turbining upper limit should exist");
    assert_eq!(turbining_upper.rhs, 20.0);

    let spillage_nonnegative = model
        .constraints
        .hydro_spillage_nonnegativity()
        .into_iter()
        .find(|constraint| {
            row_is(
                &model,
                &system,
                constraint,
                "hydro_spillage_nonnegative[p=UHE-1,t=1]",
            )
        })
        .expect("hydro spillage nonnegativity should exist");
    assert_eq!(
        spillage_nonnegative.sense,
        constraints::ConstraintSense::GreaterOrEqual
    );
    assert_eq!(spillage_nonnegative.rhs, 0.0);

    let fpha = model
        .constraints
        .hydro_fpha()
        .into_iter()
        .find(|constraint| row_is(&model, &system, constraint, "hydro_fpha[p=UHE-1,seg=1,t=1]"))
        .expect("hydro FPHA constraint should exist");
    assert_eq!(fpha.sense, constraints::ConstraintSense::LessOrEqual);
    assert!(
        fpha.terms
            .iter()
            .any(|term| term_name(&model, &system, term)
                == "hydro_generation[p=UHE-1,g=CJ-1,u=UG-1,t=1]"
                && term.coefficient == 1.0)
    );
    assert!(
        fpha.terms
            .iter()
            .any(|term| term_name(&model, &system, term)
                == "hydro_turbining[p=UHE-1,g=CJ-1,u=UG-1,t=1]"
                && (term.coefficient + (2.5 / 0.0036)).abs() < 1e-9)
    );
}

#[test]
fn sums_all_upstream_plants_in_hydro_balance() {
    let system = build_system_with_multiple_upstreams();
    let model = Model::from_system(&system, SolveMode::LinearProgramming);

    let balance = model
        .constraints
        .hydro_balance()
        .into_iter()
        .find(|constraint| row_is(&model, &system, constraint, "hydro_balance[p=UHE-C,t=1]"))
        .expect("hydro balance with multiple upstreams should exist");

    assert!(
        balance
            .terms
            .iter()
            .any(|term| term_name(&model, &system, term)
                == "hydro_turbining[p=UHE-A,g=CJ-A,u=UG-A,t=1]"
                && term.coefficient == -1.0)
    );
    assert!(
        balance
            .terms
            .iter()
            .any(
                |term| term_name(&model, &system, term) == "hydro_spillage[p=UHE-A,t=1]"
                    && term.coefficient == -1.0
            )
    );
    assert!(
        balance
            .terms
            .iter()
            .any(|term| term_name(&model, &system, term)
                == "hydro_turbining[p=UHE-B,g=CJ-B,u=UG-B,t=1]"
                && term.coefficient == -1.0)
    );
    assert!(
        balance
            .terms
            .iter()
            .any(
                |term| term_name(&model, &system, term) == "hydro_spillage[p=UHE-B,t=1]"
                    && term.coefficient == -1.0
            )
    );
}

#[test]
fn adds_diversion_flows_to_hydro_balance() {
    let mut system = build_system_with_multiple_upstreams();
    system.hydro_plants[0].diversion_plant_id = Some(HydroPlantId(3));
    system.hydro_plants[2].diversion_upstream_plant_ids = vec![HydroPlantId(1)];

    let model = Model::from_system(&system, SolveMode::LinearProgramming);

    let diversion_destination_balance = model
        .constraints
        .hydro_balance()
        .into_iter()
        .find(|constraint| row_is(&model, &system, constraint, "hydro_balance[p=UHE-C,t=1]"))
        .expect("hydro balance with diversion upstream should exist");

    assert!(diversion_destination_balance.terms.iter().any(|term| {
        term_name(&model, &system, term) == "hydro_diversion[p=UHE-A,t=1]"
            && term.coefficient == -1.0
    }));

    let diversion_origin_balance = model
        .constraints
        .hydro_balance()
        .into_iter()
        .find(|constraint| row_is(&model, &system, constraint, "hydro_balance[p=UHE-A,t=1]"))
        .expect("hydro balance with diversion outflow should exist");

    assert!(diversion_origin_balance.terms.iter().any(|term| {
        term_name(&model, &system, term) == "hydro_diversion[p=UHE-A,t=1]"
            && term.coefficient == 1.0
    }));
}

#[test]
fn builds_channeling_constraints_for_commitment_modes() {
    let system = build_system();
    let model = Model::from_system(&system, SolveMode::MixedIntegerLinearProgramming);

    let channeling = model.constraints.channeling();
    assert_eq!(channeling.len(), 4);

    let hydro_lower = channeling
        .iter()
        .find(|constraint| {
            row_is(
                &model,
                &system,
                constraint,
                "channeling_hydro_lower[p=UHE-1,g=CJ-1,u=UG-1,t=2]",
            )
        })
        .expect("hydro lower channeling should exist");
    assert_eq!(
        hydro_lower.sense,
        constraints::ConstraintSense::GreaterOrEqual
    );
    assert!(
        hydro_lower
            .terms
            .iter()
            .any(|term| term_name(&model, &system, term)
                == "hydro_generation[p=UHE-1,g=CJ-1,u=UG-1,t=2]"
                && term.coefficient == 1.0)
    );
    assert!(
        hydro_lower
            .terms
            .iter()
            .any(
                |term| term_name(&model, &system, term) == "hydro_on[p=UHE-1,g=CJ-1,u=UG-1,t=2]"
                    && term.coefficient == -5.0
            )
    );
}

#[test]
fn does_not_build_channeling_constraints_in_pure_lp_mode() {
    let system = build_system();
    let model = Model::from_system(&system, SolveMode::LinearProgramming);

    assert_eq!(
        model.constraints.channeling(),
        [] as [&crate::constraints::LinearConstraint; 0]
    );
    assert_eq!(
        model.constraints.thermal_min_up_down(),
        [] as [&crate::constraints::LinearConstraint; 0]
    );
    assert_eq!(
        model.constraints.thermal_ramps(),
        [] as [&crate::constraints::LinearConstraint; 0]
    );
}

#[test]
fn builds_volume_operational_limits_on_useful_volume() {
    let mut system = build_system();
    system.operational_limits = vec![OperationalLimit {
        target: OperationalLimitTarget::HydroPlant(HydroPlantId(1)),
        plant_name: "UHE-1".into(),
        lower_bound: Some(2.0),
        upper_bound: Some(4.0),
        variable: OperationalLimitVariable::Volume,
        start_period: 1,
        end_period: 1,
    }];

    let model = Model::from_system(&system, SolveMode::LinearProgramming);
    let limits = model.constraints.operational_limits();

    let lower = limits
        .iter()
        .find(|constraint| {
            row_is(
                &model,
                &system,
                constraint,
                "operational_limit_lower[p=UHE-1,var=VOL,t=1]",
            )
        })
        .expect("lower volume operational limit should exist");
    assert_eq!(lower.sense, constraints::ConstraintSense::GreaterOrEqual);
    assert_eq!(lower.rhs, 3.0);

    let upper = limits
        .iter()
        .find(|constraint| {
            row_is(
                &model,
                &system,
                constraint,
                "operational_limit_upper[p=UHE-1,var=VOL,t=1]",
            )
        })
        .expect("upper volume operational limit should exist");
    assert_eq!(upper.sense, constraints::ConstraintSense::LessOrEqual);
    assert_eq!(upper.rhs, 5.0);
}

#[test]
fn converts_flow_operational_limits_from_m3s_to_hm3() {
    let mut system = build_system();
    system.operational_limits = vec![OperationalLimit {
        target: OperationalLimitTarget::HydroPlant(HydroPlantId(1)),
        plant_name: "UHE-1".into(),
        variable: OperationalLimitVariable::Turbining,
        start_period: 1,
        end_period: 1,
        lower_bound: Some(100.0),
        upper_bound: Some(200.0),
    }];

    let model = Model::from_system(&system, SolveMode::LinearProgramming);
    let limits = model.constraints.operational_limits();

    let lower = limits
        .iter()
        .find(|constraint| {
            row_is(
                &model,
                &system,
                constraint,
                "operational_limit_lower[p=UHE-1,var=TURB,t=1]",
            )
        })
        .expect("lower turbining operational limit should exist");
    assert!((lower.rhs - 0.36).abs() < 1e-10);

    let upper = limits
        .iter()
        .find(|constraint| {
            row_is(
                &model,
                &system,
                constraint,
                "operational_limit_upper[p=UHE-1,var=TURB,t=1]",
            )
        })
        .expect("upper turbining operational limit should exist");
    assert!((upper.rhs - 0.72).abs() < 1e-10);
}

#[test]
fn builds_pumping_operational_limits() {
    let mut system = build_system();
    system.pumping_plants = vec![PumpingPlant {
        id: PumpingPlantId(1),
        name: "USIE-1".into(),
        submarket_id: SubmarketId(1),
        bus_id: BusId(1),
        downstream_hydro_id: HydroPlantId(1),
        upstream_hydro_id: HydroPlantId(999),
        min_pumping_hm3: 0.0,
        max_pumping_hm3: 3.6,
        specific_consumption_mw_per_m3s: 0.5,
    }];
    system.hydro_plants.push(HydroPlant {
        id: HydroPlantId(999),
        name: "UHE-UP".into(),
        submarket_id: SubmarketId(1),
        bus_id: BusId(1),
        upstream_plant_ids: vec![],
        downstream_plant_id: None,
        diversion_upstream_plant_ids: vec![],
        diversion_plant_id: None,
        fpha_segments: fpha_segments(),
        reservoir: Reservoir {
            min_volume_hm3: 0.0,
            max_volume_hm3: 10.0,
            initial_volume_hm3: 1.0,
        },
        natural_inflow_hm3: vec![0.0, 0.0],
        water_withdrawal_hm3: vec![0.0, 0.0],
        spillage_cost_per_hm3: 0.0,
        turbining_cost_per_hm3: 0.0,
        specific_productivity_mw_per_m3s: 1.0,
        hydraulic_loss_m: None,
        efficiency: None,
        groups: vec![HydroGroup {
            id: HydroGroupId(1),
            name: "CJ-1".into(),
            units: vec![HydroUnit {
                id: HydroUnitId(1),
                name: "UG-1".into(),
                min_generation_mw: 0.0,
                max_generation_mw: 1.0,
                max_turbining_hm3: 1.0,
                effective_head_m: 0.0,
                initial_condition: HydroInitialCondition {
                    is_on: false,
                    generation_mw: 0.0,
                    time_in_state: 1,
                },
            }],
        }],
        turbine_type: TurbineType::default(),
        volume_level_table: None,
        tailrace_coefficients: None,
    });
    system.operational_limits = vec![OperationalLimit {
        target: OperationalLimitTarget::PumpingPlant(PumpingPlantId(1)),
        plant_name: "USIE-1".into(),
        variable: OperationalLimitVariable::Pumping,
        start_period: 1,
        end_period: 1,
        lower_bound: None,
        upper_bound: Some(100.0),
    }];

    let model = Model::from_system(&system, SolveMode::LinearProgramming);
    let limit = model
        .constraints
        .operational_limits()
        .into_iter()
        .find(|constraint| {
            row_is(
                &model,
                &system,
                constraint,
                "operational_limit_upper[p=USIE-1,var=QBOM,t=1]",
            )
        })
        .expect("pumping operational limit should exist");
    assert!((limit.rhs - 0.36).abs() < 1e-10);
    assert!(
        limit.terms.iter().any(
            |term| term_name(&model, &system, term) == "pumping[p=USIE-1,t=1]"
                && term.coefficient == 1.0
        )
    );
}

#[test]
fn builds_thermal_min_up_down_constraints_with_remaining_initial_on_time() {
    let mut system = build_system();
    system.horizon.periods = 4;
    system.submarkets[0].demand_mw = vec![100.0, 105.0, 110.0, 115.0];
    system.submarkets[1].demand_mw = vec![60.0, 62.0, 64.0, 66.0];
    system.buses[0].demand_mw = vec![40.0, 42.0, 44.0, 46.0];
    system.buses[1].demand_mw = vec![60.0, 63.0, 66.0, 69.0];
    system.renewable_plants[0].available_generation_mw = vec![10.0, 10.0, 10.0, 10.0];
    system.renewable_plants[1].available_generation_mw = vec![8.0, 7.0, 6.0, 5.0];
    system.hydro_plants[0].natural_inflow_hm3 = vec![1.0, 1.0, 1.0, 1.0];
    system.hydro_plants[0].water_withdrawal_hm3 = vec![0.0, 0.0, 0.0, 0.0];
    system.thermal_plants[0].units[0].min_up_time = 3;
    system.thermal_plants[0].units[0].min_down_time = 2;
    system.thermal_plants[0].units[0].initial_condition.is_on = true;
    system.thermal_plants[0].units[0]
        .initial_condition
        .time_in_state = 1;

    let model = Model::from_system(&system, SolveMode::MixedIntegerLinearProgramming);
    let thermal_limits = model.constraints.thermal_min_up_down();

    assert!(thermal_limits.iter().any(|constraint| row_is(
        &model,
        &system,
        constraint,
        "thermal_initial_on_fix[p=UTE-1,u=GT-1,t=1]"
    ) && constraint.rhs == 1.0));
    assert!(thermal_limits.iter().any(|constraint| row_is(
        &model,
        &system,
        constraint,
        "thermal_initial_on_fix[p=UTE-1,u=GT-1,t=2]"
    ) && constraint.rhs == 1.0));

    let first_ton = thermal_limits
        .iter()
        .find(|constraint| {
            row_is(
                &model,
                &system,
                constraint,
                "thermal_min_up[p=UTE-1,u=GT-1,t=1]",
            )
        })
        .expect("first-period thermal minimum up constraint should exist");
    assert_eq!(
        first_ton.sense,
        constraints::ConstraintSense::GreaterOrEqual
    );
    assert_eq!(first_ton.rhs, -3.0);
    assert!(
        first_ton
            .terms
            .iter()
            .any(
                |term| term_name(&model, &system, term) == "thermal_on[p=UTE-1,u=GT-1,t=1]"
                    && term.coefficient == -3.0
            )
    );
    assert!(
        first_ton
            .terms
            .iter()
            .any(
                |term| term_name(&model, &system, term) == "thermal_on[p=UTE-1,u=GT-1,t=2]"
                    && term.coefficient == 1.0
            )
    );
    assert!(
        first_ton
            .terms
            .iter()
            .any(
                |term| term_name(&model, &system, term) == "thermal_on[p=UTE-1,u=GT-1,t=3]"
                    && term.coefficient == 1.0
            )
    );
}

#[test]
fn builds_thermal_ramp_constraints_for_commitment_modes() {
    let mut system = build_system();
    system.horizon.periods = 3;
    system.submarkets[0].demand_mw = vec![100.0, 105.0, 110.0];
    system.submarkets[1].demand_mw = vec![60.0, 62.0, 64.0];
    system.buses[0].demand_mw = vec![40.0, 42.0, 44.0];
    system.buses[1].demand_mw = vec![60.0, 63.0, 66.0];
    system.renewable_plants[0].available_generation_mw = vec![10.0, 10.0, 10.0];
    system.renewable_plants[1].available_generation_mw = vec![8.0, 7.0, 6.0];
    system.hydro_plants[0].natural_inflow_hm3 = vec![1.0, 1.0, 1.0];
    system.hydro_plants[0].water_withdrawal_hm3 = vec![0.0, 0.0, 0.0];
    system.thermal_plants[0].units[0].startup_trajectory_mw = vec![20.0, 40.0];
    system.thermal_plants[0].units[0].shutdown_trajectory_mw = vec![40.0, 20.0];

    let model = Model::from_system(&system, SolveMode::MixedIntegerLinearProgramming);
    let ramps = model.constraints.thermal_ramps();

    let first_transition = ramps
        .iter()
        .find(|constraint| {
            row_is(
                &model,
                &system,
                constraint,
                "thermal_transition[p=UTE-1,u=GT-1,t=1]",
            )
        })
        .expect("first thermal transition constraint should exist");
    assert_eq!(first_transition.sense, constraints::ConstraintSense::Equal);
    assert_eq!(first_transition.rhs, 1.0);
    assert!(
        first_transition
            .terms
            .iter()
            .any(
                |term| term_name(&model, &system, term) == "thermal_on[p=UTE-1,u=GT-1,t=1]"
                    && term.coefficient == 1.0
            )
    );
    assert!(
        first_transition
            .terms
            .iter()
            .any(
                |term| term_name(&model, &system, term) == "thermal_startup[p=UTE-1,u=GT-1,t=1]"
                    && term.coefficient == -1.0
            )
    );
    assert!(
        first_transition
            .terms
            .iter()
            .any(
                |term| term_name(&model, &system, term) == "thermal_shutdown[p=UTE-1,u=GT-1,t=1]"
                    && term.coefficient == 1.0
            )
    );

    let first_lower = ramps
        .iter()
        .find(|constraint| {
            row_is(
                &model,
                &system,
                constraint,
                "thermal_ramp_lower[p=UTE-1,u=GT-1,t=1]",
            )
        })
        .expect("first thermal lower ramp constraint should exist");
    assert_eq!(
        first_lower.sense,
        constraints::ConstraintSense::GreaterOrEqual
    );
    assert_eq!(first_lower.rhs, 0.0);
    assert!(
        first_lower
            .terms
            .iter()
            .any(|term| term_name(&model, &system, term)
                == "thermal_generation[p=UTE-1,u=GT-1,t=1]"
                && term.coefficient == 1.0)
    );
    assert!(
        first_lower
            .terms
            .iter()
            .any(
                |term| term_name(&model, &system, term) == "thermal_on[p=UTE-1,u=GT-1,t=1]"
                    && term.coefficient == -20.0
            )
    );
    assert!(
        first_lower
            .terms
            .iter()
            .any(
                |term| term_name(&model, &system, term) == "thermal_startup[p=UTE-1,u=GT-1,t=1]"
                    && term.coefficient == 20.0
            )
    );
    assert!(
        first_lower
            .terms
            .iter()
            .any(
                |term| term_name(&model, &system, term) == "thermal_startup[p=UTE-1,u=GT-1,t=1]"
                    && term.coefficient == -20.0
            )
    );
}

#[test]
fn builds_objective_with_operating_costs_in_lp_mode() {
    let system = build_system();
    let model = Model::from_system(&system, SolveMode::LinearProgramming);

    assert_eq!(model.objective.sense, objective::ObjectiveSense::Minimize);

    let thermal_cost = model
        .objective
        .terms
        .iter()
        .find(|term| {
            var_name(&model, &system, term.var) == "thermal_generation[p=UTE-1,u=GT-1,t=1]"
        })
        .expect("thermal generation cost should exist");
    assert_eq!(thermal_cost.coefficient, 100.0);

    let spillage_cost = model
        .objective
        .terms
        .iter()
        .find(|term| var_name(&model, &system, term.var) == "hydro_spillage[p=UHE-1,t=1]")
        .expect("spillage cost should exist");
    assert_eq!(spillage_cost.coefficient, 0.0);

    let interchange_cost = model
        .objective
        .terms
        .iter()
        .find(|term| var_name(&model, &system, term.var) == "interchange[from=SE,to=S,t=1]")
        .expect("interchange penalty should exist");
    assert_eq!(interchange_cost.coefficient, 2.0);

    assert!(
        !model
            .objective
            .terms
            .iter()
            .any(|term| var_name(&model, &system, term.var).starts_with("thermal_startup["))
    );
}

#[test]
fn builds_objective_with_startup_and_shutdown_costs_in_commitment_modes() {
    let system = build_system();
    let model = Model::from_system(&system, SolveMode::MixedIntegerLinearProgramming);

    let thermal_startup = model
        .objective
        .terms
        .iter()
        .find(|term| var_name(&model, &system, term.var) == "thermal_startup[p=UTE-1,u=GT-1,t=1]")
        .expect("thermal startup cost should exist");
    assert_eq!(thermal_startup.coefficient, 10.0);

    let thermal_shutdown = model
        .objective
        .terms
        .iter()
        .find(|term| var_name(&model, &system, term.var) == "thermal_shutdown[p=UTE-1,u=GT-1,t=1]")
        .expect("thermal shutdown cost should exist");
    assert_eq!(thermal_shutdown.coefficient, 5.0);
}

#[test]
fn adds_future_cost_variable_constraints_and_objective_when_enabled() {
    let mut system = build_system();
    system.future_cost_enabled = true;
    system.future_cost_cuts = vec![
        FutureCostCut {
            stage_id: 2,
            cut_id: 7,
            slot_index: 7,
            iteration: 3,
            forward_pass_index: 1,
            intercept: 15.0,
            coefficients: vec![2.0],
            is_active: true,
        },
        FutureCostCut {
            stage_id: 2,
            cut_id: 8,
            slot_index: 8,
            iteration: 3,
            forward_pass_index: 2,
            intercept: 11.0,
            coefficients: vec![1.0],
            is_active: false,
        },
    ];

    let model = Model::from_system(&system, SolveMode::LinearProgramming);

    assert_eq!(model.variables.future_cost.len(), 1);
    assert_eq!(
        var_name(&model, &system, VarRef::new(VarFamily::FutureCost, 0)),
        "future_cost"
    );

    let future_cost_term = model
        .objective
        .terms
        .iter()
        .find(|term| var_name(&model, &system, term.var) == "future_cost")
        .expect("future cost must enter the objective");
    assert_eq!(future_cost_term.coefficient, 1.0);

    let cut_names: Vec<String> = model
        .constraints
        .future_cost()
        .into_iter()
        .map(|constraint| row_name(&model, &system, constraint.row).expect("cut row has a name"))
        .collect();
    assert_eq!(cut_names, ["future_cost_cut[stage=2,cut=7]"]);
}

#[test]
fn future_cost_cut_couples_total_final_volume() {
    let mut system = build_system();
    system.hydro_plants[0].reservoir.min_volume_hm3 = 4.0;
    system.future_cost_enabled = true;
    system.future_cost_cuts = vec![FutureCostCut {
        stage_id: 1,
        cut_id: 1,
        slot_index: 0,
        iteration: 1,
        forward_pass_index: 0,
        intercept: 100.0,
        coefficients: vec![-3.0],
        is_active: true,
    }];

    let model = Model::from_system(&system, SolveMode::LinearProgramming);

    let final_volume_ref = (0..model.variables.hydro_volume.len())
        .map(|idx| VarRef::new(VarFamily::HydroVolume, idx))
        .find(|&var| var_name(&model, &system, var) == "hydro_volume[p=UHE-1,t=2]")
        .expect("final volume variable should exist");
    let final_volume = model
        .variables
        .get(final_volume_ref)
        .expect("final volume variable should exist");
    assert_eq!(final_volume.lower_bound, 4.0);
    assert_eq!(final_volume.upper_bound, Some(10.0));

    let cut = model
        .constraints
        .future_cost()
        .into_iter()
        .find(|constraint| {
            row_is(
                &model,
                &system,
                constraint,
                "future_cost_cut[stage=1,cut=1]",
            )
        })
        .expect("active future cost cut should exist");
    assert_eq!(cut.sense, constraints::ConstraintSense::GreaterOrEqual);
    assert_eq!(cut.rhs, 100.0);
    assert_eq!(cut.terms.len(), 2);
    assert!(
        cut.terms.iter().any(
            |term| term_name(&model, &system, term) == "future_cost" && term.coefficient == 1.0
        )
    );
    assert!(
        cut.terms
            .iter()
            .any(|term| term.var == final_volume_ref && term.coefficient == 3.0)
    );
}

fn computed_fpha_segments() -> Vec<HydroFphaSegment> {
    vec![
        HydroFphaSegment {
            segment: 1,
            correction_factor: 0.95,
            rhs: 100.0,
            volume_coefficient: 0.01,
            turbining_coefficient: 2.5,
            lateral_flow_coefficient: -0.005,
        },
        HydroFphaSegment {
            segment: 2,
            correction_factor: 0.95,
            rhs: 80.0,
            volume_coefficient: 0.008,
            turbining_coefficient: 2.2,
            lateral_flow_coefficient: -0.003,
        },
    ]
}

/// Test that verifies the FPHA computed workflow:
/// 1. System starts with fpha_enabled=false and empty fpha_segments
/// 2. FPHA segments are injected dynamically (simulating compute_fpha + inject_fpha_segments)
/// 3. fpha_enabled is set to true
/// 4. Model is built and FPHA constraints are correctly generated
///
/// This tests the exact flow used in CLI when FPHA="computed" is configured.
#[test]
fn fpha_computed_flow_adds_constraints_correctly() {
    // Step 1: Create system with fpha_enabled=false (as read_study_from_path does for computed mode)
    let mut system = build_system();
    system.fpha_enabled = false;
    system.hydro_plants[0].fpha_segments.clear();

    // Verify initial state: no FPHA constraints
    let model_before = Model::from_system(&system, SolveMode::LinearProgramming);
    assert_eq!(
        model_before.constraints.hydro_fpha().len(),
        0,
        "Before injection, no FPHA constraints should exist"
    );
    assert_eq!(
        model_before.constraints.hydro_productivity().len(),
        2,
        "Before injection, productivity constraints should be used"
    );

    // Step 2: Simulate inject_fpha_segments - inject computed segments
    system.hydro_plants[0].fpha_segments = computed_fpha_segments();

    // Step 3: Set fpha_enabled = true (as main.rs does after inject_fpha_segments)
    system.fpha_enabled = true;

    // Step 4: Build model and verify FPHA constraints are generated
    let model_after = Model::from_system(&system, SolveMode::LinearProgramming);

    // With 2 segments and 2 periods, we expect 4 FPHA constraints
    let fpha_constraints = model_after.constraints.hydro_fpha();
    assert_eq!(
        fpha_constraints.len(),
        4,
        "After injection, should have 4 FPHA constraints (2 segments × 2 periods)"
    );

    // Verify productivity constraints are NOT generated when FPHA is enabled
    assert_eq!(
        model_after.constraints.hydro_productivity().len(),
        0,
        "After injection, productivity constraints should NOT be used"
    );

    // Verify constraint names follow expected pattern
    let constraint_names: Vec<String> = fpha_constraints
        .iter()
        .map(|c| row_name(&model_after, &system, c.row).expect("fpha row has a name"))
        .collect();
    assert!(
        constraint_names
            .iter()
            .any(|name| name == "hydro_fpha[p=UHE-1,seg=1,t=1]"),
        "Missing constraint for segment 1, period 1"
    );
    assert!(
        constraint_names
            .iter()
            .any(|name| name == "hydro_fpha[p=UHE-1,seg=1,t=2]"),
        "Missing constraint for segment 1, period 2"
    );
    assert!(
        constraint_names
            .iter()
            .any(|name| name == "hydro_fpha[p=UHE-1,seg=2,t=1]"),
        "Missing constraint for segment 2, period 1"
    );
    assert!(
        constraint_names
            .iter()
            .any(|name| name == "hydro_fpha[p=UHE-1,seg=2,t=2]"),
        "Missing constraint for segment 2, period 2"
    );

    // Verify RHS values include correction factor
    let seg1_t2 = fpha_constraints
        .iter()
        .find(|c| row_is(&model_after, &system, c, "hydro_fpha[p=UHE-1,seg=1,t=2]"))
        .expect("constraint should exist");
    assert!(
        (seg1_t2.rhs - 0.95 * 100.0).abs() < 1e-6,
        "RHS should be correction_factor * rhs = 0.95 * 100.0 = 95.0, got {}",
        seg1_t2.rhs
    );

    // Verify generation-turbining coupling constraints are also generated
    assert!(
        !model_after
            .constraints
            .hydro_generation_turbining_coupling()
            .is_empty(),
        "Generation-turbining coupling constraints should be generated with FPHA"
    );
}

#[test]
fn fpha_rows_split_volume_coefficient_across_period_slots() -> Result<(), Box<dyn std::error::Error>>
{
    // Arrange
    let mut system = build_system();
    system.hydro_plants[0].fpha_segments = computed_fpha_segments();
    system.fpha_enabled = true;
    let model = Model::from_system(&system, SolveMode::LinearProgramming);
    let rows = model.constraints.hydro_fpha();
    let volume_terms_and_rhs = |name: &str| -> Result<(Vec<(String, f64)>, f64), String> {
        let row = rows
            .iter()
            .find(|row| row_is(&model, &system, row, name))
            .ok_or_else(|| format!("missing row {name}"))?;
        let terms = row
            .terms
            .iter()
            .filter(|term| term_name(&model, &system, term).starts_with("hydro_volume["))
            .map(|term| (term_name(&model, &system, term), term.coefficient))
            .collect();
        Ok((terms, row.rhs))
    };

    // Act
    let (period_0_terms, period_0_rhs) = volume_terms_and_rhs("hydro_fpha[p=UHE-1,seg=1,t=1]")?;
    let (period_1_terms, period_1_rhs) = volume_terms_and_rhs("hydro_fpha[p=UHE-1,seg=1,t=2]")?;

    // Assert
    let half = -0.5 * 0.95 * 0.01;
    assert_eq!(period_0_terms.len(), 1);
    assert_eq!(period_0_terms[0].0, "hydro_volume[p=UHE-1,t=1]");
    assert!((period_0_terms[0].1 - half).abs() < 1e-12);
    assert!((period_0_rhs - 0.95 * (100.0 + 0.01 * 5.0 / 2.0)).abs() < 1e-12);
    assert_eq!(period_1_terms.len(), 2);
    assert_eq!(period_1_terms[0].0, "hydro_volume[p=UHE-1,t=1]");
    assert_eq!(period_1_terms[1].0, "hydro_volume[p=UHE-1,t=2]");
    assert!((period_1_terms[0].1 - half).abs() < 1e-12);
    assert!((period_1_terms[1].1 - half).abs() < 1e-12);
    assert!((period_1_rhs - 0.95 * 100.0).abs() < 1e-12);
    Ok(())
}

#[test]
fn extend_with_max_swallowing_adds_plant_rows() {
    let system = build_system();
    let mut model = Model::from_system(&system, SolveMode::LinearProgramming);

    // plant index 0 (UHE-1), periods 0 and 1
    let mut max_swallowing_bounds = MaxSwallowingBounds::new(10);
    max_swallowing_bounds.set(0, 0, 15.0);
    max_swallowing_bounds.set(0, 1, 18.0);

    assert_eq!(
        model.constraints.max_swallowing(),
        [] as [&crate::constraints::LinearConstraint; 0]
    );

    model
        .constraints
        .extend_with_max_swallowing(&system, &model.indexing, &max_swallowing_bounds)
        .expect("all bounds are present");

    let max_swallowing_constraints = model.constraints.max_swallowing();
    assert_eq!(max_swallowing_constraints.len(), 2);

    let c1 = max_swallowing_constraints
        .iter()
        .find(|c| row_is(&model, &system, c, "engmax[p=UHE-1,t=1]"))
        .expect("max swallowing constraint for t=1 should exist");
    assert_eq!(c1.sense, constraints::ConstraintSense::LessOrEqual);
    assert!((c1.rhs - 15.0).abs() < 1e-6);

    let c2 = max_swallowing_constraints
        .iter()
        .find(|c| row_is(&model, &system, c, "engmax[p=UHE-1,t=2]"))
        .expect("max swallowing constraint for t=2 should exist");
    assert!((c2.rhs - 18.0).abs() < 1e-6);
}

#[test]
fn extend_with_max_swallowing_missing_bound_is_error() {
    let system = build_system();
    let mut model = Model::from_system(&system, SolveMode::LinearProgramming);

    // horizon 2: period 1 has no bound
    let mut max_swallowing_bounds = MaxSwallowingBounds::new(10);
    max_swallowing_bounds.set(0, 0, 15.0);

    let result = model.constraints.extend_with_max_swallowing(
        &system,
        &model.indexing,
        &max_swallowing_bounds,
    );

    assert_eq!(
        result,
        Err(ModelError::MissingMaxSwallowingBound {
            plant: "UHE-1".into(),
            period: 1,
        })
    );
    assert_eq!(
        model.constraints.max_swallowing(),
        [] as [&crate::constraints::LinearConstraint; 0]
    );
}

#[test]
fn extend_with_max_swallowing_sums_every_unit_of_the_plant() {
    use crate::names::hydro_turbining_name;

    // Multi-group plant: 2 groups × 2 units = 4 units, one plant row
    let system = build_multi_group_system();
    let mut model = Model::from_system(&system, SolveMode::LinearProgramming);

    let mut max_swallowing_bounds = MaxSwallowingBounds::new(1);
    max_swallowing_bounds.set(0, 0, 30.0);

    model
        .constraints
        .extend_with_max_swallowing(&system, &model.indexing, &max_swallowing_bounds)
        .expect("all bounds are present");

    let max_swallowing_constraints = model.constraints.max_swallowing();
    assert_eq!(
        max_swallowing_constraints.len(),
        1,
        "Should have 1 constraint (one per plant)"
    );

    let row = &max_swallowing_constraints[0];
    assert!(row_is(&model, &system, row, "engmax[p=UHE-MULTI,t=1]"));
    assert_eq!(row.sense, constraints::ConstraintSense::LessOrEqual);
    assert!((row.rhs - 30.0).abs() < 1e-6);

    let expected: Vec<String> = [
        ("CJ-1", "UG-1"),
        ("CJ-1", "UG-2"),
        ("CJ-2", "UG-3"),
        ("CJ-2", "UG-4"),
    ]
    .iter()
    .map(|(group, unit)| hydro_turbining_name("UHE-MULTI", group, unit, 0))
    .collect();
    let actual: Vec<String> = row
        .terms
        .iter()
        .map(|t| term_name(&model, &system, t))
        .collect();
    assert_eq!(actual, expected);
    assert!(
        row.terms
            .iter()
            .all(|t| (t.coefficient - 1.0).abs() < 1e-12)
    );
}

#[test]
fn max_swallowing_name_matches_builder_rows() {
    assert_eq!(
        names::max_swallowing_constraint_name("UHE-1", 0),
        "engmax[p=UHE-1,t=1]"
    );

    // The models are built before the horizon is stretched to 3 periods: the name decode of a
    // max swallowing row reads only the system.
    let mut one_plant = build_multi_group_system();
    let one_plant_model = Model::from_system(&one_plant, SolveMode::LinearProgramming);
    one_plant.horizon.periods = 3;
    // 3 plants with distinct names tell a swapped plant index apart; 3 periods tell a base-0
    // period from a base-1 one apart.
    let mut three_plants = build_system_with_multiple_upstreams();
    let three_plants_model = Model::from_system(&three_plants, SolveMode::LinearProgramming);
    three_plants.horizon.periods = 3;

    for (system, model) in [
        (one_plant, one_plant_model),
        (three_plants, three_plants_model),
    ] {
        let indexing = Indexing::from_system(&system);
        let mut bounds = MaxSwallowingBounds::new(system.hydro_plants.len() * 3);
        for plant in 0..system.hydro_plants.len() {
            for period in 0..3 {
                bounds.set(plant, period, 1.0);
            }
        }

        let rows = constraints::build_max_swallowing_constraints(&system, &indexing, &bounds)
            .expect("every bound is present");

        let keys: Vec<(u32, u32)> = rows
            .iter()
            .map(|row| match row.row {
                RowRef::MaxSwallowing { plant, period } => (plant, period),
                other => unreachable!("a max swallowing builder produced {other:?}"),
            })
            .collect();
        let expected_keys: Vec<(u32, u32)> = (0..system.hydro_plants.len() as u32)
            .flat_map(|plant| (0..3).map(move |period| (plant, period)))
            .collect();
        assert_eq!(keys, expected_keys);
        for (row, (plant, period)) in rows.iter().zip(keys) {
            assert_eq!(
                row_name(&model, &system, row.row).as_deref(),
                Some(
                    names::max_swallowing_constraint_name(
                        &system.hydro_plants[plant as usize].name,
                        period as usize
                    )
                    .as_str()
                )
            );
        }
    }
}

fn build_multi_group_system() -> System {
    System {
        horizon: StudyHorizon {
            periods: 1,
            period_duration_hours: 1.0,
            original_periods: 1,
            original_period_durations_hours: vec![1.0],
            internal_to_original_period: vec![1],
            internal_subperiod_index: vec![1],
        },
        thermal_unit_commitment_enabled: false,
        hydro_unit_commitment_enabled: false,
        ton_residual_enabled: false,
        fpha_enabled: false,
        future_cost_enabled: false,
        residual_costs: vec![],
        future_cost_cuts: vec![],
        submarkets: vec![Submarket {
            id: SubmarketId(1),
            name: "SE".into(),
            demand_mw: vec![100.0],
        }],
        interchange_limits: vec![],
        operational_limits: vec![],
        buses: vec![Bus {
            id: BusId(1),
            name: "BUS-1".into(),
            submarket_id: SubmarketId(1),
            angle_reference: true,
            demand_mw: vec![100.0],
        }],
        branches: vec![],
        thermal_plants: vec![],
        hydro_plants: vec![HydroPlant {
            id: HydroPlantId(1),
            name: "UHE-MULTI".into(),
            submarket_id: SubmarketId(1),
            bus_id: BusId(1),
            upstream_plant_ids: vec![],
            downstream_plant_id: None,
            diversion_upstream_plant_ids: vec![],
            diversion_plant_id: None,
            fpha_segments: vec![],
            reservoir: Reservoir {
                min_volume_hm3: 10.0,
                max_volume_hm3: 100.0,
                initial_volume_hm3: 50.0,
            },
            natural_inflow_hm3: vec![1.0],
            water_withdrawal_hm3: vec![0.0],
            spillage_cost_per_hm3: 0.0,
            turbining_cost_per_hm3: 0.0,
            specific_productivity_mw_per_m3s: 1.0,
            hydraulic_loss_m: None,
            efficiency: None,
            // 2 groups × 2 units each = 4 units total
            groups: vec![
                HydroGroup {
                    id: HydroGroupId(1),
                    name: "CJ-1".into(),
                    units: vec![
                        HydroUnit {
                            id: HydroUnitId(1),
                            name: "UG-1".into(),
                            min_generation_mw: 0.0,
                            max_generation_mw: 50.0,
                            max_turbining_hm3: 10.0,
                            effective_head_m: 50.0,
                            initial_condition: HydroInitialCondition {
                                is_on: true,
                                generation_mw: 0.0,
                                time_in_state: 1,
                            },
                        },
                        HydroUnit {
                            id: HydroUnitId(2),
                            name: "UG-2".into(),
                            min_generation_mw: 0.0,
                            max_generation_mw: 50.0,
                            max_turbining_hm3: 10.0,
                            effective_head_m: 50.0,
                            initial_condition: HydroInitialCondition {
                                is_on: true,
                                generation_mw: 0.0,
                                time_in_state: 1,
                            },
                        },
                    ],
                },
                HydroGroup {
                    id: HydroGroupId(2),
                    name: "CJ-2".into(),
                    units: vec![
                        HydroUnit {
                            id: HydroUnitId(3),
                            name: "UG-3".into(),
                            min_generation_mw: 0.0,
                            max_generation_mw: 50.0,
                            max_turbining_hm3: 20.0,
                            effective_head_m: 50.0,
                            initial_condition: HydroInitialCondition {
                                is_on: true,
                                generation_mw: 0.0,
                                time_in_state: 1,
                            },
                        },
                        HydroUnit {
                            id: HydroUnitId(4),
                            name: "UG-4".into(),
                            min_generation_mw: 0.0,
                            max_generation_mw: 50.0,
                            max_turbining_hm3: 20.0,
                            effective_head_m: 50.0,
                            initial_condition: HydroInitialCondition {
                                is_on: true,
                                generation_mw: 0.0,
                                time_in_state: 1,
                            },
                        },
                    ],
                },
            ],
            turbine_type: TurbineType::Francis,
            volume_level_table: None,
            tailrace_coefficients: None,
        }],
        pumping_plants: vec![],
        renewable_plants: vec![],
        inflow_history: vec![],
    }
}

fn case_24_barras() -> System {
    let case = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/24Barras");
    labdessem_io::read_study_from_path(case).expect("24Barras should be readable")
}

/// 24Barras (48 periods, four chained hydro plants with 4/2/3/8 units, three thermal plants, two
/// submarkets) extended so that every term builder runs on entries past the first one: renewables,
/// two pumping plants, diversions, one operational limit per variable kind and, with `fpha`, FPHA
/// segments instead of productivity rows.
fn rich_system(fpha: bool) -> System {
    let mut system = case_24_barras();
    let periods = system.horizon.periods;
    let thermal_submarket = system.thermal_plants[0].submarket_id;
    let hydro_submarket = system.hydro_plants[0].submarket_id;
    let bus_of = |submarket_id: SubmarketId| {
        system
            .buses
            .iter()
            .find(|bus| bus.submarket_id == submarket_id)
            .expect("every submarket has a bus")
            .id
    };
    let (thermal_bus, hydro_bus) = (bus_of(thermal_submarket), bus_of(hydro_submarket));
    let hydro_ids: Vec<HydroPlantId> = system.hydro_plants.iter().map(|plant| plant.id).collect();
    let hydro_targets: Vec<(OperationalLimitTarget, String)> = system
        .hydro_plants
        .iter()
        .map(|plant| {
            (
                OperationalLimitTarget::HydroPlant(plant.id),
                plant.name.clone(),
            )
        })
        .collect();
    let thermal_target = (
        OperationalLimitTarget::ThermalPlant(system.thermal_plants[2].id),
        system.thermal_plants[2].name.clone(),
    );

    system.fpha_enabled = fpha;
    if fpha {
        for plant in &mut system.hydro_plants {
            plant.fpha_segments = computed_fpha_segments();
        }
    }
    system.ton_residual_enabled = true;
    system.residual_costs = vec![labdessem_core::system::ResidualCost {
        submarket_id: thermal_submarket,
        cmo_per_mwh: 50.0,
    }];

    for (k, (submarket_id, bus_id)) in [
        (thermal_submarket, thermal_bus),
        (hydro_submarket, hydro_bus),
    ]
    .into_iter()
    .enumerate()
    {
        system.renewable_plants.push(RenewablePlant {
            id: RenewablePlantId(k + 1),
            name: format!("REN-{k}"),
            submarket_id,
            bus_id,
            available_generation_mw: vec![5.0 + k as f64; periods],
        });
        system.pumping_plants.push(PumpingPlant {
            id: PumpingPlantId(k + 1),
            name: format!("USIE-{k}"),
            submarket_id,
            bus_id,
            downstream_hydro_id: hydro_ids[[1, 0][k]],
            upstream_hydro_id: hydro_ids[[3, 2][k]],
            min_pumping_hm3: 0.0,
            max_pumping_hm3: 5.0,
            specific_consumption_mw_per_m3s: 0.5 + 0.25 * k as f64,
        });
    }

    system.hydro_plants[1].diversion_plant_id = Some(hydro_ids[3]);
    system.hydro_plants[3].diversion_upstream_plant_ids = vec![hydro_ids[1]];
    system.hydro_plants[0].diversion_plant_id = Some(hydro_ids[2]);
    system.hydro_plants[2].diversion_upstream_plant_ids = vec![hydro_ids[0]];

    let limit = |(target, plant_name): (OperationalLimitTarget, String), variable, start_period| {
        OperationalLimit {
            target,
            plant_name,
            variable,
            start_period,
            end_period: start_period + 3,
            lower_bound: Some(1.0),
            upper_bound: Some(9.0),
        }
    };
    system.operational_limits = vec![
        limit(thermal_target, OperationalLimitVariable::Generation, 5),
        limit(
            hydro_targets[3].clone(),
            OperationalLimitVariable::Generation,
            7,
        ),
        limit(
            hydro_targets[1].clone(),
            OperationalLimitVariable::Spillage,
            9,
        ),
        limit(
            hydro_targets[2].clone(),
            OperationalLimitVariable::Volume,
            11,
        ),
        limit(
            hydro_targets[1].clone(),
            OperationalLimitVariable::Turbining,
            13,
        ),
        limit(
            hydro_targets[3].clone(),
            OperationalLimitVariable::Defluence,
            15,
        ),
        limit(
            hydro_targets[2].clone(),
            OperationalLimitVariable::Diversion,
            17,
        ),
        limit(
            (
                OperationalLimitTarget::PumpingPlant(PumpingPlantId(2)),
                "USIE-1".into(),
            ),
            OperationalLimitVariable::Pumping,
            19,
        ),
    ];
    system
}

fn hydro_units(plant: &HydroPlant) -> impl Iterator<Item = (&str, &str)> {
    plant.groups.iter().flat_map(|group| {
        group
            .units
            .iter()
            .map(move |unit| (group.name.as_str(), unit.name.as_str()))
    })
}

fn interchange_name(from: &str, to: &str, period: usize) -> String {
    format!("interchange[from={from},to={to},t={}]", period + 1)
}

fn limit_label(variable: OperationalLimitVariable) -> &'static str {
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

/// The terms a row must carry, derived from the entities and the row name alone, with variables
/// spelled by `names` instead of by `VarRef`.
fn expected_row_terms(
    system: &System,
    kind: &str,
    fields: &BTreeMap<&str, &str>,
    period: usize,
) -> Vec<(String, f64)> {
    let flow_conversion = system.horizon.period_duration_hours * 0.0036;
    let hydro_named = |name: &str| {
        system
            .hydro_plants
            .iter()
            .find(|plant| plant.name == name)
            .expect("row names an existing hydro plant")
    };
    let hydro_with_id = |id: HydroPlantId| {
        system
            .hydro_plants
            .iter()
            .find(|plant| plant.id == id)
            .expect("plant id exists")
    };
    let generation = |plant: &HydroPlant, coefficient: f64| -> Vec<(String, f64)> {
        hydro_units(plant)
            .map(|(group, unit)| {
                (
                    names::hydro_generation_name(&plant.name, group, unit, period),
                    coefficient,
                )
            })
            .collect()
    };
    let turbining = |plant: &HydroPlant, coefficient: f64| -> Vec<(String, f64)> {
        hydro_units(plant)
            .map(|(group, unit)| {
                (
                    names::hydro_turbining_name(&plant.name, group, unit, period),
                    coefficient,
                )
            })
            .collect()
    };
    let spillage = |plant: &HydroPlant| names::hydro_spillage_name(&plant.name, period);
    let diversion = |plant: &HydroPlant| names::hydro_diversion_name(&plant.name, period);

    match kind {
        "demand_balance" => {
            let submarket = system
                .submarkets
                .iter()
                .find(|submarket| submarket.name == fields["submarket"])
                .expect("row names an existing submarket");
            let mut terms = Vec::new();
            for plant in system
                .thermal_plants
                .iter()
                .filter(|plant| plant.submarket_id == submarket.id)
            {
                for unit in &plant.units {
                    terms.push((
                        names::thermal_generation_name(&plant.name, &unit.name, period),
                        1.0,
                    ));
                }
            }
            for plant in system
                .hydro_plants
                .iter()
                .filter(|plant| plant.submarket_id == submarket.id)
            {
                terms.extend(generation(plant, 1.0));
            }
            for plant in system
                .renewable_plants
                .iter()
                .filter(|plant| plant.submarket_id == submarket.id)
            {
                terms.push((names::renewable_generation_name(&plant.name, period), 1.0));
            }
            for other in system
                .submarkets
                .iter()
                .filter(|other| other.id != submarket.id)
            {
                terms.push((interchange_name(&other.name, &submarket.name, period), 1.0));
                terms.push((interchange_name(&submarket.name, &other.name, period), -1.0));
            }
            for plant in system
                .pumping_plants
                .iter()
                .filter(|plant| plant.submarket_id == submarket.id)
            {
                terms.push((
                    names::pumping_name(&plant.name, period),
                    -(plant.specific_consumption_mw_per_m3s / flow_conversion),
                ));
            }
            terms
        }
        "interchange_limit" => {
            vec![(interchange_name(fields["from"], fields["to"], period), 1.0)]
        }
        "hydro_balance" => {
            let plant = hydro_named(fields["p"]);
            let mut terms = vec![
                (names::hydro_volume_name(&plant.name, period + 1), 1.0),
                (names::hydro_volume_name(&plant.name, period), -1.0),
                (spillage(plant), 1.0),
                (diversion(plant), 1.0),
            ];
            terms.extend(turbining(plant, 1.0));
            for upstream in plant.upstream_plant_ids.iter().map(|id| hydro_with_id(*id)) {
                terms.extend(turbining(upstream, -1.0));
                terms.push((spillage(upstream), -1.0));
            }
            for upstream in plant
                .diversion_upstream_plant_ids
                .iter()
                .map(|id| hydro_with_id(*id))
            {
                terms.push((diversion(upstream), -1.0));
            }
            for pumping in &system.pumping_plants {
                let var = names::pumping_name(&pumping.name, period);
                if pumping.downstream_hydro_id == plant.id {
                    terms.push((var.clone(), 1.0));
                }
                if pumping.upstream_hydro_id == plant.id {
                    terms.push((var, -1.0));
                }
            }
            terms
        }
        "hydro_turbining_upper" | "hydro_turbining_lower" => vec![(
            names::hydro_turbining_name(fields["p"], fields["g"], fields["u"], period),
            1.0,
        )],
        "hydro_spillage_nonnegative" => vec![(spillage(hydro_named(fields["p"])), 1.0)],
        "hydro_fpha" => {
            let plant = hydro_named(fields["p"]);
            let segment = plant
                .fpha_segments
                .iter()
                .find(|segment| segment.segment.to_string() == fields["seg"])
                .expect("row names an existing segment");
            let half_volume = 0.5 * segment.correction_factor * segment.volume_coefficient;
            let mut terms = generation(plant, 1.0);
            terms.extend(turbining(
                plant,
                -(segment.correction_factor * segment.turbining_coefficient / flow_conversion),
            ));
            if period > 0 {
                terms.push((names::hydro_volume_name(&plant.name, period), -half_volume));
            }
            terms.push((
                names::hydro_volume_name(&plant.name, period + 1),
                -half_volume,
            ));
            terms.push((
                spillage(plant),
                -(segment.correction_factor * segment.lateral_flow_coefficient / flow_conversion),
            ));
            terms
        }
        "hydro_generation_turbining_coupling" => {
            let plant = hydro_named(fields["p"]);
            let max_productivity = plant
                .fpha_segments
                .iter()
                .map(|segment| {
                    segment.correction_factor * segment.turbining_coefficient / flow_conversion
                })
                .filter(|value| value.is_finite() && *value > 0.0)
                .fold(0.0, f64::max);
            vec![
                (
                    names::hydro_generation_name(fields["p"], fields["g"], fields["u"], period),
                    1.0,
                ),
                (
                    names::hydro_turbining_name(fields["p"], fields["g"], fields["u"], period),
                    -max_productivity,
                ),
            ]
        }
        "hydro_productivity" => {
            let plant = hydro_named(fields["p"]);
            let mut terms = generation(plant, 1.0);
            terms.extend(turbining(
                plant,
                -(plant.specific_productivity_mw_per_m3s / flow_conversion),
            ));
            terms
        }
        "engmax" => turbining(hydro_named(fields["p"]), 1.0),
        "operational_limit_lower" | "operational_limit_upper" => {
            let limit = system
                .operational_limits
                .iter()
                .find(|limit| {
                    limit.plant_name == fields["p"] && limit_label(limit.variable) == fields["var"]
                })
                .expect("row comes from an existing limit");
            let name = fields["p"];
            match (limit.target, limit.variable) {
                (OperationalLimitTarget::ThermalPlant(_), OperationalLimitVariable::Generation) => {
                    system
                        .thermal_plants
                        .iter()
                        .find(|plant| plant.name == name)
                        .expect("thermal plant exists")
                        .units
                        .iter()
                        .map(|unit| {
                            (
                                names::thermal_generation_name(name, &unit.name, period),
                                1.0,
                            )
                        })
                        .collect()
                }
                (OperationalLimitTarget::HydroPlant(_), OperationalLimitVariable::Generation) => {
                    generation(hydro_named(name), 1.0)
                }
                (_, OperationalLimitVariable::Spillage) => {
                    vec![(spillage(hydro_named(name)), 1.0)]
                }
                (_, OperationalLimitVariable::Volume) => {
                    vec![(names::hydro_volume_name(name, period + 1), 1.0)]
                }
                (_, OperationalLimitVariable::Turbining) => turbining(hydro_named(name), 1.0),
                (_, OperationalLimitVariable::Defluence) => {
                    let plant = hydro_named(name);
                    let mut terms = turbining(plant, 1.0);
                    terms.push((spillage(plant), 1.0));
                    terms
                }
                (_, OperationalLimitVariable::Diversion) => {
                    vec![(diversion(hydro_named(name)), 1.0)]
                }
                (_, OperationalLimitVariable::Pumping) => {
                    vec![(names::pumping_name(name, period), 1.0)]
                }
                (_, OperationalLimitVariable::Generation) => {
                    unreachable!("generation limits target a thermal or hydro plant")
                }
            }
        }
        _ => unreachable!("no oracle for row kind {kind}"),
    }
}

fn assert_rows_name_their_variables(fpha: bool) {
    let system = rich_system(fpha);
    let mut model = Model::from_system(&system, SolveMode::LinearProgramming);
    let mut bounds = MaxSwallowingBounds::new(system.hydro_plants.len() * system.horizon.periods);
    for plant_idx in 0..system.hydro_plants.len() {
        for period in 0..system.horizon.periods {
            bounds.set(plant_idx, period, 100.0);
        }
    }
    model
        .constraints
        .extend_with_max_swallowing(&system, &model.indexing, &bounds)
        .expect("every plant and period has a bound");

    let mut active_cuts = system.future_cost_cuts.iter().filter(|cut| cut.is_active);
    let mut seen = BTreeSet::new();
    for row in &model.constraints.linear_constraints {
        let name = row_name(&model, &system, row.row).expect("every model row has a name");
        let Some((kind, body)) = name.split_once('[') else {
            continue;
        };
        let fields: BTreeMap<&str, &str> = body
            .trim_end_matches(']')
            .split(',')
            .map(|field| field.split_once('=').expect("row fields are key=value"))
            .collect();
        let expected = if kind == "future_cost_cut" {
            let cut = active_cuts.next().expect("one row per active cut");
            let mut terms = vec![("future_cost".to_string(), 1.0)];
            for (plant, coefficient) in system.hydro_plants.iter().zip(&cut.coefficients) {
                if coefficient.abs() > 1e-12 {
                    terms.push((
                        names::hydro_volume_name(&plant.name, system.horizon.periods),
                        -coefficient,
                    ));
                }
            }
            terms
        } else {
            let period = fields["t"].parse::<usize>().expect("t is a number") - 1;
            expected_row_terms(&system, kind, &fields, period)
        };
        seen.insert(match fields.get("var") {
            Some(label) => format!("{kind}:{label}"),
            None => kind.to_string(),
        });

        let bits = |terms: &[(String, f64)]| {
            let mut bits: Vec<(String, u64)> = terms
                .iter()
                .map(|(name, coefficient)| (name.clone(), coefficient.to_bits()))
                .collect();
            bits.sort();
            bits
        };
        let actual: Vec<(String, f64)> = row
            .terms
            .iter()
            .map(|term| (term_name(&model, &system, term), term.coefficient))
            .collect();
        assert_eq!(bits(&actual), bits(&expected), "terms of {name}");
    }
    assert!(active_cuts.next().is_none(), "one row per active cut");

    let mut kinds = vec![
        "demand_balance",
        "hydro_balance",
        "interchange_limit",
        "hydro_turbining_upper",
        "hydro_turbining_lower",
        "hydro_spillage_nonnegative",
        "future_cost_cut",
        "engmax",
    ];
    kinds.extend(if fpha {
        vec!["hydro_fpha", "hydro_generation_turbining_coupling"]
    } else {
        vec!["hydro_productivity"]
    });
    for kind in kinds {
        assert!(seen.contains(kind), "no {kind} row was checked");
    }
    for label in ["GER", "VERT", "VOL", "DEFLU", "TURB", "QDES", "QBOM"] {
        for bound in ["lower", "upper"] {
            let key = format!("operational_limit_{bound}:{label}");
            assert!(seen.contains(&key), "no {key} row was checked");
        }
    }
}

#[test]
fn constraint_terms_name_the_variables_of_their_row_with_productivity() {
    assert_rows_name_their_variables(false);
}

#[test]
fn constraint_terms_name_the_variables_of_their_row_with_fpha() {
    assert_rows_name_their_variables(true);
}

#[test]
fn objective_terms_name_the_variables_they_price() {
    let system = rich_system(false);
    let model = Model::from_system(&system, SolveMode::MixedIntegerLinearProgramming);
    let hours = system.horizon.period_duration_hours;
    let horizon = system.horizon.periods;

    // name -> (first coefficient when it is checked, number of terms on that variable)
    let mut expected: BTreeMap<String, (Option<f64>, usize)> = BTreeMap::new();
    for plant in &system.thermal_plants {
        for unit in &plant.units {
            for period in 0..horizon {
                let name = |f: fn(&str, &str, usize) -> String| f(&plant.name, &unit.name, period);
                expected.insert(
                    name(names::thermal_generation_name),
                    (Some(unit.variable_cost_per_mwh * hours), 1),
                );
                expected.insert(
                    name(names::thermal_startup_name),
                    (Some(unit.startup_cost), 2),
                );
                expected.insert(
                    name(names::thermal_shutdown_name),
                    (Some(unit.shutdown_cost), 1),
                );
                if period + 1 == horizon {
                    expected.insert(name(names::thermal_commitment_name), (None, 1));
                }
            }
        }
    }
    for plant in &system.hydro_plants {
        for period in 0..horizon {
            expected.insert(
                names::hydro_spillage_name(&plant.name, period),
                (Some(plant.spillage_cost_per_hm3), 1),
            );
            for (group, unit) in hydro_units(plant) {
                expected.insert(
                    names::hydro_turbining_name(&plant.name, group, unit, period),
                    (Some(plant.turbining_cost_per_hm3), 1),
                );
            }
        }
    }
    for limit in &system.interchange_limits {
        let name_of = |id| {
            &system
                .submarkets
                .iter()
                .find(|submarket| submarket.id == id)
                .expect("limit names an existing submarket")
                .name
        };
        for period in 0..horizon {
            expected.insert(
                interchange_name(
                    name_of(limit.from_submarket_id),
                    name_of(limit.to_submarket_id),
                    period,
                ),
                (Some(limit.penalty_cost_per_mwh * hours), 1),
            );
        }
    }
    expected.insert("future_cost".into(), (Some(1.0), 1));

    let mut actual: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    for term in &model.objective.terms {
        actual
            .entry(var_name(&model, &system, term.var))
            .or_default()
            .push(term.coefficient);
    }
    for (name, coefficients) in &actual {
        assert!(
            expected.contains_key(name),
            "{name} is priced but not expected"
        );
        let (first, count) = &expected[name];
        assert_eq!(coefficients.len(), *count, "term count of {name}");
        if let Some(first) = first {
            assert_eq!(coefficients[0].to_bits(), first.to_bits(), "cost of {name}");
        }
    }
    let unpriced: Vec<&String> = expected
        .keys()
        .filter(|name| !actual.contains_key(name.as_str()))
        .take(5)
        .collect();
    assert!(unpriced.is_empty(), "expected but not priced: {unpriced:?}");
}

/// Every row family the model builds, in the commitment mode that adds the UC rows: UCT and UCH on,
/// one thermal unit that starts on and one that starts off with time left in the state, and max
/// swallowing rows. `FlowCut` rows are added by the simulation and are checked there.
fn model_with_every_row_family(fpha: bool) -> (System, Model) {
    let mut system = rich_system(fpha);
    system.thermal_unit_commitment_enabled = true;
    system.hydro_unit_commitment_enabled = true;
    let starts_on = &mut system.thermal_plants[0].units[0];
    starts_on.min_up_time = 3;
    starts_on.initial_condition.is_on = true;
    starts_on.initial_condition.time_in_state = 1;
    let starts_off = &mut system.thermal_plants[1].units[0];
    starts_off.min_down_time = 2;
    starts_off.initial_condition.is_on = false;
    starts_off.initial_condition.time_in_state = 0;

    let mut model = Model::from_system(&system, SolveMode::MixedIntegerLinearProgramming);
    let mut bounds = MaxSwallowingBounds::new(system.hydro_plants.len() * system.horizon.periods);
    for plant_idx in 0..system.hydro_plants.len() {
        for period in 0..system.horizon.periods {
            bounds.set(plant_idx, period, 100.0);
        }
    }
    model
        .constraints
        .extend_with_max_swallowing(&system, &model.indexing, &bounds)
        .expect("every plant and period has a bound");
    (system, model)
}

/// The independent oracle: the prefix of each row name and the family it belongs to.
const ROW_NAME_PREFIXES: [(&str, RowFamily); 27] = [
    ("demand_balance[", RowFamily::DemandBalance),
    ("hydro_balance[", RowFamily::HydroBalance),
    ("interchange_limit[", RowFamily::InterchangeLimit),
    ("hydro_turbining_upper[", RowFamily::HydroTurbiningLimit),
    ("hydro_turbining_lower[", RowFamily::HydroTurbiningLimit),
    (
        "hydro_spillage_nonnegative[",
        RowFamily::HydroSpillageNonnegative,
    ),
    ("hydro_fpha[", RowFamily::HydroFpha),
    (
        "hydro_generation_turbining_coupling[",
        RowFamily::HydroGenerationTurbiningCoupling,
    ),
    ("hydro_productivity[", RowFamily::HydroProductivity),
    ("future_cost_cut[", RowFamily::FutureCostCut),
    ("operational_limit_lower[", RowFamily::OperationalLimit),
    ("operational_limit_upper[", RowFamily::OperationalLimit),
    ("thermal_initial_on_fix[", RowFamily::ThermalInitialStateFix),
    (
        "thermal_initial_off_fix[",
        RowFamily::ThermalInitialStateFix,
    ),
    ("thermal_min_up[", RowFamily::ThermalMinUp),
    ("thermal_min_down[", RowFamily::ThermalMinDown),
    ("thermal_transition[", RowFamily::ThermalTransition),
    (
        "thermal_startup_shutdown_exclusive[",
        RowFamily::ThermalStartupShutdownExclusive,
    ),
    ("thermal_ramp_lower[", RowFamily::ThermalRamp),
    ("thermal_ramp_upper[", RowFamily::ThermalRamp),
    ("channeling_hydro_upper[", RowFamily::HydroChanneling),
    ("channeling_hydro_lower[", RowFamily::HydroChanneling),
    (
        "__network_flow_cuts_marker__",
        RowFamily::NetworkFlowCutsMarker,
    ),
    ("unit_commitment", RowFamily::UnitCommitmentMarker),
    ("engmax[", RowFamily::MaxSwallowing),
    ("flow_cut_upper[", RowFamily::FlowCut),
    ("flow_cut_lower[", RowFamily::FlowCut),
];

#[test]
fn row_families_match_name_prefixes() {
    let mut covered = BTreeSet::new();
    for fpha in [true, false] {
        let (system, model) = model_with_every_row_family(fpha);
        let rows = &model.constraints.linear_constraints;

        let expected: Vec<RowFamily> = rows
            .iter()
            .map(|row| {
                let name = row_name(&model, &system, row.row).expect("every model row has a name");
                let mut matching = ROW_NAME_PREFIXES
                    .iter()
                    .filter(|(prefix, _)| name.starts_with(prefix));
                let (_, family) = matching.next().expect("the row name has a listed prefix");
                assert!(matching.next().is_none(), "{name} has two prefixes");
                *family
            })
            .collect();
        for (row, family) in rows.iter().zip(&expected) {
            assert_eq!(row.row.family(), *family, "{:?}", row.row);
        }

        let layout = RowLayout::from_constraints(&model.constraints, system.horizon.periods)
            .expect("the model as built has a row layout");
        let mut previous_end = 0;
        for family in RowFamily::ALL {
            let positions: Vec<usize> = expected
                .iter()
                .enumerate()
                .filter(|(_, f)| **f == family)
                .map(|(position, _)| position)
                .collect();
            let (Some(&first), Some(&last)) = (positions.first(), positions.last()) else {
                assert_eq!(layout.range(family), 0..0, "{family:?} has no rows");
                continue;
            };
            assert_eq!(last - first + 1, positions.len(), "{family:?} is split");
            assert_eq!(layout.range(family), first..last + 1, "{family:?}");
            assert!(first >= previous_end, "{family:?} is out of order");
            previous_end = last + 1;
            covered.insert(family);
        }
        assert_eq!(layout.num_rows(), rows.len());
    }

    let missing: Vec<RowFamily> = RowFamily::ALL
        .into_iter()
        .filter(|family| *family != RowFamily::FlowCut && !covered.contains(family))
        .collect();
    assert_eq!(missing, [] as [RowFamily; 0], "families the fixture lacks");
}

#[test]
fn constraint_set_filters_return_the_rows_of_their_name_prefixes() {
    type Filter = fn(&constraints::ConstraintSet) -> Vec<&constraints::LinearConstraint>;
    let filters: [(&str, Filter, &[&str]); 14] = [
        (
            "demand_balance",
            constraints::ConstraintSet::demand_balance,
            &["demand_balance["],
        ),
        (
            "channeling",
            constraints::ConstraintSet::channeling,
            &["channeling_"],
        ),
        (
            "thermal_min_up_down",
            constraints::ConstraintSet::thermal_min_up_down,
            &["thermal_min_up[", "thermal_min_down[", "thermal_initial_"],
        ),
        (
            "thermal_ramps",
            constraints::ConstraintSet::thermal_ramps,
            &[
                "thermal_transition[",
                "thermal_startup_shutdown_exclusive[",
                "thermal_ramp_",
            ],
        ),
        (
            "hydro_balance",
            constraints::ConstraintSet::hydro_balance,
            &["hydro_balance["],
        ),
        (
            "interchange_limits",
            constraints::ConstraintSet::interchange_limits,
            &["interchange_limit["],
        ),
        (
            "hydro_turbining_limits",
            constraints::ConstraintSet::hydro_turbining_limits,
            &["hydro_turbining_"],
        ),
        (
            "hydro_spillage_nonnegativity",
            constraints::ConstraintSet::hydro_spillage_nonnegativity,
            &["hydro_spillage_nonnegative["],
        ),
        (
            "hydro_fpha",
            constraints::ConstraintSet::hydro_fpha,
            &["hydro_fpha["],
        ),
        (
            "hydro_generation_turbining_coupling",
            constraints::ConstraintSet::hydro_generation_turbining_coupling,
            &["hydro_generation_turbining_coupling["],
        ),
        (
            "hydro_productivity",
            constraints::ConstraintSet::hydro_productivity,
            &["hydro_productivity["],
        ),
        (
            "future_cost",
            constraints::ConstraintSet::future_cost,
            &["future_cost_cut["],
        ),
        (
            "operational_limits",
            constraints::ConstraintSet::operational_limits,
            &["operational_limit_"],
        ),
        (
            "max_swallowing",
            constraints::ConstraintSet::max_swallowing,
            &["engmax["],
        ),
    ];

    let mut non_empty = BTreeSet::new();
    for fpha in [true, false] {
        let (system, model) = model_with_every_row_family(fpha);
        let name_of = |row: &constraints::LinearConstraint| {
            row_name(&model, &system, row.row).expect("every model row has a name")
        };
        for (label, filter, prefixes) in &filters {
            let expected: Vec<String> = model
                .constraints
                .linear_constraints
                .iter()
                .map(name_of)
                .filter(|name| prefixes.iter().any(|prefix| name.starts_with(prefix)))
                .collect();
            let actual: Vec<String> = filter(&model.constraints)
                .into_iter()
                .map(name_of)
                .collect();
            assert_eq!(actual, expected, "{label} with fpha {fpha}");
            if !actual.is_empty() {
                non_empty.insert(*label);
            }
        }
    }
    assert_eq!(non_empty.len(), filters.len(), "a filter saw no row");
}

fn side_label(side: BoundSide) -> &'static str {
    match side {
        BoundSide::Lower => "lower",
        BoundSide::Upper => "upper",
    }
}

/// The name a row must carry, spelled from its `RowRef` and the entities alone.
fn name_of_row_ref(system: &System, model: &Model, row: RowRef) -> String {
    let indexing = &model.indexing;
    let hydro_plant =
        |plant: u32| &system.hydro_plants[indexing.hydro_plant_entries[plant as usize].plant_idx];
    let hydro_unit = |unit: u32| {
        let entry = &indexing.hydro_unit_entries[unit as usize];
        let plant = &system.hydro_plants[entry.plant_idx];
        let group = &plant.groups[entry.group_idx];
        format!(
            "p={},g={},u={}",
            plant.name, group.name, group.units[entry.unit_idx].name
        )
    };
    let thermal_unit = |unit: usize| {
        let entry = &indexing.thermal_unit_entries[unit];
        let plant = &system.thermal_plants[entry.plant_idx];
        format!("p={},u={}", plant.name, plant.units[entry.unit_idx].name)
    };

    match row {
        RowRef::DemandBalance { submarket, period } => format!(
            "demand_balance[submarket={},t={}]",
            system.submarkets[submarket as usize].name,
            period + 1
        ),
        RowRef::HydroBalance { plant, period } => {
            format!(
                "hydro_balance[p={},t={}]",
                hydro_plant(plant).name,
                period + 1
            )
        }
        RowRef::InterchangeLimit { entry } => {
            let entry = &indexing.interchange_entries[entry as usize];
            format!(
                "interchange_limit[from={},to={},t={}]",
                system.submarkets[entry.from_submarket_idx].name,
                system.submarkets[entry.to_submarket_idx].name,
                entry.period + 1
            )
        }
        RowRef::HydroTurbiningLimit { unit, period, side } => format!(
            "hydro_turbining_{}[{},t={}]",
            side_label(side),
            hydro_unit(unit),
            period + 1
        ),
        RowRef::HydroSpillageNonnegative { plant, period } => format!(
            "hydro_spillage_nonnegative[p={},t={}]",
            hydro_plant(plant).name,
            period + 1
        ),
        RowRef::HydroFpha {
            plant,
            segment,
            period,
        } => format!(
            "hydro_fpha[p={},seg={segment},t={}]",
            hydro_plant(plant).name,
            period + 1
        ),
        RowRef::HydroGenerationTurbiningCoupling { unit, period } => format!(
            "hydro_generation_turbining_coupling[{},t={}]",
            hydro_unit(unit),
            period + 1
        ),
        RowRef::HydroProductivity { plant, period } => format!(
            "hydro_productivity[p={},t={}]",
            hydro_plant(plant).name,
            period + 1
        ),
        RowRef::FutureCostCut { cut } => {
            let cut = &system.future_cost_cuts[cut as usize];
            format!("future_cost_cut[stage={},cut={}]", cut.stage_id, cut.cut_id)
        }
        RowRef::OperationalLimit {
            limit,
            period,
            side,
        } => {
            let limit = &system.operational_limits[limit as usize];
            format!(
                "operational_limit_{}[p={},var={},t={}]",
                side_label(side),
                limit.plant_name,
                limit_label(limit.variable),
                period + 1
            )
        }
        RowRef::Uc(uc) => {
            let (prefix, unit) = match uc.kind {
                UcRowKind::ThermalInitialOnFix => {
                    ("thermal_initial_on_fix", thermal_unit(uc.unit()))
                }
                UcRowKind::ThermalInitialOffFix => {
                    ("thermal_initial_off_fix", thermal_unit(uc.unit()))
                }
                UcRowKind::ThermalMinUp => ("thermal_min_up", thermal_unit(uc.unit())),
                UcRowKind::ThermalMinDown => ("thermal_min_down", thermal_unit(uc.unit())),
                UcRowKind::ThermalTransition => ("thermal_transition", thermal_unit(uc.unit())),
                UcRowKind::ThermalStartupShutdownExclusive => (
                    "thermal_startup_shutdown_exclusive",
                    thermal_unit(uc.unit()),
                ),
                UcRowKind::ThermalRampLower => ("thermal_ramp_lower", thermal_unit(uc.unit())),
                UcRowKind::ThermalRampUpper => ("thermal_ramp_upper", thermal_unit(uc.unit())),
                UcRowKind::HydroChannelingUpper => {
                    ("channeling_hydro_upper", hydro_unit(uc.unit() as u32))
                }
                UcRowKind::HydroChannelingLower => {
                    ("channeling_hydro_lower", hydro_unit(uc.unit() as u32))
                }
            };
            format!("{prefix}[{unit},t={}]", uc.period() + 1)
        }
        RowRef::NetworkFlowCutsMarker => "__network_flow_cuts_marker__".to_string(),
        RowRef::UnitCommitmentMarker => "unit_commitment".to_string(),
        RowRef::MaxSwallowing { plant, period } => format!(
            "engmax[p={},t={}]",
            system.hydro_plants[plant as usize].name,
            period + 1
        ),
        RowRef::FlowCut { .. } => unreachable!("the model crate builds no flow cut"),
    }
}

#[test]
fn row_refs_spell_the_names_of_their_rows() {
    for fpha in [true, false] {
        let (system, model) = model_with_every_row_family(fpha);
        for row in &model.constraints.linear_constraints {
            assert_eq!(
                Some(name_of_row_ref(&system, &model, row.row)),
                row_name(&model, &system, row.row),
                "{:?}",
                row.row
            );
        }
    }
}
