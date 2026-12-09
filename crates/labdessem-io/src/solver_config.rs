//! The solver options of `study_config.json`: `metodo_pl`, `perfil_solver` and `ajustes_cplex`,
//! and their conversion to the solver's [`SolverOptions`].

use std::fmt;
use std::num::NonZeroU32;

use labdessem_solver::{
    CplexAdjustments, CplexAggregator, CplexDualPresolve, CplexLpMethod, CplexMipEmphasis,
    CplexNodeAlgorithm, CplexProbing, CplexScaling, LpMethod, LpMethods, SolverOptions,
    SolverPreset,
};
use schemars::JsonSchema;
use schemars::r#gen::SchemaGenerator;
use schemars::schema::{
    InstanceType, Metadata, NumberValidation, Schema, SchemaObject, SingleOrVec,
    SubschemaValidation,
};
use serde::de::{self, Unexpected, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::study::{StudyConfig, string_enum_schema, zero_or_one_schema};

/// Declares an option of `study_config.json` that takes one of a fixed list of strings: the
/// enum, the string of each variant in `study_config.json` (serde name and `Display`) and its
/// JSON schema, all from the one list given. `$label` starts the schema's description.
macro_rules! string_option {
    (
        $(#[$meta:meta])*
        pub enum $name:ident ($label:literal) {
            $(
                $(#[$variant_meta:meta])*
                $variant:ident => $value:literal,
            )+
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
        pub enum $name {
            $(
                $(#[$variant_meta])*
                #[serde(rename = $value)]
                $variant,
            )+
        }

        impl $name {
            /// Every value as written in `study_config.json`, in declaration order.
            pub const VALUES: &'static [&'static str] = &[$($value),+];
        }

        impl fmt::Display for $name {
            /// The value as written in `study_config.json`.
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(match self {
                    $(Self::$variant => $value,)+
                })
            }
        }

        impl JsonSchema for $name {
            fn schema_name() -> String {
                stringify!($name).to_owned()
            }

            /// Written inline in its property, not as a `definitions` entry.
            fn is_referenceable() -> bool {
                false
            }

            fn json_schema(_gen: &mut SchemaGenerator) -> Schema {
                string_enum_schema(Self::VALUES, &described_values($label, Self::VALUES))
            }
        }
    };
}

/// `label: "a", "b" or "c"`.
fn described_values(label: &str, values: &[&str]) -> String {
    let quoted: Vec<String> = values.iter().map(|value| format!("\"{value}\"")).collect();
    match quoted.split_last() {
        Some((last, rest)) if !rest.is_empty() => {
            format!("{label}: {} or {last}", rest.join(", "))
        }
        _ => format!("{label}: {}", quoted.join("")),
    }
}

string_option! {
    /// How the LP, LP-FIXED and LP-CALC-CMO stages are solved (`metodo_pl`). The MILP stage
    /// always keeps the solver's default method.
    #[derive(Default)]
    pub enum LpMethodOption ("LP method") {
        /// The solver's default method: the behavior from before this option existed.
        #[default]
        Automatic => "automatico",
        /// Interior point (barrier), then crossover to a basic solution. CPLEX only.
        BarrierWithCrossover => "pontos_interiores_simplex",
        /// Interior point (barrier) without crossover: no basis, and duals that may differ from
        /// a vertex's where the LP has more than one optimal dual solution. CPLEX only.
        BarrierWithoutCrossover => "pontos_interiores",
        /// Barrier without crossover in LP and LP-FIXED, which use only primal values, and with
        /// crossover in LP-CALC-CMO, whose duals become the CMOs. CPLEX only.
        BarrierWithCrossoverForCmo => "pontos_interiores_simplex_cmo",
    }
}

impl From<LpMethodOption> for LpMethods {
    fn from(option: LpMethodOption) -> Self {
        match option {
            LpMethodOption::Automatic => Self::uniform(LpMethod::Automatic),
            LpMethodOption::BarrierWithCrossover => Self::uniform(LpMethod::BarrierWithCrossover),
            LpMethodOption::BarrierWithoutCrossover => {
                Self::uniform(LpMethod::BarrierWithoutCrossover)
            }
            LpMethodOption::BarrierWithCrossoverForCmo => Self {
                lp: LpMethod::BarrierWithoutCrossover,
                cmo: LpMethod::BarrierWithCrossover,
            },
        }
    }
}

string_option! {
    /// The named set of solver options a run starts from (`perfil_solver`).
    #[derive(Default)]
    pub enum SolverPresetOption ("Solver preset") {
        /// The solver's default options: the behavior from before this option existed.
        #[default]
        Standard => "padrao",
        /// The root relaxation of the MILP by barrier. CPLEX only; not validated.
        LargeScale => "grande_porte",
    }
}

impl From<SolverPresetOption> for SolverPreset {
    fn from(option: SolverPresetOption) -> Self {
        match option {
            SolverPresetOption::Standard => Self::Standard,
            SolverPresetOption::LargeScale => Self::LargeScale,
        }
    }
}

string_option! {
    /// Algorithm of the MILP's root relaxation (`ajustes_cplex.algoritmo_raiz_milp`).
    pub enum MipStartAlgorithmOption ("Algorithm of the MILP root") {
        /// CPLEX chooses: the concurrent optimizer for a MILP root.
        Automatic => "automatico",
        /// Primal simplex.
        Primal => "simplex_primal",
        /// Dual simplex.
        Dual => "simplex_dual",
        /// Network simplex.
        Network => "simplex_rede",
        /// Barrier, then crossover.
        Barrier => "pontos_interiores",
        /// Sifting.
        Sifting => "sifting",
        /// Several algorithms at once; the first to finish wins.
        Concurrent => "concorrente",
    }
}

impl From<MipStartAlgorithmOption> for CplexLpMethod {
    fn from(option: MipStartAlgorithmOption) -> Self {
        match option {
            MipStartAlgorithmOption::Automatic => Self::Automatic,
            MipStartAlgorithmOption::Primal => Self::Primal,
            MipStartAlgorithmOption::Dual => Self::Dual,
            MipStartAlgorithmOption::Network => Self::Network,
            MipStartAlgorithmOption::Barrier => Self::Barrier,
            MipStartAlgorithmOption::Sifting => Self::Sifting,
            MipStartAlgorithmOption::Concurrent => Self::Concurrent,
        }
    }
}

string_option! {
    /// Algorithm of the relaxations at the MILP's nodes (`ajustes_cplex.algoritmo_nos_milp`).
    pub enum MipNodeAlgorithmOption ("Algorithm of the MILP nodes") {
        /// CPLEX chooses: the dual simplex for a MILP.
        Automatic => "automatico",
        /// Primal simplex.
        Primal => "simplex_primal",
        /// Dual simplex.
        Dual => "simplex_dual",
        /// Network simplex.
        Network => "simplex_rede",
        /// Barrier.
        Barrier => "pontos_interiores",
        /// Sifting.
        Sifting => "sifting",
    }
}

impl From<MipNodeAlgorithmOption> for CplexNodeAlgorithm {
    fn from(option: MipNodeAlgorithmOption) -> Self {
        match option {
            MipNodeAlgorithmOption::Automatic => Self::Automatic,
            MipNodeAlgorithmOption::Primal => Self::Primal,
            MipNodeAlgorithmOption::Dual => Self::Dual,
            MipNodeAlgorithmOption::Network => Self::Network,
            MipNodeAlgorithmOption::Barrier => Self::Barrier,
            MipNodeAlgorithmOption::Sifting => Self::Sifting,
        }
    }
}

string_option! {
    /// What the MILP search favors (`ajustes_cplex.enfase_milp`).
    pub enum MipEmphasisOption ("MILP emphasis") {
        /// Balance optimality and feasibility (CPLEX's default).
        Balanced => "equilibrada",
        /// Find feasible solutions early.
        Feasibility => "viabilidade",
        /// Prove optimality.
        Optimality => "otimalidade",
        /// Move the best bound.
        BestBound => "melhor_limite",
        /// Find feasible solutions hidden deep in the tree.
        HiddenFeasibility => "viabilidade_oculta",
        /// Find solutions through heuristics.
        Heuristic => "heuristica",
    }
}

impl From<MipEmphasisOption> for CplexMipEmphasis {
    fn from(option: MipEmphasisOption) -> Self {
        match option {
            MipEmphasisOption::Balanced => Self::Balanced,
            MipEmphasisOption::Feasibility => Self::Feasibility,
            MipEmphasisOption::Optimality => Self::Optimality,
            MipEmphasisOption::BestBound => Self::BestBound,
            MipEmphasisOption::HiddenFeasibility => Self::HiddenFeasibility,
            MipEmphasisOption::Heuristic => Self::Heuristic,
        }
    }
}

string_option! {
    /// How hard MILP presolve probes binary variables (`ajustes_cplex.probing`).
    pub enum ProbingOption ("Probing") {
        /// No probing.
        Off => "desligado",
        /// CPLEX chooses (its default).
        Automatic => "automatico",
        /// Moderate probing.
        Moderate => "moderado",
        /// Aggressive probing.
        Aggressive => "agressivo",
        /// Very aggressive probing.
        VeryAggressive => "muito_agressivo",
    }
}

impl From<ProbingOption> for CplexProbing {
    fn from(option: ProbingOption) -> Self {
        match option {
            ProbingOption::Off => Self::Off,
            ProbingOption::Automatic => Self::Automatic,
            ProbingOption::Moderate => Self::Moderate,
            ProbingOption::Aggressive => Self::Aggressive,
            ProbingOption::VeryAggressive => Self::VeryAggressive,
        }
    }
}

string_option! {
    /// How CPLEX scales the problem (`ajustes_cplex.escala`).
    pub enum ScalingOption ("Scaling") {
        /// No scaling.
        None => "nenhuma",
        /// Equilibration scaling (CPLEX's default).
        Equilibration => "equilibrio",
        /// More aggressive scaling.
        Aggressive => "agressiva",
    }
}

impl From<ScalingOption> for CplexScaling {
    fn from(option: ScalingOption) -> Self {
        match option {
            ScalingOption::None => Self::None,
            ScalingOption::Equilibration => Self::Equilibration,
            ScalingOption::Aggressive => Self::Aggressive,
        }
    }
}

string_option! {
    /// Whether presolve hands the optimizer the primal or the dual problem
    /// (`ajustes_cplex.presolve_dual`).
    pub enum DualPresolveOption ("Dual presolve") {
        /// CPLEX chooses (its default).
        Automatic => "automatico",
        /// Always the primal.
        Off => "desligado",
        /// The dual.
        On => "ligado",
    }
}

impl From<DualPresolveOption> for CplexDualPresolve {
    fn from(option: DualPresolveOption) -> Self {
        match option {
            DualPresolveOption::Automatic => Self::Automatic,
            DualPresolveOption::Off => Self::Off,
            DualPresolveOption::On => Self::On,
        }
    }
}

/// Most aggregator passes `ajustes_cplex.agregador` accepts: CPLEX takes the count as a C `int`.
const MAX_AGGREGATOR_PASSES: u32 = i32::MAX.unsigned_abs();

/// How many times presolve applies the aggregator (`ajustes_cplex.agregador`): `"automatico"`,
/// `"desligado"`, or a number of passes from 1 to 2147483647.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AggregatorOption {
    /// CPLEX chooses (its default).
    Automatic,
    /// No aggregator.
    Off,
    /// At most this many passes, at most [`i32::MAX`].
    Passes(NonZeroU32),
}

impl fmt::Display for AggregatorOption {
    /// The value as written in `study_config.json`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Automatic => f.write_str("automatico"),
            Self::Off => f.write_str("desligado"),
            Self::Passes(passes) => write!(f, "{passes}"),
        }
    }
}

