//! Summary and auxiliary result writers.

use std::{
    collections::HashMap,
    io::{self, Write},
    path::Path,
};

use labdessem_core::ids::SubmarketId;
use labdessem_core::system::System;
use labdessem_model::names::demand_balance_constraint_name;

use crate::error::IoError;
use crate::output::{
    OutputFile,
    common::{write_atomic, write_csv_header},
    helpers::{average_internal_values, original_period_internal_indices},
};

/// Write marginal operating cost (CMO) results to CSV.
///
/// When `cmo_values` is provided (network enabled), includes a CMO column with the
/// demand-weighted average CMB. When None, CMO column equals PiDemanda.
pub fn write_cmosist_csv(
    system: &System,
    constraint_duals: &HashMap<String, f64>,
    cmo_values: Option<&HashMap<(SubmarketId, usize), f64>>,
    output_dir: &Path,
) -> Result<(), IoError> {
    let path = output_dir.join(OutputFile::Cmosist.file_name());
    write_atomic(&path, |writer| {
        write_cmosist_rows(writer, system, constraint_duals, cmo_values)
    })
}

fn write_cmosist_rows<W: Write>(
    writer: &mut W,
    system: &System,
    constraint_duals: &HashMap<String, f64>,
    cmo_values: Option<&HashMap<(SubmarketId, usize), f64>>,
) -> io::Result<()> {
    write_csv_header(
        writer,
        "Periodo;Submercado;PiDemanda;CMO",
        &[
            ("Periodo", "periodo do horizonte de estudo"),
            ("Submercado", "nome do submercado"),
            (
                "PiDemanda",
                "dual da restricao de atendimento a demanda no LP-CALC-CMO em R$/MWh",
            ),
            (
                "CMO",
                "custo marginal de operacao do submercado em R$/MWh (media ponderada dos CMBs quando rede=1, igual a PiDemanda quando rede=0)",
            ),
        ],
    )?;

    for original_period in 1..=system.horizon.original_periods {
        let internal_periods = original_period_internal_indices(system, original_period);
        for submarket in &system.submarkets {
            let pi_demand = average_internal_values(system, &internal_periods, |period| {
                let constraint_name = demand_balance_constraint_name(&submarket.name, period);
                let raw_pi_demand = constraint_duals
                    .get(&constraint_name)
                    .copied()
                    .unwrap_or(0.0);
                raw_pi_demand / system.horizon.period_duration_hours
            });

            // CMO: use provided values if available, otherwise equals PiDemanda
            let cmo = match cmo_values {
                Some(values) => average_internal_values(system, &internal_periods, |period| {
                    values
                        .get(&(submarket.id, period))
                        .copied()
                        .unwrap_or(pi_demand)
                }),
                None => pi_demand,
            };

            writeln!(
                writer,
                "{};{};{:.6};{:.6}",
                original_period, submarket.name, pi_demand, cmo
            )?;
        }
    }

    Ok(())
}

/// Write future cost function economic data to CSV.
pub fn write_future_cost_eco_csv(system: &System, output_dir: &Path) -> Result<(), IoError> {
    let path = output_dir.join(OutputFile::FutureCostEco.file_name());
    write_atomic(&path, |writer| write_future_cost_eco_rows(writer, system))
}

fn write_future_cost_eco_rows<W: Write>(writer: &mut W, system: &System) -> io::Result<()> {
    write_csv_header(
        writer,
        "Estagio;Corte;Slot;Iteracao;ForwardPass;Ativo;CodigoUsina;Usina;CoefLinear;CoefAngular",
        &[
            (
                "Estagio",
                "estagio do arquivo binario da funcao de custo futuro",
            ),
            ("Corte", "identificador unico do corte"),
            ("Slot", "slot do corte na politica"),
            ("Iteracao", "iteracao que gerou o corte"),
            ("ForwardPass", "indice do forward pass que gerou o corte"),
            ("Ativo", "indica se o corte estava ativo na politica"),
            ("CodigoUsina", "codigo da usina hidreletrica"),
            ("Usina", "nome da usina hidreletrica"),
            ("CoefLinear", "coeficiente linear comum do corte"),
            ("CoefAngular", "coeficiente angular da usina no corte"),
        ],
    )?;

    for cut in &system.future_cost_cuts {
        for (plant_idx, plant) in system.hydro_plants.iter().enumerate() {
            let coefficient = cut.coefficients.get(plant_idx).copied().unwrap_or(0.0);
            writeln!(
                writer,
                "{};{};{};{};{};{};{};{};{:.6};{:.6}",
                cut.stage_id,
                cut.cut_id,
                cut.slot_index,
                cut.iteration,
                cut.forward_pass_index,
                if cut.is_active { "SIM" } else { "NAO" },
                plant.id.0,
                plant.name,
                cut.intercept,
                coefficient
            )?;
        }
    }

    Ok(())
}
