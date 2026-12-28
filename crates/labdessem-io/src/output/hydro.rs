//! Hydro plant result writer.

use std::collections::HashMap;
use std::io::{self, Write};
use std::path::Path;

use labdessem_core::entities::max_swallowing_bounds::MaxSwallowingBounds;
use labdessem_core::system::System;
use labdessem_model::names::{
    hydro_balance_constraint_name, hydro_commitment_name, hydro_diversion_name,
    hydro_generation_name, hydro_spillage_name, hydro_turbining_name, hydro_volume_name,
};

use crate::error::IoError;
use crate::output::{
    OutputFile, average_internal_values,
    common::{write_atomic, write_csv_header},
    hydro_generation_max_at_point_mw, hydro_pumping_out_hm3, hydro_upstream_inflow_hm3,
    original_period_duration_hours, original_period_internal_indices, sum_internal_values,
    volume_hm3_to_flow_m3s,
};

/// Write hydro plant results to CSV.
///
/// `max_swallowing_bounds` fills `EngMaxHM3`/`EngMaxM3s` on the `99;99` rows; `None` (max
/// swallowing disabled) leaves both columns empty on every row (ADR-022).
pub fn write_hydro_csv(
    system: &System,
    variable_values: &HashMap<String, f64>,
    constraint_duals: &HashMap<String, f64>,
    output_dir: &Path,
    max_swallowing_bounds: Option<&MaxSwallowingBounds>,
) -> Result<(), IoError> {
    let aggregated_max_swallowing_hm3 = match max_swallowing_bounds {
        Some(bounds) => {
            let mut totals =
                Vec::with_capacity(system.hydro_plants.len() * system.horizon.original_periods);
            for (plant_idx, plant) in system.hydro_plants.iter().enumerate() {
                for original_period in 1..=system.horizon.original_periods {
                    let internal_periods =
                        original_period_internal_indices(system, original_period);
                    let total = internal_periods
                        .iter()
                        .map(|&period| {
                            bounds.get(plant_idx, period).ok_or_else(|| {
                                IoError::invalid_data(format!(
                                    "missing max swallowing bound for plant {} period {period}",
                                    plant.name
                                ))
                            })
                        })
                        .sum::<Result<f64, IoError>>()?;
                    totals.push(total);
                }
            }
            Some(totals)
        }
        None => None,
    };

    let path = output_dir.join(OutputFile::Hydro.file_name());
    write_atomic(&path, |writer| {
        write_hydro_rows(
            writer,
            system,
            variable_values,
            constraint_duals,
            aggregated_max_swallowing_hm3.as_deref(),
        )
    })
}