impl Serialize for AggregatorOption {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Automatic => serializer.serialize_str("automatico"),
            Self::Off => serializer.serialize_str("desligado"),
            Self::Passes(passes) => serializer.serialize_u32(passes.get()),
        }
    }
}

impl<'de> Deserialize<'de> for AggregatorOption {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(AggregatorVisitor)
    }
}

/// Reads an [`AggregatorOption`] from a string or an integer.
struct AggregatorVisitor;

impl Visitor<'_> for AggregatorVisitor {
    type Value = AggregatorOption;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "\"automatico\", \"desligado\" or an integer from 1 to {MAX_AGGREGATOR_PASSES}"
        )
    }

    fn visit_str<E: de::Error>(self, value: &str) -> Result<Self::Value, E> {
        match value {
            "automatico" => Ok(AggregatorOption::Automatic),
            "desligado" => Ok(AggregatorOption::Off),
            _ => Err(E::invalid_value(Unexpected::Str(value), &self)),
        }
    }

    fn visit_u64<E: de::Error>(self, value: u64) -> Result<Self::Value, E> {
        u32::try_from(value)
            .ok()
            .filter(|passes| *passes <= MAX_AGGREGATOR_PASSES)
            .and_then(NonZeroU32::new)
            .map(AggregatorOption::Passes)
            .ok_or_else(|| E::invalid_value(Unexpected::Unsigned(value), &self))
    }

    fn visit_i64<E: de::Error>(self, value: i64) -> Result<Self::Value, E> {
        match u64::try_from(value) {
            Ok(value) => self.visit_u64(value),
            Err(_) => Err(E::invalid_value(Unexpected::Signed(value), &self)),
        }
    }
}

