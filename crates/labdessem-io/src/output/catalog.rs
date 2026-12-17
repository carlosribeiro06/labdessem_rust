//! The catalog of result files: the one place that lists the files of `RESULTADOS`.

use crate::study::StudyConfig;

/// Name of the run-complete marker, the last file a finished run writes (ADR-013).
pub const RUN_COMPLETE_MARKER: &str = "execucao_completa.json";

/// Name of the marker of a run that has started and not finished, whether it is still going or has
/// failed (ADR-013).
pub const RUN_PARTIAL_MARKER: &str = "execucao.partial";

/// A result CSV file. The variant order is the order of [`OutputFile::ALL`], which the run-complete
/// marker uses to list the files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputFile {
    Hydro,
    Thermal,
    Pumping,
    Renewable,
    Cmosist,
    ProcessIterations,
    OperationalLimits,
    OperationalLimitInfeasibility,
    FutureCostEco,
    Network,
    AddedFlowCutLines,
    NetworkInfeasibility,
    Cmb,
    FphaComputed,
}

impl OutputFile {
    pub const COUNT: usize = 14;

    pub const ALL: [Self; Self::COUNT] = [
        Self::Hydro,
        Self::Thermal,
        Self::Pumping,
        Self::Renewable,
        Self::Cmosist,
        Self::ProcessIterations,
        Self::OperationalLimits,
        Self::OperationalLimitInfeasibility,
        Self::FutureCostEco,
        Self::Network,
        Self::AddedFlowCutLines,
        Self::NetworkInfeasibility,
        Self::Cmb,
        Self::FphaComputed,
    ];

    pub const fn file_name(self) -> &'static str {
        match self {
            Self::Hydro => "resultado_hidreletricas.csv",
            Self::Thermal => "resultado_termicas.csv",
            Self::Pumping => "resultado_elevatorias.csv",
            Self::Renewable => "resultado_renovaveis.csv",
            Self::Cmosist => "resultado_cmosist.csv",
            Self::ProcessIterations => "resultado_processo_iter.csv",
            Self::OperationalLimits => "resultado_rest_lim.csv",
            Self::OperationalLimitInfeasibility => "resultado_inviabilidade_lim.csv",
            Self::FutureCostEco => "resultado_fcf_eco.csv",
            Self::Network => "resultado_rede.csv",
            Self::AddedFlowCutLines => "resultado_linhas_adicionadas.csv",
            Self::NetworkInfeasibility => "resultado_inviabilidade_rede.csv",
            Self::Cmb => "resultado_cmobar.csv",
            Self::FphaComputed => "resultado_fpha_computed.csv",
        }
    }

    fn is_written_for(self, config: &StudyConfig) -> bool {
        match self {
            Self::Hydro
            | Self::Thermal
            | Self::Pumping
            | Self::Renewable
            | Self::Cmosist
            | Self::ProcessIterations
            | Self::OperationalLimits
            | Self::OperationalLimitInfeasibility => true,
            Self::FutureCostEco => config.fcf != 0,
            Self::Network | Self::AddedFlowCutLines | Self::NetworkInfeasibility | Self::Cmb => {
                config.rede != 0
            }
            Self::FphaComputed => config.fpha.is_computed(),
        }
    }
}

const _: () = {
    let mut i = 0;
    while i < OutputFile::COUNT {
        assert!(OutputFile::ALL[i] as usize == i);
        i += 1;
    }
};

/// The result files a run of one study writes, derived from its `study_config.json` alone, so it
/// is known before the case is read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputPlan {
    expected: Vec<OutputFile>,
}

impl OutputPlan {
    /// The eight files every run writes, plus the FCF file when `FCF != 0`, the four network files
    /// when `rede != 0` and the FPHA file when `FPHA` is `"computed"`.
    pub fn from_config(config: &StudyConfig) -> Self {
        let expected = OutputFile::ALL
            .into_iter()
            .filter(|file| file.is_written_for(config))
            .collect();
        Self { expected }
    }

    /// The files of the plan, in the order of [`OutputFile::ALL`].
    pub fn expected(&self) -> &[OutputFile] {
        &self.expected
    }
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeSet, path::Path};

    use super::{OutputFile, OutputPlan};
    use crate::study::{FphaOption, StudyConfig};

    fn config(rede: u8, fcf: u8, fpha: FphaOption) -> StudyConfig {
        StudyConfig {
            opcao_execucao: 2,
            rede,
            uct: 0,
            uch: 0,
            fpha,
            fcf,
            ton_residual: 0,
            max_swallowing: 0,
        }
    }

    fn expected_len(config: &StudyConfig) -> usize {
        OutputPlan::from_config(config).expected().len()
    }

    #[test]
    fn file_names_are_unique_csv_names() {
        let names: BTreeSet<&str> = OutputFile::ALL
            .iter()
            .map(|file| file.file_name())
            .collect();

        assert_eq!(names.len(), OutputFile::COUNT);
        assert!(
            names.iter().all(|name| {
                name.starts_with("resultado_")
                    && Path::new(name).extension().is_some_and(|ext| ext == "csv")
            }),
            "{names:?}"
        );
    }

    #[test]
    fn plan_follows_the_study_config() {
        let off = config(0, 0, FphaOption::ConstantProductivity);
        assert_eq!(
            OutputPlan::from_config(&off).expected(),
            &OutputFile::ALL[..8]
        );

        assert_eq!(
            expected_len(&config(0, 1, FphaOption::ConstantProductivity)),
            9
        );
        assert_eq!(
            expected_len(&config(1, 0, FphaOption::ConstantProductivity)),
            12
        );
        assert_eq!(expected_len(&config(0, 0, FphaOption::Computed)), 9);
        assert_eq!(expected_len(&config(0, 0, FphaOption::Precomputed)), 8);

        let all = config(1, 1, FphaOption::Computed);
        assert_eq!(OutputPlan::from_config(&all).expected(), &OutputFile::ALL);
    }
}