fn write_hydro_rows<W: Write>(
    writer: &mut W,
    system: &System,
    variable_values: &HashMap<String, f64>,
    constraint_duals: &HashMap<String, f64>,
    aggregated_max_swallowing_hm3: Option<&[f64]>,
) -> io::Result<()> {
    write_csv_header(
        writer,
        "Usina;Conjunto;Unidade;Periodo;VolumeHM3;VolumeUtilHM3;VolumeUtilMaxHM3;VolumeUtilPct;GeracaoMW;PmaxMW;GeracaoMaxPontoMW;StatusOn;StatusOff;TurbinamentoHM3;TurbinamentoM3s;TurbinamentoMaxHM3;TurbinamentoMaxM3s;EngMaxHM3;EngMaxM3s;VertimentoHM3;VertimentoM3s;DesvioHM3;DesvioM3s;AfluenciaM3s;AfluenciaHM3;RetiradaM3s;RetiradaHM3;BombeamentoHM3;BombeamentoM3s;Qmon;Vmon;PiBalHidr",
        &[
            ("Usina", "nome da usina hidreletrica"),
            (
                "Conjunto",
                "codigo do conjunto; 99 indica agregado da usina",
            ),
            ("Unidade", "codigo da unidade; 99 indica agregado da usina"),
            ("Periodo", "periodo do horizonte de estudo"),
            ("VolumeHM3", "volume armazenado em hm3"),
            ("VolumeUtilHM3", "volume util armazenado em hm3"),
            ("VolumeUtilMaxHM3", "volume util maximo da usina em hm3"),
            (
                "VolumeUtilPct",
                "volume util armazenado em percentual do volume util maximo",
            ),
            ("GeracaoMW", "geracao hidreletrica em MW"),
            (
                "PmaxMW",
                "potencia maxima cadastrada da unidade em MW; no agregado, soma das unidades",
            ),
            (
                "GeracaoMaxPontoMW",
                "capacidade maxima de geracao da usina com o volume do ponto de operacao",
            ),
            (
                "StatusOn",
                "fracao do periodo original em que a unidade ficou ligada",
            ),
            (
                "StatusOff",
                "fracao do periodo original em que a unidade ficou desligada",
            ),
            ("TurbinamentoHM3", "turbinamento no periodo em hm3"),
            ("TurbinamentoM3s", "turbinamento medio no periodo em m3/s"),
            (
                "TurbinamentoMaxHM3",
                "turbinamento maximo da unidade no periodo em hm3",
            ),
            (
                "TurbinamentoMaxM3s",
                "turbinamento maximo medio da unidade no periodo em m3/s",
            ),
            (
                "EngMaxHM3",
                "engolimento maximo da usina (MM eq. 9.34) em hm3, preenchido apenas na linha agregada 99;99 e vazio nas linhas de unidade e quando EngMax desabilitado; limite que construiu o modelo final do LP-CALC-CMO; valor bruto, pode exceder TurbinamentoMaxHM3; soma dos periodos internos do periodo original",
            ),
            (
                "EngMaxM3s",
                "engolimento maximo medio da usina (MM eq. 9.34) em m3/s, preenchido apenas na linha agregada 99;99 e vazio nas linhas de unidade e quando EngMax desabilitado; limite que construiu o modelo final do LP-CALC-CMO; valor bruto, pode exceder TurbinamentoMaxM3s; EngMaxHM3 convertido para m3/s pela duracao do periodo original",
            ),
            ("VertimentoHM3", "vertimento no periodo em hm3"),
            ("VertimentoM3s", "vertimento medio no periodo em m3/s"),
            ("DesvioHM3", "vazao desviada no periodo em hm3"),
            ("DesvioM3s", "vazao desviada media no periodo em m3/s"),
            ("AfluenciaM3s", "afluencia natural media no periodo em m3/s"),
            ("AfluenciaHM3", "afluencia natural no periodo em hm3"),
            (
                "RetiradaM3s",
                "retirada media para usos alternativos no periodo em m3/s",
            ),
            (
                "RetiradaHM3",
                "retirada para usos alternativos no periodo em hm3",
            ),
            (
                "BombeamentoHM3",
                "saida de agua por bombeamento no periodo em hm3",
            ),
            (
                "BombeamentoM3s",
                "saida media de agua por bombeamento no periodo em m3/s",
            ),
            (
                "Qmon",
                "entrada media de agua de montante no periodo em m3/s",
            ),
            ("Vmon", "entrada de agua de montante no periodo em hm3"),
            (
                "PiBalHidr",
                "dual do balanco hidrico no LP-CALC-CMO em R$/hm3",
            ),
        ],
    )?;

    for (plant_idx, plant) in system.hydro_plants.iter().enumerate() {
        for original_period in 1..=system.horizon.original_periods {
            let internal_periods = original_period_internal_indices(system, original_period);
            let period_duration_hours = original_period_duration_hours(system, original_period);
            let last_internal_period = internal_periods
                .last()
                .copied()
                .unwrap_or(original_period - 1);

            // Volume
            let volume = variable_values
                .get(&hydro_volume_name(
                    plant.name.as_str(),
                    last_internal_period + 1,
                ))
                .copied()
                .unwrap_or(0.0);
            let useful_volume_hm3 = volume - plant.reservoir.min_volume_hm3;
            let max_useful_volume_hm3 =
                plant.reservoir.max_volume_hm3 - plant.reservoir.min_volume_hm3;
            let useful_volume_pct = if max_useful_volume_hm3.abs() <= 1e-8 {
                0.0
            } else {
                100.0 * useful_volume_hm3 / max_useful_volume_hm3
            };

            // Spillage
            let spillage = sum_internal_values(&internal_periods, |period| {
                variable_values
                    .get(&hydro_spillage_name(plant.name.as_str(), period))
                    .copied()
                    .unwrap_or(0.0)
            });
            let spillage_m3s = volume_hm3_to_flow_m3s(spillage, period_duration_hours);

            // Diversion
            let diversion = sum_internal_values(&internal_periods, |period| {
                variable_values
                    .get(&hydro_diversion_name(plant.name.as_str(), period))
                    .copied()
                    .unwrap_or(0.0)
            });
            let diversion_m3s = volume_hm3_to_flow_m3s(diversion, period_duration_hours);

            // Inflow
            let inflow_hm3 =
                sum_internal_values(&internal_periods, |period| plant.natural_inflow_hm3[period]);
            let inflow_m3s = volume_hm3_to_flow_m3s(inflow_hm3, period_duration_hours);

            // Withdrawal
            let withdrawal_hm3 = sum_internal_values(&internal_periods, |period| {
                plant.water_withdrawal_hm3[period]
            });
            let withdrawal_m3s = volume_hm3_to_flow_m3s(withdrawal_hm3, period_duration_hours);

            // Pumping out
            let pumping_out_hm3 = sum_internal_values(&internal_periods, |period| {
                hydro_pumping_out_hm3(system, variable_values, plant.id, period)
            });
            let pumping_out_m3s = volume_hm3_to_flow_m3s(pumping_out_hm3, period_duration_hours);

            // Upstream inflow
            let upstream_inflow_hm3 = sum_internal_values(&internal_periods, |period| {
                hydro_upstream_inflow_hm3(system, variable_values, plant, period)
            });
            let upstream_inflow_m3s =
                volume_hm3_to_flow_m3s(upstream_inflow_hm3, period_duration_hours);

            // Dual
            let pi_bal_hidr = average_internal_values(system, &internal_periods, |period| {
                constraint_duals
                    .get(&hydro_balance_constraint_name(plant.name.as_str(), period))
                    .copied()
                    .unwrap_or(0.0)
            });

            // Plant-level aggregates
            let total_max_generation = plant
                .groups
                .iter()
                .flat_map(|group| group.units.iter())
                .map(|unit| unit.max_generation_mw)
                .sum::<f64>();
            let plant_generation_max_at_point =
                average_internal_values(system, &internal_periods, |period| {
                    hydro_generation_max_at_point_mw(
                        system,
                        variable_values,
                        plant,
                        period,
                        total_max_generation,
                    )
                });

            let mut total_generation = 0.0;
            let mut total_turbining = 0.0;
            let mut total_status_fraction = 0.0;
            let mut unit_count = 0usize;

            // Unit-level rows
            for group in &plant.groups {
                for unit in &group.units {
                    let generation = average_internal_values(system, &internal_periods, |period| {
                        variable_values
                            .get(&hydro_generation_name(
                                plant.name.as_str(),
                                group.name.as_str(),
                                unit.name.as_str(),
                                period,
                            ))
                            .copied()
                            .unwrap_or(0.0)
                    });
                    let status_on_fraction =
                        average_internal_values(system, &internal_periods, |period| {
                            let commitment_name = hydro_commitment_name(
                                plant.name.as_str(),
                                group.name.as_str(),
                                unit.name.as_str(),
                                period,
                            );
                            variable_values
                                .get(&commitment_name)
                                .copied()
                                .unwrap_or_else(|| {
                                    if variable_values
                                        .get(&hydro_generation_name(
                                            plant.name.as_str(),
                                            group.name.as_str(),
                                            unit.name.as_str(),
                                            period,
                                        ))
                                        .copied()
                                        .unwrap_or(0.0)
                                        .abs()
                                        > 1e-8
                                    {
                                        1.0
                                    } else {
                                        0.0
                                    }
                                })
                        });
                    let status_off_fraction = 1.0 - status_on_fraction;
                    let turbining = sum_internal_values(&internal_periods, |period| {
                        variable_values
                            .get(&hydro_turbining_name(
                                plant.name.as_str(),
                                group.name.as_str(),
                                unit.name.as_str(),
                                period,
                            ))
                            .copied()
                            .unwrap_or(0.0)
                    });
                    let unit_turbining_max_hm3 =
                        unit.max_turbining_hm3 * internal_periods.len() as f64;
                    let unit_turbining_max_m3s =
                        volume_hm3_to_flow_m3s(unit_turbining_max_hm3, period_duration_hours);
                    let turbining_m3s = volume_hm3_to_flow_m3s(turbining, period_duration_hours);

                    total_generation += generation;
                    total_turbining += turbining;
                    total_status_fraction += status_on_fraction;
                    unit_count += 1;

                    writeln!(
                        writer,
                        "{};{};{};{};{:.6};{:.6};{:.6};{:.6};{:.6};{:.6};;{:.6};{:.6};{:.6};{:.6};{:.6};{:.6};;;{:.6};{:.6};{:.6};{:.6};{:.6};{:.6};{:.6};{:.6};{:.6};{:.6};{:.6};{:.6};{:.6}",
                        plant.name,
                        group.id.0,
                        unit.id.0,
                        original_period,
                        volume,
                        useful_volume_hm3,
                        max_useful_volume_hm3,
                        useful_volume_pct,
                        generation,
                        unit.max_generation_mw,
                        status_on_fraction,
                        status_off_fraction,
                        turbining,
                        turbining_m3s,
                        unit_turbining_max_hm3,
                        unit_turbining_max_m3s,
                        spillage,
                        spillage_m3s,
                        diversion,
                        diversion_m3s,
                        inflow_m3s,
                        inflow_hm3,
                        withdrawal_m3s,
                        withdrawal_hm3,
                        pumping_out_hm3,
                        pumping_out_m3s,
                        upstream_inflow_m3s,
                        upstream_inflow_hm3,
                        pi_bal_hidr
                    )?;
                }
            }

            // Aggregate row (99;99)
            let total_turbining_m3s =
                volume_hm3_to_flow_m3s(total_turbining, period_duration_hours);
            let total_turbining_max_hm3 = plant
                .groups
                .iter()
                .flat_map(|group| group.units.iter())
                .map(|unit| unit.max_turbining_hm3)
                .sum::<f64>()
                * internal_periods.len() as f64;
            let total_turbining_max_m3s =
                volume_hm3_to_flow_m3s(total_turbining_max_hm3, period_duration_hours);
            let aggregate_status_on = if unit_count == 0 {
                0.0
            } else {
                total_status_fraction / unit_count as f64
            };
            let aggregate_status_off = 1.0 - aggregate_status_on;

            // Aggregate max swallowing
            let (agg_max_swallowing_hm3_str, agg_max_swallowing_m3s_str) =
                match aggregated_max_swallowing_hm3 {
                    Some(totals) => {
                        let agg_max_swallowing_hm3 = totals
                            [plant_idx * system.horizon.original_periods + original_period - 1];
                        let agg_max_swallowing_m3s =
                            volume_hm3_to_flow_m3s(agg_max_swallowing_hm3, period_duration_hours);
                        (
                            format!("{agg_max_swallowing_hm3:.6}"),
                            format!("{agg_max_swallowing_m3s:.6}"),
                        )
                    }
                    None => (String::new(), String::new()),
                };

            writeln!(
                writer,
                "{};99;99;{};{:.6};{:.6};{:.6};{:.6};{:.6};{:.6};{:.6};{:.6};{:.6};{:.6};{:.6};{:.6};{:.6};{};{};{:.6};{:.6};{:.6};{:.6};{:.6};{:.6};{:.6};{:.6};{:.6};{:.6};{:.6};{:.6};{:.6}",
                plant.name,
                original_period,
                volume,
                useful_volume_hm3,
                max_useful_volume_hm3,
                useful_volume_pct,
                total_generation,
                total_max_generation,
                plant_generation_max_at_point,
                aggregate_status_on,
                aggregate_status_off,
                total_turbining,
                total_turbining_m3s,
                total_turbining_max_hm3,
                total_turbining_max_m3s,
                agg_max_swallowing_hm3_str,
                agg_max_swallowing_m3s_str,
                spillage,
                spillage_m3s,
                diversion,
                diversion_m3s,
                inflow_m3s,
                inflow_hm3,
                withdrawal_m3s,
                withdrawal_hm3,
                pumping_out_hm3,
                pumping_out_m3s,
                upstream_inflow_m3s,
                upstream_inflow_hm3,
                pi_bal_hidr
            )?;
        }
    }

    Ok(())
}