impl JsonSchema for AggregatorOption {
    fn schema_name() -> String {
        "AggregatorOption".to_owned()
    }

    /// Written inline in the `agregador` property, not as a `definitions` entry.
    fn is_referenceable() -> bool {
        false
    }

    fn json_schema(_gen: &mut SchemaGenerator) -> Schema {
        let passes = Schema::Object(SchemaObject {
            instance_type: Some(SingleOrVec::Single(Box::new(InstanceType::Integer))),
            number: Some(Box::new(NumberValidation {
                minimum: Some(1.0),
                maximum: Some(f64::from(MAX_AGGREGATOR_PASSES)),
                ..Default::default()
            })),
            ..Default::default()
        });
        Schema::Object(SchemaObject {
            metadata: Some(Box::new(Metadata {
                description: Some(format!(
                    "Aggregator: \"automatico\", \"desligado\" or a number of passes from 1 to \
                     {MAX_AGGREGATOR_PASSES}"
                )),
                ..Default::default()
            })),
            subschemas: Some(Box::new(SubschemaValidation {
                one_of: Some(vec![
                    string_enum_schema(&["automatico", "desligado"], "Aggregator"),
                    passes,
                ]),
                ..Default::default()
            })),
            ..Default::default()
        })
    }
}

impl From<AggregatorOption> for CplexAggregator {
    fn from(option: AggregatorOption) -> Self {
        match option {
            AggregatorOption::Automatic => Self::Automatic,
            AggregatorOption::Off => Self::Off,
            AggregatorOption::Passes(passes) => Self::Passes(passes),
        }
    }
}