#[cfg(test)]
// tests: a panic is the failure report
#[allow(clippy::expect_used, clippy::unwrap_used)]
mod tests {
    use super::write_hydro_csv;
    use crate::error::IoError;
    use labdessem_core::entities::max_swallowing_bounds::MaxSwallowingBounds;
    use labdessem_core::test_support::minimal_system_with_hydro;
    use labdessem_model::names::{hydro_commitment_name, hydro_generation_name};
    use std::collections::HashMap;
    use tempfile::TempDir;

    #[test]
    fn hydro_csv_max_swallowing_only_on_plant_row() {
        let system = minimal_system_with_hydro();
        let mut bounds = MaxSwallowingBounds::new(2);
        bounds.set(0, 0, 7.5);
        bounds.set(0, 1, 9.25);
        let temp_dir = TempDir::new().expect("failed to create temp dir");

        write_hydro_csv(
            &system,
            &HashMap::new(),
            &HashMap::new(),
            temp_dir.path(),
            Some(&bounds),
        )
        .expect("write hydro csv");

        let content = std::fs::read_to_string(temp_dir.path().join("resultado_hidreletricas.csv"))
            .expect("read hydro csv");

        let rows: Vec<Vec<&str>> = content
            .lines()
            .filter(|line| line.starts_with("HYDRO-1;"))
            .map(|line| line.split(';').collect())
            .collect();
        // 2 original periods x (1 unit row + 1 aggregate row)
        assert_eq!(rows.len(), 4);

        let (aggregate_rows, unit_rows): (Vec<_>, Vec<_>) =
            rows.iter().partition(|fields| fields[1] == "99");
        assert_eq!(unit_rows.len(), 2);
        for fields in &unit_rows {
            assert_eq!(fields[17], "");
            assert_eq!(fields[18], "");
        }

        assert_eq!(aggregate_rows.len(), 2);
        assert_eq!(aggregate_rows[0][17], "7.500000");
        assert_eq!(aggregate_rows[0][18], format!("{:.6}", 7.5e6 / 3600.0));
        assert_eq!(aggregate_rows[1][17], "9.250000");
        assert_eq!(aggregate_rows[1][18], format!("{:.6}", 9.25e6 / 3600.0));
    }

    #[test]
    fn hydro_csv_max_swallowing_empty_without_bounds() {
        let system = minimal_system_with_hydro();
        let temp_dir = TempDir::new().expect("failed to create temp dir");

        write_hydro_csv(
            &system,
            &HashMap::new(),
            &HashMap::new(),
            temp_dir.path(),
            None,
        )
        .expect("write hydro csv");

        let content = std::fs::read_to_string(temp_dir.path().join("resultado_hidreletricas.csv"))
            .expect("read hydro csv");
        let rows: Vec<Vec<&str>> = content
            .lines()
            .filter(|line| line.starts_with("HYDRO-1;"))
            .map(|line| line.split(';').collect())
            .collect();
        // 2 original periods x (1 unit row + 1 aggregate row)
        assert_eq!(rows.len(), 4);
        for fields in &rows {
            assert_eq!(fields[17], "");
            assert_eq!(fields[18], "");
        }
    }

    #[test]
    fn hydro_csv_max_swallowing_preamble_states_normative_wording() {
        let expected_hm3 = "EngMaxHM3: engolimento maximo da usina (MM eq. 9.34) em hm3, \
            preenchido apenas na linha agregada 99;99 e vazio nas linhas de unidade e quando \
            EngMax desabilitado; limite que construiu o modelo final do \
            LP-CALC-CMO; valor bruto, pode exceder TurbinamentoMaxHM3; soma dos periodos \
            internos do periodo original";
        let expected_m3s = "EngMaxM3s: engolimento maximo medio da usina (MM eq. 9.34) em m3/s, \
            preenchido apenas na linha agregada 99;99 e vazio nas linhas de unidade e quando \
            EngMax desabilitado; limite que construiu o modelo final do \
            LP-CALC-CMO; valor bruto, pode exceder TurbinamentoMaxM3s; EngMaxHM3 convertido \
            para m3/s pela duracao do periodo original";
        let system = minimal_system_with_hydro();
        let temp_dir = TempDir::new().expect("failed to create temp dir");

        write_hydro_csv(
            &system,
            &HashMap::new(),
            &HashMap::new(),
            temp_dir.path(),
            None,
        )
        .expect("write hydro csv");

        let content = std::fs::read_to_string(temp_dir.path().join("resultado_hidreletricas.csv"))
            .expect("read hydro csv");
        let hm3_line = content
            .lines()
            .find(|line| line.starts_with("EngMaxHM3: "))
            .expect("EngMaxHM3 preamble line");
        let m3s_line = content
            .lines()
            .find(|line| line.starts_with("EngMaxM3s: "))
            .expect("EngMaxM3s preamble line");
        assert_eq!(hm3_line, expected_hm3);
        assert_eq!(m3s_line, expected_m3s);
    }