/// CPLEX options a run sets over its `perfil_solver`, on every stage (`ajustes_cplex`). Every
/// key is optional, and an absent key keeps the preset's value; an unknown key, or a key set to
/// `null`, is an error. The MILP keys act on the MILP stage only. Only the CPLEX build accepts a
/// key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CplexAdjustmentsOption {
    /// Algorithm of the MILP's root relaxation (`CPXPARAM_MIP_Strategy_StartAlgorithm`).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "MipStartAlgorithmOption")]
    pub algoritmo_raiz_milp: Option<MipStartAlgorithmOption>,
    /// Algorithm of the relaxations at the MILP's nodes (`CPXPARAM_MIP_Strategy_SubAlgorithm`).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "MipNodeAlgorithmOption")]
    pub algoritmo_nos_milp: Option<MipNodeAlgorithmOption>,
    /// What the MILP search favors (`CPXPARAM_Emphasis_MIP`).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "MipEmphasisOption")]
    pub enfase_milp: Option<MipEmphasisOption>,
    /// Probing of MILP presolve (`CPXPARAM_MIP_Strategy_Probe`).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "ProbingOption")]
    pub probing: Option<ProbingOption>,
    /// Aggregator passes of presolve (`CPXPARAM_Preprocessing_Aggregator`).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "AggregatorOption")]
    pub agregador: Option<AggregatorOption>,
    /// Scaling (`CPXPARAM_Read_Scale`).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "ScalingOption")]
    pub escala: Option<ScalingOption>,
    /// Extreme care in numerical computations (`CPXPARAM_Emphasis_Numerical`): 0 or 1.
    #[serde(
        default,
        with = "optional_zero_or_one",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(schema_with = "zero_or_one_schema")]
    pub enfase_numerica: Option<bool>,
    /// Primal or dual problem after presolve (`CPXPARAM_Preprocessing_Dual`).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "DualPresolveOption")]
    pub presolve_dual: Option<DualPresolveOption>,
}

impl CplexAdjustmentsOption {
    /// Whether no key is set.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

impl fmt::Display for CplexAdjustmentsOption {
    /// Each key set, as `key=value` in `study_config.json` terms, separated by spaces.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            algoritmo_raiz_milp,
            algoritmo_nos_milp,
            enfase_milp,
            probing,
            agregador,
            escala,
            enfase_numerica,
            presolve_dual,
        } = *self;
        let mut entries = Entries { f, separator: "" };
        entries.write("algoritmo_raiz_milp", algoritmo_raiz_milp)?;
        entries.write("algoritmo_nos_milp", algoritmo_nos_milp)?;
        entries.write("enfase_milp", enfase_milp)?;
        entries.write("probing", probing)?;
        entries.write("agregador", agregador)?;
        entries.write("escala", escala)?;
        entries.write("enfase_numerica", enfase_numerica.map(u8::from))?;
        entries.write("presolve_dual", presolve_dual)
    }
}

/// Writes `key=value` entries separated by spaces.
struct Entries<'a, 'f> {
    f: &'a mut fmt::Formatter<'f>,
    separator: &'static str,
}

impl Entries<'_, '_> {
    /// Writes `key=value` when `value` is set.
    fn write(&mut self, key: &str, value: Option<impl fmt::Display>) -> fmt::Result {
        let Some(value) = value else {
            return Ok(());
        };
        write!(self.f, "{}{key}={value}", self.separator)?;
        self.separator = " ";
        Ok(())
    }
}