    /// `StatusOn` and `StatusOff` of the unit row and of the plant row (`99;99`) of each original
    /// period, written from `variable_values`.
    fn statuses_of(variable_values: &HashMap<String, f64>) -> Vec<(String, String, String)> {
        let system = minimal_system_with_hydro();
        let temp_dir = TempDir::new().expect("failed to create temp dir");
        write_hydro_csv(
            &system,
            variable_values,
            &HashMap::new(),
            temp_dir.path(),
            None,
        )
        .expect("write hydro csv");
        let content = std::fs::read_to_string(temp_dir.path().join("resultado_hidreletricas.csv"))
            .expect("read hydro csv");
        content
            .lines()
            .filter(|line| line.starts_with("HYDRO-1;"))
            .map(|line| {
                let fields: Vec<&str> = line.split(';').collect();
                let row = if fields[1] == "99" {
                    "usina"
                } else {
                    "unidade"
                };
                (
                    format!("{row} t={}", fields[3]),
                    fields[11].to_owned(),
                    fields[12].to_owned(),
                )
            })
            .collect()
    }

    fn status(row: &str, on: &str, off: &str) -> (String, String, String) {
        (row.to_owned(), on.to_owned(), off.to_owned())
    }

    /// Without a commitment value (no hydro unit commitment) a unit is on in the periods it
    /// generates.
    #[test]
    fn hydro_csv_status_follows_the_generation_without_a_commitment_value() {
        let variable_values = HashMap::from([
            (
                hydro_generation_name("HYDRO-1", "GROUP-1-1", "UNIT-1-1", 0),
                5.0,
            ),
            (
                hydro_generation_name("HYDRO-1", "GROUP-1-1", "UNIT-1-1", 1),
                0.0,
            ),
        ]);

        assert_eq!(
            statuses_of(&variable_values),
            [
                status("unidade t=1", "1.000000", "0.000000"),
                status("usina t=1", "1.000000", "0.000000"),
                status("unidade t=2", "0.000000", "1.000000"),
                status("usina t=2", "0.000000", "1.000000"),
            ]
        );
    }

    /// A commitment value, when the model has one, is the status, whatever the generation.
    #[test]
    fn hydro_csv_status_is_the_commitment_value_when_there_is_one() {
        let variable_values = HashMap::from([
            (
                hydro_generation_name("HYDRO-1", "GROUP-1-1", "UNIT-1-1", 0),
                5.0,
            ),
            (
                hydro_commitment_name("HYDRO-1", "GROUP-1-1", "UNIT-1-1", 0),
                0.0,
            ),
            (
                hydro_generation_name("HYDRO-1", "GROUP-1-1", "UNIT-1-1", 1),
                0.0,
            ),
            (
                hydro_commitment_name("HYDRO-1", "GROUP-1-1", "UNIT-1-1", 1),
                1.0,
            ),
        ]);

        assert_eq!(
            statuses_of(&variable_values),
            [
                status("unidade t=1", "0.000000", "1.000000"),
                status("usina t=1", "0.000000", "1.000000"),
                status("unidade t=2", "1.000000", "0.000000"),
                status("usina t=2", "1.000000", "0.000000"),
            ]
        );
    }

    #[test]
    fn hydro_csv_max_swallowing_missing_bound_is_error() {
        let system = minimal_system_with_hydro();
        let bounds = MaxSwallowingBounds::new(0);
        let temp_dir = TempDir::new().expect("failed to create temp dir");

        let error = write_hydro_csv(
            &system,
            &HashMap::new(),
            &HashMap::new(),
            temp_dir.path(),
            Some(&bounds),
        )
        .expect_err("missing max swallowing bound must be an error");

        assert!(matches!(
            &error,
            IoError::InvalidData(message)
                if message == "missing max swallowing bound for plant HYDRO-1 period 0"
        ));
        assert_eq!(
            std::fs::read_dir(temp_dir.path())
                .expect("read output dir")
                .count(),
            0
        );
    }
}