impl From<CplexAdjustmentsOption> for CplexAdjustments {
    fn from(option: CplexAdjustmentsOption) -> Self {
        Self {
            mip_start_algorithm: option.algoritmo_raiz_milp.map(Into::into),
            mip_node_algorithm: option.algoritmo_nos_milp.map(Into::into),
            mip_emphasis: option.enfase_milp.map(Into::into),
            probing: option.probing.map(Into::into),
            aggregator: option.agregador.map(Into::into),
            scaling: option.escala.map(Into::into),
            numerical_emphasis: option.enfase_numerica,
            dual_presolve: option.presolve_dual.map(Into::into),
        }
    }
}

/// Reads a key that is present: its value, never `null`. An absent key is `None` through the
/// field's `#[serde(default)]`.
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}

/// Reads and writes an optional flag as 0 or 1; any other number, and `null`, is an error.
mod optional_zero_or_one {
    use serde::de::{self, Unexpected};
    use serde::{Deserialize, Deserializer, Serializer};

    // serde's `with` passes the field by reference.
    #[allow(clippy::ref_option, clippy::trivially_copy_pass_by_ref)]
    pub(super) fn serialize<S: Serializer>(
        value: &Option<bool>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        match value {
            Some(on) => serializer.serialize_u8(u8::from(*on)),
            None => serializer.serialize_none(),
        }
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<bool>, D::Error> {
        match u64::deserialize(deserializer)? {
            0 => Ok(Some(false)),
            1 => Ok(Some(true)),
            other => Err(de::Error::invalid_value(
                Unexpected::Unsigned(other),
                &"0 or 1",
            )),
        }
    }
}

impl StudyConfig {
    /// The solver options of this study: `threads` (the CLI's `--threads`), `metodo_pl`,
    /// `perfil_solver` and `ajustes_cplex`.
    #[must_use]
    pub fn solver_options(&self, threads: Option<NonZeroU32>) -> SolverOptions {
        SolverOptions {
            threads,
            lp_methods: self.metodo_pl.into(),
            preset: self.perfil_solver.into(),
            cplex_adjustments: self.ajustes_cplex.into(),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::fmt::Debug;
    use std::num::NonZeroU32;

    use labdessem_solver::{
        CplexAdjustments, CplexAggregator, CplexDualPresolve, CplexLpMethod, CplexMipEmphasis,
        CplexNodeAlgorithm, CplexProbing, CplexScaling, LpMethod, LpMethods, SolverOptions,
        SolverPreset,
    };

    use super::{
        CplexAdjustmentsOption, DualPresolveOption, LpMethodOption, MipEmphasisOption,
        MipNodeAlgorithmOption, MipStartAlgorithmOption, ProbingOption, ScalingOption,
        SolverPresetOption,
    };
    use crate::study::{StudyConfig, generate_study_config_schema};

    /// A `study_config.json` with every required key and `extra` appended.
    fn config_json(extra: &str) -> String {
        format!(
            r#"{{"FPHA": "constant_productivity", "opcao_execucao": 1, "rede": 0, "UCT": 0, "UCH": 0, "TON_Residual": 0{extra}}}"#
        )
    }

    fn read(extra: &str) -> StudyConfig {
        serde_json::from_str(&config_json(extra)).unwrap()
    }

    fn read_error(extra: &str) -> String {
        serde_json::from_str::<StudyConfig>(&config_json(extra))
            .unwrap_err()
            .to_string()
    }

    #[test]
    fn an_absent_metodo_pl_is_automatico() {
        assert_eq!(read("").metodo_pl, LpMethodOption::Automatic);
    }

    #[test]
    fn each_metodo_pl_value_is_read_and_maps_to_the_lp_methods_of_its_stages() {
        let cases = [
            ("automatico", LpMethods::uniform(LpMethod::Automatic)),
            (
                "pontos_interiores_simplex",
                LpMethods::uniform(LpMethod::BarrierWithCrossover),
            ),
            (
                "pontos_interiores",
                LpMethods::uniform(LpMethod::BarrierWithoutCrossover),
            ),
            (
                "pontos_interiores_simplex_cmo",
                LpMethods {
                    lp: LpMethod::BarrierWithoutCrossover,
                    cmo: LpMethod::BarrierWithCrossover,
                },
            ),
        ];
        assert_eq!(cases.map(|(value, _)| value), LpMethodOption::VALUES);
        for (value, expected) in cases {
            let config = read(&format!(r#", "metodo_pl": "{value}""#));
            assert_eq!(config.metodo_pl.to_string(), value);
            assert_eq!(LpMethods::from(config.metodo_pl), expected, "{value}");
        }
    }

    #[test]
    fn an_unknown_metodo_pl_string_is_rejected_with_the_accepted_values() {
        for value in ["barreira", "Automatico", ""] {
            let error = read_error(&format!(r#", "metodo_pl": "{value}""#));
            for accepted in LpMethodOption::VALUES {
                assert!(error.contains(accepted), "{value}: {error}");
            }
        }
    }

    #[test]
    fn a_metodo_pl_that_is_not_a_string_is_rejected() {
        for value in ["1", "null", "true"] {
            let json = config_json(&format!(r#", "metodo_pl": {value}"#));
            assert!(
                serde_json::from_str::<StudyConfig>(&json).is_err(),
                "{value}"
            );
        }
    }

    #[test]
    fn an_absent_perfil_solver_is_padrao() {
        assert_eq!(read("").perfil_solver, SolverPresetOption::Standard);
    }

    #[test]
    fn each_perfil_solver_value_is_read_and_maps_to_its_preset() {
        let cases = [
            ("padrao", SolverPreset::Standard),
            ("grande_porte", SolverPreset::LargeScale),
        ];
        assert_eq!(cases.map(|(value, _)| value), SolverPresetOption::VALUES);
        for (value, expected) in cases {
            let config = read(&format!(r#", "perfil_solver": "{value}""#));
            assert_eq!(config.perfil_solver.to_string(), value);
            assert_eq!(
                SolverPreset::from(config.perfil_solver),
                expected,
                "{value}"
            );
        }
    }

    #[test]
    fn an_unknown_perfil_solver_is_rejected_with_the_accepted_values() {
        for value in [r#""grande-porte""#, r#""Padrao""#, "1", "null"] {
            let error = read_error(&format!(r#", "perfil_solver": {value}"#));
            if value.starts_with('"') {
                for accepted in SolverPresetOption::VALUES {
                    assert!(error.contains(accepted), "{value}: {error}");
                }
            }
        }
    }

    #[test]
    fn an_absent_or_empty_ajustes_cplex_sets_no_option() {
        for extra in ["", r#", "ajustes_cplex": {}"#] {
            let config = read(extra);
            assert!(config.ajustes_cplex.is_empty(), "{extra}");
            assert!(CplexAdjustments::from(config.ajustes_cplex).is_empty());
            assert_eq!(config.ajustes_cplex.to_string(), "");
        }
    }

    /// Reads `"ajustes_cplex": {"<key>": <json>}` for each case of `cases` and checks the CPLEX
    /// option it sets (`field` of the adjustments) and that it is the only key written back.
    fn assert_each_value_is_read<T: Copy + PartialEq + Debug>(
        key: &str,
        cases: &[(&str, T)],
        field: fn(&CplexAdjustments) -> Option<T>,
    ) {
        for (json, expected) in cases {
            let config = read(&format!(r#", "ajustes_cplex": {{"{key}": {json}}}"#));
            assert_eq!(
                field(&CplexAdjustments::from(config.ajustes_cplex)),
                Some(*expected),
                "{key}: {json}"
            );
            assert_eq!(
                config.ajustes_cplex.to_string(),
                format!("{key}={}", json.trim_matches('"'))
            );
        }
    }

    /// `cases` quoted as JSON strings, after checking that they list every value of `values`
    /// in order.
    fn quoted<T: Copy>(values: &[&str], cases: &[(&'static str, T)]) -> Vec<(String, T)> {
        let listed: Vec<&str> = cases.iter().map(|(value, _)| *value).collect();
        assert_eq!(listed, values);
        cases
            .iter()
            .map(|(value, expected)| (format!("\"{value}\""), *expected))
            .collect()
    }

    fn assert_each_string_value_is_read<T: Copy + PartialEq + Debug>(
        key: &str,
        values: &[&str],
        cases: &[(&'static str, T)],
        field: fn(&CplexAdjustments) -> Option<T>,
    ) {
        let cases = quoted(values, cases);
        let cases: Vec<(&str, T)> = cases
            .iter()
            .map(|(json, expected)| (json.as_str(), *expected))
            .collect();
        assert_each_value_is_read(key, &cases, field);
    }

    #[test]
    fn each_algoritmo_raiz_milp_value_sets_the_mip_start_algorithm() {
        assert_each_string_value_is_read(
            "algoritmo_raiz_milp",
            MipStartAlgorithmOption::VALUES,
            &[
                ("automatico", CplexLpMethod::Automatic),
                ("simplex_primal", CplexLpMethod::Primal),
                ("simplex_dual", CplexLpMethod::Dual),
                ("simplex_rede", CplexLpMethod::Network),
                ("pontos_interiores", CplexLpMethod::Barrier),
                ("sifting", CplexLpMethod::Sifting),
                ("concorrente", CplexLpMethod::Concurrent),
            ],
            |adjustments| adjustments.mip_start_algorithm,
        );
    }

    #[test]
    fn each_algoritmo_nos_milp_value_sets_the_mip_node_algorithm() {
        assert_each_string_value_is_read(
            "algoritmo_nos_milp",
            MipNodeAlgorithmOption::VALUES,
            &[
                ("automatico", CplexNodeAlgorithm::Automatic),
                ("simplex_primal", CplexNodeAlgorithm::Primal),
                ("simplex_dual", CplexNodeAlgorithm::Dual),
                ("simplex_rede", CplexNodeAlgorithm::Network),
                ("pontos_interiores", CplexNodeAlgorithm::Barrier),
                ("sifting", CplexNodeAlgorithm::Sifting),
            ],
            |adjustments| adjustments.mip_node_algorithm,
        );
    }

    #[test]
    fn each_enfase_milp_value_sets_the_mip_emphasis() {
        assert_each_string_value_is_read(
            "enfase_milp",
            MipEmphasisOption::VALUES,
            &[
                ("equilibrada", CplexMipEmphasis::Balanced),
                ("viabilidade", CplexMipEmphasis::Feasibility),
                ("otimalidade", CplexMipEmphasis::Optimality),
                ("melhor_limite", CplexMipEmphasis::BestBound),
                ("viabilidade_oculta", CplexMipEmphasis::HiddenFeasibility),
                ("heuristica", CplexMipEmphasis::Heuristic),
            ],
            |adjustments| adjustments.mip_emphasis,
        );
    }

    #[test]
    fn each_probing_value_sets_the_probing() {
        assert_each_string_value_is_read(
            "probing",
            ProbingOption::VALUES,
            &[
                ("desligado", CplexProbing::Off),
                ("automatico", CplexProbing::Automatic),
                ("moderado", CplexProbing::Moderate),
                ("agressivo", CplexProbing::Aggressive),
                ("muito_agressivo", CplexProbing::VeryAggressive),
            ],
            |adjustments| adjustments.probing,
        );
    }

    #[test]
    fn each_escala_value_sets_the_scaling() {
        assert_each_string_value_is_read(
            "escala",
            ScalingOption::VALUES,
            &[
                ("nenhuma", CplexScaling::None),
                ("equilibrio", CplexScaling::Equilibration),
                ("agressiva", CplexScaling::Aggressive),
            ],
            |adjustments| adjustments.scaling,
        );
    }

    #[test]
    fn each_presolve_dual_value_sets_the_dual_presolve() {
        assert_each_string_value_is_read(
            "presolve_dual",
            DualPresolveOption::VALUES,
            &[
                ("automatico", CplexDualPresolve::Automatic),
                ("desligado", CplexDualPresolve::Off),
                ("ligado", CplexDualPresolve::On),
            ],
            |adjustments| adjustments.dual_presolve,
        );
    }

    #[test]
    fn agregador_takes_automatico_desligado_or_a_number_of_passes_up_to_i32_max() {
        let passes = |n| CplexAggregator::Passes(NonZeroU32::new(n).unwrap());
        assert_each_value_is_read(
            "agregador",
            &[
                (r#""automatico""#, CplexAggregator::Automatic),
                (r#""desligado""#, CplexAggregator::Off),
                ("1", passes(1)),
                ("48", passes(48)),
                ("2147483647", passes(2_147_483_647)),
            ],
            |adjustments| adjustments.aggregator,
        );
    }

    #[test]
    fn agregador_rejects_any_other_value() {
        for value in [
            "0",
            "-1",
            "2147483648",
            "1.5",
            r#""3""#,
            r#""Automatico""#,
            "null",
            "true",
        ] {
            let error = read_error(&format!(r#", "ajustes_cplex": {{"agregador": {value}}}"#));
            assert!(
                error.contains(r#""automatico", "desligado" or an integer from 1 to 2147483647"#),
                "{value}: {error}"
            );
        }
    }

    #[test]
    fn enfase_numerica_takes_0_or_1() {
        assert_each_value_is_read(
            "enfase_numerica",
            &[("0", false), ("1", true)],
            |adjustments| adjustments.numerical_emphasis,
        );
        for value in ["2", "-1", "true", r#""1""#, "null"] {
            let json = config_json(&format!(
                r#", "ajustes_cplex": {{"enfase_numerica": {value}}}"#
            ));
            assert!(
                serde_json::from_str::<StudyConfig>(&json).is_err(),
                "{value}"
            );
        }
    }

    #[test]
    fn an_unknown_string_value_is_rejected_with_the_accepted_values() {
        for (key, values) in [
            ("algoritmo_raiz_milp", MipStartAlgorithmOption::VALUES),
            ("algoritmo_nos_milp", MipNodeAlgorithmOption::VALUES),
            ("enfase_milp", MipEmphasisOption::VALUES),
            ("probing", ProbingOption::VALUES),
            ("escala", ScalingOption::VALUES),
            ("presolve_dual", DualPresolveOption::VALUES),
        ] {
            let error = read_error(&format!(r#", "ajustes_cplex": {{"{key}": "barrier"}}"#));
            for accepted in values {
                assert!(error.contains(accepted), "{key}: {error}");
            }
        }
    }

    #[test]
    fn a_key_set_to_null_is_rejected() {
        for key in [
            "algoritmo_raiz_milp",
            "algoritmo_nos_milp",
            "enfase_milp",
            "probing",
            "agregador",
            "escala",
            "enfase_numerica",
            "presolve_dual",
        ] {
            let json = config_json(&format!(r#", "ajustes_cplex": {{"{key}": null}}"#));
            assert!(serde_json::from_str::<StudyConfig>(&json).is_err(), "{key}");
        }
    }

    #[test]
    fn an_unknown_ajustes_cplex_key_is_rejected() {
        let error = read_error(r#", "ajustes_cplex": {"probng": "desligado"}"#);
        assert!(error.contains("unknown field `probng`"), "{error}");
    }

    #[test]
    fn an_ajustes_cplex_that_is_not_an_object_is_rejected() {
        for value in [r#""grande_porte""#, "1", "true", "null"] {
            let json = config_json(&format!(r#", "ajustes_cplex": {value}"#));
            assert!(
                serde_json::from_str::<StudyConfig>(&json).is_err(),
                "{value}"
            );
        }
    }

    #[test]
    fn the_solver_options_carry_every_solver_key_and_the_threads() {
        let config = read(
            r#", "metodo_pl": "pontos_interiores_simplex_cmo", "perfil_solver": "grande_porte",
               "ajustes_cplex": {"probing": "desligado", "agregador": 1, "enfase_numerica": 1}"#,
        );
        assert_eq!(
            config.solver_options(NonZeroU32::new(4)),
            SolverOptions {
                threads: NonZeroU32::new(4),
                lp_methods: LpMethods {
                    lp: LpMethod::BarrierWithoutCrossover,
                    cmo: LpMethod::BarrierWithCrossover,
                },
                preset: SolverPreset::LargeScale,
                cplex_adjustments: CplexAdjustments {
                    probing: Some(CplexProbing::Off),
                    aggregator: Some(CplexAggregator::Passes(NonZeroU32::MIN)),
                    numerical_emphasis: Some(true),
                    ..CplexAdjustments::default()
                },
            }
        );
        assert_eq!(read("").solver_options(None), SolverOptions::default());
    }

    #[test]
    fn every_ajustes_cplex_key_is_written_back_as_read() {
        let json = r#", "ajustes_cplex": {"algoritmo_raiz_milp": "pontos_interiores",
            "algoritmo_nos_milp": "simplex_dual", "enfase_milp": "melhor_limite",
            "probing": "muito_agressivo", "agregador": 3, "escala": "nenhuma",
            "enfase_numerica": 0, "presolve_dual": "ligado"}"#;
        let config = read(json);
        let written = serde_json::to_string(&config).unwrap();
        let reread: StudyConfig = serde_json::from_str(&written).unwrap();
        assert_eq!(reread, config);
        assert_eq!(
            config.ajustes_cplex.to_string(),
            "algoritmo_raiz_milp=pontos_interiores algoritmo_nos_milp=simplex_dual \
             enfase_milp=melhor_limite probing=muito_agressivo agregador=3 escala=nenhuma \
             enfase_numerica=0 presolve_dual=ligado"
        );
    }

    #[test]
    fn the_schema_closes_ajustes_cplex_to_its_keys() {
        let schema: serde_json::Value =
            serde_json::from_str(&generate_study_config_schema()).unwrap();
        let adjustments = &schema["definitions"]["CplexAdjustmentsOption"];
        assert_eq!(adjustments["additionalProperties"], false, "{adjustments}");
        let keys: Vec<&String> = adjustments["properties"]
            .as_object()
            .unwrap()
            .keys()
            .collect();
        assert_eq!(keys.len(), 8, "{keys:?}");
    }

    #[test]
    fn the_option_default_matches_the_absent_key() {
        assert_eq!(read("").ajustes_cplex, CplexAdjustmentsOption::default());
    }
}
