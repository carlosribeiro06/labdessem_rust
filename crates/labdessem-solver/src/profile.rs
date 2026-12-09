//! Solver profile configuration: one profile type per backend, the backend-agnostic
//! [`SolverOptions`] of a run, and the [`StageProfiles`] built from them.
//!
//! The CPLEX options a run may set through [`CplexAdjustments`] are built in every build, so a
//! study configuration can name them and a build without CPLEX can reject them.

use std::fmt;
use std::num::NonZeroU32;

#[cfg(any(feature = "highs", feature = "cplex"))]
use crate::{ActiveProfile, SolverError};

/// How the LPs of a run are solved, whatever the backend. Each backend profile maps it to its own
/// options with `with_lp_method`; a backend that cannot honor a method rejects it there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LpMethod {
    /// The backend's default algorithm: the behavior from before this choice existed.
    #[default]
    Automatic,
    /// Interior point (barrier), then crossover to a basic (vertex) solution.
    BarrierWithCrossover,
    /// Interior point (barrier) only. The solution has no basis, and when the LP has more than
    /// one optimal dual solution its duals are an interior point of that set, not a vertex.
    BarrierWithoutCrossover,
}

impl fmt::Display for LpMethod {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Automatic => "the automatic method",
            Self::BarrierWithCrossover => "barrier with crossover",
            Self::BarrierWithoutCrossover => "barrier without crossover",
        })
    }
}

/// The LP method of each kind of LP solve of a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LpMethods {
    /// Method of the LP and LP-FIXED stages.
    pub lp: LpMethod,
    /// Method of the LP-CALC-CMO stage, the only stage whose duals reach the results.
    pub cmo: LpMethod,
}

impl LpMethods {
    /// `method` for every LP stage.
    #[must_use]
    pub const fn uniform(method: LpMethod) -> Self {
        Self {
            lp: method,
            cmo: method,
        }
    }
}

/// A named set of solver options a run starts from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SolverPreset {
    /// The backend's default options: the behavior from before presets existed.
    #[default]
    Standard,
    /// CPLEX only: the root relaxation of the MILP by barrier
    /// (`CPXPARAM_MIP_Strategy_StartAlgorithm`), every other option at the standard value. A
    /// hypothesis drawn from one DESSEM log, whose MILP root relaxation took 42% of the MILP's
    /// time; not validated on any case.
    LargeScale,
}

impl fmt::Display for SolverPreset {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Standard => "standard",
            Self::LargeScale => "large-scale",
        })
    }
}

/// CPLEX options a run sets on every stage over its [`SolverPreset`]; `None` keeps the preset's
/// value. The MIP options (`mip_start_algorithm`, `mip_node_algorithm`, `mip_emphasis`,
/// `probing`) only act on the MILP stage, whose model alone has integer columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CplexAdjustments {
    /// Sets the CPLEX profile's `mip_start_algorithm`.
    pub mip_start_algorithm: Option<CplexLpMethod>,
    /// Sets the CPLEX profile's `mip_node_algorithm`.
    pub mip_node_algorithm: Option<CplexNodeAlgorithm>,
    /// Sets the CPLEX profile's `mip_emphasis`.
    pub mip_emphasis: Option<CplexMipEmphasis>,
    /// Sets the CPLEX profile's `probing`.
    pub probing: Option<CplexProbing>,
    /// Sets the CPLEX profile's `aggregator`.
    pub aggregator: Option<CplexAggregator>,
    /// Sets the CPLEX profile's `scaling`.
    pub scaling: Option<CplexScaling>,
    /// Sets the CPLEX profile's `numerical_emphasis`.
    pub numerical_emphasis: Option<bool>,
    /// Sets the CPLEX profile's `dual_presolve`.
    pub dual_presolve: Option<CplexDualPresolve>,
}

impl CplexAdjustments {
    /// Whether no option is set.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// What a run asks of its solver, whatever the backend. [`StageProfiles::new`] turns it into the
/// profile of each kind of solve.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SolverOptions {
    /// Threads of every solve; `None` keeps the backend's automatic count.
    pub threads: Option<NonZeroU32>,
    /// Method of the LP stages.
    pub lp_methods: LpMethods,
    /// Named set of options the run starts from.
    pub preset: SolverPreset,
    /// CPLEX options set over the preset; only the CPLEX backend accepts any.
    pub cplex_adjustments: CplexAdjustments,
}

/// The profile of each kind of solve of a run: `lp` for the LP and LP-FIXED stages, `milp` for
/// the MILP stage, `cmo` for the LP-CALC-CMO stage. Whoever solves a stage applies its profile
/// before the solve.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct StageProfiles<P> {
    /// Profile of the LP and LP-FIXED stages.
    pub lp: P,
    /// Profile of the MILP stage.
    pub milp: P,
    /// Profile of the LP-CALC-CMO stage.
    pub cmo: P,
}

#[cfg(any(feature = "highs", feature = "cplex"))]
impl StageProfiles<ActiveProfile> {
    /// The profiles of a run on this build's backend: its default profile with, in this order,
    /// `options.threads` (when given) on every stage, `options.preset` on the MILP stage, the
    /// CPLEX adjustments on every stage, and the LP methods on the LP stages. The MILP stage
    /// keeps the backend's default LP method.
    ///
    /// # Errors
    ///
    /// - `UnsupportedLpMethod` when the backend of this build cannot solve LPs by one of the LP
    ///   methods.
    /// - `UnsupportedPreset` when the backend has no such preset.
    /// - `UnsupportedCplexAdjustments` when the adjustments set an option and the backend is not
    ///   CPLEX.
    pub fn new(options: SolverOptions) -> Result<Self, SolverError> {
        let mut base = ActiveProfile::default();
        if let Some(threads) = options.threads {
            base.threads = threads.get();
        }
        let milp = base
            .with_milp_preset(options.preset)?
            .with_cplex_adjustments(options.cplex_adjustments)?;
        let base = base.with_cplex_adjustments(options.cplex_adjustments)?;
        Ok(Self {
            lp: base.with_lp_method(options.lp_methods.lp)?,
            milp,
            cmo: base.with_lp_method(options.lp_methods.cmo)?,
        })
    }
}

/// Configuration profile for `HiGHS` solver options.
///
/// Implements the bounds required by `SolverInterface::Profile`:
/// `Copy + PartialEq + Default + Send`.
#[cfg(feature = "highs")]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HighsProfile {
    /// Primal feasibility tolerance (default: 1e-7).
    pub primal_feasibility_tolerance: f64,

    /// Dual feasibility tolerance (default: 1e-7).
    pub dual_feasibility_tolerance: f64,

    /// Simplex iteration limit (0 = solver heuristic).
    pub simplex_iteration_limit: u32,

    /// Scaling strategy (0 = off, 1 = equilibration, 2 = max value).
    pub simplex_scale_strategy: i32,

    /// Time limit in seconds (0 = unlimited).
    pub time_limit: f64,

    /// Presolve mode (0 = off, 1 = on, 2 = choose).
    pub presolve: i32,

    /// Output log to console (0 = off, 1 = on).
    pub output_flag: bool,

    /// Number of threads `HiGHS` uses (0 = automatic: half the logical CPUs,
    /// rounded up).
    ///
    /// `HiGHS` sizes its thread pool on the first solve of each OS thread and
    /// keeps it: a later solve on the same OS thread whose non-zero value
    /// differs from that size (the automatic one included) makes `HiGHS` fail,
    /// which the `highs` crate turns into a panic. 0 never conflicts.
    ///
    /// `HiGHS` takes the value as an `i32`: one above `i32::MAX` is out of
    /// range, and the `highs` crate panics while setting it. A large value
    /// that the system cannot start `threads - 1` worker threads for aborts
    /// the process on the first solve.
    pub threads: u32,
}

#[cfg(feature = "highs")]
impl Default for HighsProfile {
    fn default() -> Self {
        Self {
            primal_feasibility_tolerance: 1e-7,
            dual_feasibility_tolerance: 1e-7,
            simplex_iteration_limit: 0,
            simplex_scale_strategy: 1, // equilibration scaling
            time_limit: 0.0,           // unlimited
            presolve: 2,               // let HiGHS choose
            output_flag: false,        // suppress solver output
            threads: 0,                // automatic
        }
    }
}

#[cfg(feature = "highs")]
impl HighsProfile {
    /// This profile with `method` for its LPs. The `HiGHS` backend forwards no algorithm option
    /// (only `threads` reaches `HiGHS`), so it offers [`LpMethod::Automatic`] alone.
    ///
    /// # Errors
    ///
    /// `UnsupportedLpMethod` for every other method.
    pub fn with_lp_method(self, method: LpMethod) -> Result<Self, SolverError> {
        match method {
            LpMethod::Automatic => Ok(self),
            LpMethod::BarrierWithCrossover | LpMethod::BarrierWithoutCrossover => {
                Err(SolverError::UnsupportedLpMethod {
                    method,
                    backend: crate::HighsSolver::NAME,
                })
            }
        }
    }

    /// This profile as the MILP stage's under `preset`. `HiGHS` has the standard preset alone.
    ///
    /// # Errors
    ///
    /// `UnsupportedPreset` for every other preset.
    pub fn with_milp_preset(self, preset: SolverPreset) -> Result<Self, SolverError> {
        match preset {
            SolverPreset::Standard => Ok(self),
            SolverPreset::LargeScale => Err(SolverError::UnsupportedPreset {
                preset,
                backend: crate::HighsSolver::NAME,
            }),
        }
    }

    /// This profile with `adjustments`, which `HiGHS` takes only when they set no option.
    ///
    /// # Errors
    ///
    /// `UnsupportedCplexAdjustments` when `adjustments` sets an option.
    pub fn with_cplex_adjustments(
        self,
        adjustments: CplexAdjustments,
    ) -> Result<Self, SolverError> {
        if adjustments.is_empty() {
            Ok(self)
        } else {
            Err(SolverError::UnsupportedCplexAdjustments {
                backend: crate::HighsSolver::NAME,
            })
        }
    }
}

/// How CPLEX schedules its threads (`CPXPARAM_Parallel`).
#[cfg(feature = "cplex")]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CplexParallelMode {
    /// The same model, parameters and thread count give the same search path and result on
    /// every run. labdessem's default.
    #[default]
    Deterministic,
    /// Threads synchronize less: often faster, but results may vary between runs.
    Opportunistic,
    /// CPLEX chooses between the two (CPLEX's own default).
    Auto,
}

/// Algorithm CPLEX uses for an LP (`CPXPARAM_LPMethod`). In the C API it does not apply to a
/// MIP, whose first relaxation follows `CPXPARAM_MIP_Strategy_StartAlgorithm`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CplexLpMethod {
    /// CPLEX chooses (its default).
    #[default]
    Automatic,
    /// Primal simplex.
    Primal,
    /// Dual simplex.
    Dual,
    /// Network simplex.
    Network,
    /// Barrier.
    Barrier,
    /// Sifting.
    Sifting,
    /// Several algorithms at once; the first to finish wins.
    Concurrent,
}

/// Which kind of solution an LP solve ends with (`CPXPARAM_SolutionType`). It does not apply to
/// a MIP.
#[cfg(feature = "cplex")]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CplexSolutionType {
    /// CPLEX chooses (its default).
    #[default]
    Automatic,
    /// A basic solution: after the barrier, CPLEX runs crossover.
    Basic,
    /// No basic solution is required: the barrier stops without crossover, and the solution
    /// has no basis.
    NonBasic,
}

/// How CPLEX scales the problem before solving it (`CPXPARAM_Read_Scale`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CplexScaling {
    /// No scaling (-1).
    None,
    /// Equilibration scaling (0, CPLEX's default).
    #[default]
    Equilibration,
    /// More aggressive scaling (1).
    Aggressive,
}

/// Whether presolve hands the optimizer the primal or the dual problem
/// (`CPXPARAM_Preprocessing_Dual`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CplexDualPresolve {
    /// CPLEX chooses (0, its default).
    #[default]
    Automatic,
    /// Always the primal (-1).
    Off,
    /// The dual (1).
    On,
}

/// How many times presolve applies the aggregator (`CPXPARAM_Preprocessing_Aggregator`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CplexAggregator {
    /// CPLEX chooses (-1, its default): once for an LP, as often as useful for a MIP.
    #[default]
    Automatic,
    /// No aggregator (0).
    Off,
    /// At most this many times. A value above `i32::MAX` is out of CPLEX's range: the next
    /// solve returns `SolverError::InternalError`.
    Passes(NonZeroU32),
}

/// What the MIP search favors (`CPXPARAM_Emphasis_MIP`). Every value still proves optimality
/// within the gaps, or infeasibility.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CplexMipEmphasis {
    /// Balance optimality and feasibility (CPLEX's default).
    #[default]
    Balanced,
    /// Find feasible solutions early.
    Feasibility,
    /// Prove optimality, finding feasible solutions less rapidly.
    Optimality,
    /// Move the best bound.
    BestBound,
    /// Find high-quality feasible solutions hidden deep in the tree.
    HiddenFeasibility,
    /// Find solutions through heuristics.
    Heuristic,
}

/// Algorithm CPLEX uses for the relaxations at the nodes of a MIP
/// (`CPXPARAM_MIP_Strategy_SubAlgorithm`). The concurrent optimizer is not offered there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CplexNodeAlgorithm {
    /// CPLEX chooses (its default).
    #[default]
    Automatic,
    /// Primal simplex.
    Primal,
    /// Dual simplex.
    Dual,
    /// Network simplex.
    Network,
    /// Barrier.
    Barrier,
    /// Sifting.
    Sifting,
}

/// How hard MIP presolve probes binary variables (`CPXPARAM_MIP_Strategy_Probe`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CplexProbing {
    /// No probing (-1).
    Off,
    /// CPLEX chooses (0, its default).
    #[default]
    Automatic,
    /// Moderate probing (1).
    Moderate,
    /// Aggressive probing (2).
    Aggressive,
    /// Very aggressive probing (3).
    VeryAggressive,
}

/// Configuration profile for CPLEX.
///
/// Every field is forwarded to CPLEX: the backend sets each one explicitly at the first solve
/// and, afterwards, the fields that changed since the profile it last applied. Defaults are
/// CPLEX's documented defaults, except [`parallel_mode`](Self::parallel_mode), which is
/// deterministic so that two runs of the same case give the same result.
///
/// No field turns on CPLEX's memory emphasis (`CPXPARAM_Emphasis_Memory`) or node files
/// (`CPXPARAM_MIP_Strategy_File`): with either, CPLEX may write the branch-and-cut tree to disk,
/// and a run keeps its working data in memory.
///
/// Implements the bounds required by `SolverInterface::Profile`:
/// `Copy + PartialEq + Default + Send`.
#[cfg(feature = "cplex")]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CplexProfile {
    /// Threads CPLEX may use (`CPXPARAM_Threads`); 0 lets CPLEX choose (its default). A value
    /// above `i32::MAX` is out of CPLEX's range: the next solve returns
    /// `SolverError::InternalError`.
    pub threads: u32,

    /// Thread scheduling (`CPXPARAM_Parallel`). Default: deterministic.
    pub parallel_mode: CplexParallelMode,

    /// Primal feasibility tolerance of the simplex (`CPXPARAM_Simplex_Tolerances_Feasibility`).
    /// Default 1e-6; CPLEX accepts 1e-9 to 1e-1.
    pub feasibility_tolerance: f64,

    /// Reduced-cost (optimality) tolerance of the simplex
    /// (`CPXPARAM_Simplex_Tolerances_Optimality`). Default 1e-6; CPLEX accepts 1e-9 to 1e-1.
    pub optimality_tolerance: f64,

    /// Relative MIP gap at which a MIP solve stops (`CPXPARAM_MIP_Tolerances_MIPGap`).
    /// Default 1e-4.
    pub mip_relative_gap: f64,

    /// Presolve (`CPXPARAM_Preprocessing_Presolve`). Default on.
    pub presolve: bool,

    /// LP algorithm (`CPXPARAM_LPMethod`). Default automatic.
    pub lp_method: CplexLpMethod,

    /// Kind of solution an LP solve ends with (`CPXPARAM_SolutionType`). Default automatic.
    pub solution_type: CplexSolutionType,

    /// CPLEX's log on standard output (`CPXPARAM_ScreenOutput`). Default off.
    pub screen_output: bool,

    /// Complementarity tolerance at which the barrier stops (`CPXPARAM_Barrier_ConvergeTol`).
    /// Default 1e-8; CPLEX accepts 1e-12 and above.
    pub barrier_convergence_tolerance: f64,

    /// Scaling (`CPXPARAM_Read_Scale`). Default equilibration.
    pub scaling: CplexScaling,

    /// Extreme care in numerical computations (`CPXPARAM_Emphasis_Numerical`), at a cost in
    /// time per iteration and memory. Default off.
    pub numerical_emphasis: bool,

    /// Primal or dual problem after presolve (`CPXPARAM_Preprocessing_Dual`). Default
    /// automatic.
    pub dual_presolve: CplexDualPresolve,

    /// Aggregator passes of presolve, LP and MIP (`CPXPARAM_Preprocessing_Aggregator`).
    /// Default automatic.
    pub aggregator: CplexAggregator,

    /// MIP emphasis (`CPXPARAM_Emphasis_MIP`). Default balanced.
    pub mip_emphasis: CplexMipEmphasis,

    /// Algorithm for the root relaxation of a MIP (`CPXPARAM_MIP_Strategy_StartAlgorithm`).
    /// Default automatic, which CPLEX documents as the concurrent optimizer for a MILP root.
    pub mip_start_algorithm: CplexLpMethod,

    /// Algorithm for the relaxations at the nodes of a MIP
    /// (`CPXPARAM_MIP_Strategy_SubAlgorithm`). Default automatic (dual simplex for a MILP).
    pub mip_node_algorithm: CplexNodeAlgorithm,

    /// Probing of MIP presolve (`CPXPARAM_MIP_Strategy_Probe`). Default automatic.
    pub probing: CplexProbing,

    /// Distance from an integer within which a MIP value counts as integral
    /// (`CPXPARAM_MIP_Tolerances_Integrality`). Default 1e-5; CPLEX accepts 0 to 0.5.
    pub integrality_tolerance: f64,

    /// Absolute MIP gap at which a MIP solve stops (`CPXPARAM_MIP_Tolerances_AbsMIPGap`).
    /// Default 1e-6.
    pub mip_absolute_gap: f64,

    /// Work limit of a solve, in CPLEX's deterministic ticks (`CPXPARAM_DetTimeLimit`); `None`
    /// (the default) sets none. A solve that reaches it returns
    /// `SolverError::DeterministicTimeLimitExceeded`. Ticks measure work, so the limit stops
    /// a solve at the same point on every run, whatever the machine's speed.
    pub deterministic_time_limit: Option<f64>,

    /// Megabytes the branch-and-cut tree of a MIP may use (`CPXPARAM_MIP_Limits_TreeMemory`);
    /// `None` (the default) sets none. A MIP solve that reaches it returns
    /// `SolverError::TreeMemoryLimitExceeded`.
    pub tree_memory_limit: Option<f64>,

    /// Megabytes of working memory CPLEX uses before it compresses what it keeps
    /// (`CPXPARAM_WorkMem`). Default 2048.
    pub work_memory: f64,
}

/// The value CPLEX documents as the default of its limits: no limit.
#[cfg(feature = "cplex")]
pub(crate) const CPLEX_NO_LIMIT: f64 = 1e75;

#[cfg(feature = "cplex")]
impl Default for CplexProfile {
    fn default() -> Self {
        Self {
            threads: 0,
            parallel_mode: CplexParallelMode::Deterministic,
            feasibility_tolerance: 1e-6,
            optimality_tolerance: 1e-6,
            mip_relative_gap: 1e-4,
            presolve: true,
            lp_method: CplexLpMethod::Automatic,
            solution_type: CplexSolutionType::Automatic,
            screen_output: false,
            barrier_convergence_tolerance: 1e-8,
            scaling: CplexScaling::Equilibration,
            numerical_emphasis: false,
            dual_presolve: CplexDualPresolve::Automatic,
            aggregator: CplexAggregator::Automatic,
            mip_emphasis: CplexMipEmphasis::Balanced,
            mip_start_algorithm: CplexLpMethod::Automatic,
            mip_node_algorithm: CplexNodeAlgorithm::Automatic,
            probing: CplexProbing::Automatic,
            integrality_tolerance: 1e-5,
            mip_absolute_gap: 1e-6,
            deterministic_time_limit: None,
            tree_memory_limit: None,
            work_memory: 2048.0,
        }
    }
}

#[cfg(feature = "cplex")]
impl CplexProfile {
    /// This profile with `method` for its LPs: `Automatic` sets `lp_method` and `solution_type`
    /// to CPLEX's defaults (automatic), `BarrierWithCrossover` the barrier and a basic solution,
    /// `BarrierWithoutCrossover` the barrier and a non-basic solution.
    ///
    /// # Errors
    ///
    /// None: CPLEX offers every [`LpMethod`]. The `Result` matches the other backends'.
    pub fn with_lp_method(self, method: LpMethod) -> Result<Self, SolverError> {
        let (lp_method, solution_type) = match method {
            LpMethod::Automatic => (CplexLpMethod::Automatic, CplexSolutionType::Automatic),
            LpMethod::BarrierWithCrossover => (CplexLpMethod::Barrier, CplexSolutionType::Basic),
            LpMethod::BarrierWithoutCrossover => {
                (CplexLpMethod::Barrier, CplexSolutionType::NonBasic)
            }
        };
        Ok(Self {
            lp_method,
            solution_type,
            ..self
        })
    }

    /// This profile as the MILP stage's under `preset`: `Standard` changes nothing,
    /// `LargeScale` sets [`mip_start_algorithm`](Self::mip_start_algorithm) to the barrier.
    ///
    /// # Errors
    ///
    /// None: CPLEX offers every [`SolverPreset`]. The `Result` matches the other backends'.
    pub fn with_milp_preset(self, preset: SolverPreset) -> Result<Self, SolverError> {
        Ok(match preset {
            SolverPreset::Standard => self,
            SolverPreset::LargeScale => Self {
                mip_start_algorithm: CplexLpMethod::Barrier,
                ..self
            },
        })
    }

    /// This profile with each option `adjustments` sets.
    ///
    /// # Errors
    ///
    /// None: CPLEX takes every adjustment. The `Result` matches the other backends'.
    pub fn with_cplex_adjustments(
        self,
        adjustments: CplexAdjustments,
    ) -> Result<Self, SolverError> {
        let CplexAdjustments {
            mip_start_algorithm,
            mip_node_algorithm,
            mip_emphasis,
            probing,
            aggregator,
            scaling,
            numerical_emphasis,
            dual_presolve,
        } = adjustments;
        Ok(Self {
            mip_start_algorithm: mip_start_algorithm.unwrap_or(self.mip_start_algorithm),
            mip_node_algorithm: mip_node_algorithm.unwrap_or(self.mip_node_algorithm),
            mip_emphasis: mip_emphasis.unwrap_or(self.mip_emphasis),
            probing: probing.unwrap_or(self.probing),
            aggregator: aggregator.unwrap_or(self.aggregator),
            scaling: scaling.unwrap_or(self.scaling),
            numerical_emphasis: numerical_emphasis.unwrap_or(self.numerical_emphasis),
            dual_presolve: dual_presolve.unwrap_or(self.dual_presolve),
            ..self
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    #[cfg(feature = "highs")]
    use super::HighsProfile;
    #[cfg(any(feature = "highs", feature = "cplex"))]
    use super::{
        CplexAdjustments, CplexAggregator, CplexDualPresolve, CplexLpMethod, CplexMipEmphasis,
        CplexNodeAlgorithm, CplexProbing, CplexScaling, LpMethod, LpMethods, SolverOptions,
        SolverPreset, StageProfiles,
    };
    #[cfg(any(feature = "highs", feature = "cplex"))]
    use crate::ActiveProfile;
    #[cfg(feature = "highs")]
    use crate::SolverError;
    #[cfg(any(feature = "highs", feature = "cplex"))]
    use std::num::NonZeroU32;

    #[test]
    #[cfg(feature = "highs")]
    fn profile_is_copy() {
        let p1 = HighsProfile::default();
        let p2 = p1; // Copy
        assert_eq!(p1, p2);
    }

    #[test]
    #[cfg(feature = "highs")]
    fn profile_is_send() {
        fn assert_send<T: Send>() {}
        assert_send::<HighsProfile>();
    }

    #[test]
    #[cfg(feature = "highs")]
    fn profile_default_tolerances() {
        let p = HighsProfile::default();
        assert!(p.primal_feasibility_tolerance < 1e-6);
        assert!(p.dual_feasibility_tolerance < 1e-6);
    }

    #[test]
    #[cfg(feature = "highs")]
    fn profile_default_values() {
        let p = HighsProfile::default();
        assert_eq!(p.simplex_iteration_limit, 0);
        assert_eq!(p.simplex_scale_strategy, 1);
        assert!((p.time_limit - 0.0).abs() < f64::EPSILON);
        assert_eq!(p.presolve, 2);
        assert!(!p.output_flag);
    }

    #[test]
    #[cfg(feature = "highs")]
    fn profile_default_threads_is_automatic() {
        // 0 is HiGHS's "automatic" and the only value the backend does not forward.
        assert_eq!(HighsProfile::default().threads, 0);
    }

    #[test]
    #[cfg(feature = "cplex")]
    fn cplex_profile_defaults_are_cplex_defaults_but_deterministic() {
        use super::{
            CplexAggregator, CplexDualPresolve, CplexLpMethod, CplexMipEmphasis,
            CplexNodeAlgorithm, CplexParallelMode, CplexProbing, CplexProfile, CplexScaling,
            CplexSolutionType,
        };

        // The defaults IBM documents for CPLEX 22.1.1.
        let profile = CplexProfile::default();
        assert_eq!(profile.threads, 0);
        assert_eq!(profile.parallel_mode, CplexParallelMode::Deterministic);
        assert_eq!(profile.feasibility_tolerance, 1e-6);
        assert_eq!(profile.optimality_tolerance, 1e-6);
        assert_eq!(profile.mip_relative_gap, 1e-4);
        assert!(profile.presolve);
        assert_eq!(profile.lp_method, CplexLpMethod::Automatic);
        assert_eq!(profile.solution_type, CplexSolutionType::Automatic);
        assert!(!profile.screen_output);
        assert_eq!(profile.barrier_convergence_tolerance, 1e-8);
        assert_eq!(profile.scaling, CplexScaling::Equilibration);
        assert!(!profile.numerical_emphasis);
        assert_eq!(profile.dual_presolve, CplexDualPresolve::Automatic);
        assert_eq!(profile.aggregator, CplexAggregator::Automatic);
        assert_eq!(profile.mip_emphasis, CplexMipEmphasis::Balanced);
        assert_eq!(profile.mip_start_algorithm, CplexLpMethod::Automatic);
        assert_eq!(profile.mip_node_algorithm, CplexNodeAlgorithm::Automatic);
        assert_eq!(profile.probing, CplexProbing::Automatic);
        assert_eq!(profile.integrality_tolerance, 1e-5);
        assert_eq!(profile.mip_absolute_gap, 1e-6);
        assert_eq!(profile.deterministic_time_limit, None);
        assert_eq!(profile.tree_memory_limit, None);
        assert_eq!(profile.work_memory, 2048.0);
    }

    /// Adjustments that set every option, each to a value other than CPLEX's default.
    #[cfg(any(feature = "highs", feature = "cplex"))]
    fn every_adjustment() -> CplexAdjustments {
        CplexAdjustments {
            mip_start_algorithm: Some(CplexLpMethod::Dual),
            mip_node_algorithm: Some(CplexNodeAlgorithm::Primal),
            mip_emphasis: Some(CplexMipEmphasis::Optimality),
            probing: Some(CplexProbing::Off),
            aggregator: Some(CplexAggregator::Off),
            scaling: Some(CplexScaling::Aggressive),
            numerical_emphasis: Some(true),
            dual_presolve: Some(CplexDualPresolve::On),
        }
    }

    #[test]
    #[cfg(any(feature = "highs", feature = "cplex"))]
    fn default_options_give_the_default_profile_to_every_stage() {
        // The behavior from before `SolverOptions` existed: nothing differs from the default.
        let profiles = StageProfiles::new(SolverOptions::default()).unwrap();
        assert_eq!(profiles.lp, ActiveProfile::default());
        assert_eq!(profiles.milp, ActiveProfile::default());
        assert_eq!(profiles.cmo, ActiveProfile::default());
    }

    #[test]
    #[cfg(any(feature = "highs", feature = "cplex"))]
    fn threads_reach_every_kind_of_solve() {
        let profiles = StageProfiles::new(SolverOptions {
            threads: NonZeroU32::new(3),
            ..SolverOptions::default()
        })
        .unwrap();
        assert_eq!(profiles.lp.threads, 3);
        assert_eq!(profiles.milp.threads, 3);
        assert_eq!(profiles.cmo.threads, 3);
    }

    #[test]
    #[cfg(any(feature = "highs", feature = "cplex"))]
    fn adjustments_are_empty_until_an_option_is_set() {
        assert!(CplexAdjustments::default().is_empty());
        assert!(
            !CplexAdjustments {
                numerical_emphasis: Some(false),
                ..CplexAdjustments::default()
            }
            .is_empty(),
            "an option set to CPLEX's default is still set"
        );
    }

    #[test]
    #[cfg(feature = "highs")]
    fn highs_rejects_the_barrier_lp_methods_on_either_lp_stage() {
        for method in [
            LpMethod::BarrierWithCrossover,
            LpMethod::BarrierWithoutCrossover,
        ] {
            for lp_methods in [
                LpMethods {
                    lp: method,
                    cmo: LpMethod::Automatic,
                },
                LpMethods {
                    lp: LpMethod::Automatic,
                    cmo: method,
                },
            ] {
                assert!(matches!(
                    StageProfiles::new(SolverOptions {
                        lp_methods,
                        ..SolverOptions::default()
                    }),
                    Err(SolverError::UnsupportedLpMethod {
                        method: rejected,
                        backend: "HiGHS",
                    }) if rejected == method
                ));
            }
        }
    }

    #[test]
    #[cfg(feature = "highs")]
    fn highs_rejects_the_large_scale_preset() {
        assert!(matches!(
            StageProfiles::new(SolverOptions {
                preset: SolverPreset::LargeScale,
                ..SolverOptions::default()
            }),
            Err(SolverError::UnsupportedPreset {
                preset: SolverPreset::LargeScale,
                backend: "HiGHS",
            })
        ));
    }

    #[test]
    #[cfg(feature = "highs")]
    fn highs_rejects_each_cplex_adjustment() {
        let all = every_adjustment();
        let none = CplexAdjustments::default();
        for adjustments in [
            CplexAdjustments {
                mip_start_algorithm: all.mip_start_algorithm,
                ..none
            },
            CplexAdjustments {
                mip_node_algorithm: all.mip_node_algorithm,
                ..none
            },
            CplexAdjustments {
                mip_emphasis: all.mip_emphasis,
                ..none
            },
            CplexAdjustments {
                probing: all.probing,
                ..none
            },
            CplexAdjustments {
                aggregator: all.aggregator,
                ..none
            },
            CplexAdjustments {
                scaling: all.scaling,
                ..none
            },
            CplexAdjustments {
                numerical_emphasis: all.numerical_emphasis,
                ..none
            },
            CplexAdjustments {
                dual_presolve: all.dual_presolve,
                ..none
            },
        ] {
            assert!(
                matches!(
                    StageProfiles::new(SolverOptions {
                        cplex_adjustments: adjustments,
                        ..SolverOptions::default()
                    }),
                    Err(SolverError::UnsupportedCplexAdjustments { backend: "HiGHS" })
                ),
                "{adjustments:?}"
            );
        }
    }

    #[test]
    #[cfg(feature = "cplex")]
    fn cplex_maps_each_lp_method_to_its_lp_stages_only() {
        use super::CplexSolutionType;

        let cplex = |method| match method {
            LpMethod::Automatic => (CplexLpMethod::Automatic, CplexSolutionType::Automatic),
            LpMethod::BarrierWithCrossover => (CplexLpMethod::Barrier, CplexSolutionType::Basic),
            LpMethod::BarrierWithoutCrossover => {
                (CplexLpMethod::Barrier, CplexSolutionType::NonBasic)
            }
        };
        let methods = [
            LpMethod::Automatic,
            LpMethod::BarrierWithCrossover,
            LpMethod::BarrierWithoutCrossover,
        ];
        for lp in methods {
            for cmo in methods {
                let profiles = StageProfiles::new(SolverOptions {
                    threads: NonZeroU32::new(2),
                    lp_methods: LpMethods { lp, cmo },
                    ..SolverOptions::default()
                })
                .unwrap();
                for (profile, method, stage) in
                    [(profiles.lp, lp, "LP"), (profiles.cmo, cmo, "CMO")]
                {
                    let (lp_method, solution_type) = cplex(method);
                    assert_eq!(
                        profile,
                        ActiveProfile {
                            threads: 2,
                            lp_method,
                            solution_type,
                            ..ActiveProfile::default()
                        },
                        "{stage} of {lp}/{cmo}"
                    );
                }
                assert_eq!(
                    profiles.milp,
                    ActiveProfile {
                        threads: 2,
                        ..ActiveProfile::default()
                    },
                    "{lp}/{cmo}: the MILP keeps CPLEX's defaults"
                );
            }
        }
    }

    #[test]
    #[cfg(feature = "cplex")]
    fn the_large_scale_preset_puts_the_barrier_on_the_milp_root_alone() {
        let profiles = StageProfiles::new(SolverOptions {
            preset: SolverPreset::LargeScale,
            ..SolverOptions::default()
        })
        .unwrap();
        assert_eq!(
            profiles.milp,
            ActiveProfile {
                mip_start_algorithm: CplexLpMethod::Barrier,
                ..ActiveProfile::default()
            }
        );
        assert_eq!(profiles.lp, ActiveProfile::default());
        assert_eq!(profiles.cmo, ActiveProfile::default());
    }

    #[test]
    #[cfg(feature = "cplex")]
    fn cplex_adjustments_reach_every_stage_over_the_preset() {
        // `every_adjustment` moves the MILP root to the dual simplex, over the preset's barrier.
        let adjusted = ActiveProfile {
            mip_start_algorithm: CplexLpMethod::Dual,
            mip_node_algorithm: CplexNodeAlgorithm::Primal,
            mip_emphasis: CplexMipEmphasis::Optimality,
            probing: CplexProbing::Off,
            aggregator: CplexAggregator::Off,
            scaling: CplexScaling::Aggressive,
            numerical_emphasis: true,
            dual_presolve: CplexDualPresolve::On,
            ..ActiveProfile::default()
        };
        let profiles = StageProfiles::new(SolverOptions {
            preset: SolverPreset::LargeScale,
            cplex_adjustments: every_adjustment(),
            ..SolverOptions::default()
        })
        .unwrap();
        assert_eq!(profiles.lp, adjusted);
        assert_eq!(profiles.milp, adjusted);
        assert_eq!(profiles.cmo, adjusted);
    }

    #[test]
    #[cfg(feature = "cplex")]
    fn an_unset_adjustment_keeps_the_preset_value() {
        let profiles = StageProfiles::new(SolverOptions {
            preset: SolverPreset::LargeScale,
            cplex_adjustments: CplexAdjustments {
                probing: Some(CplexProbing::Off),
                ..CplexAdjustments::default()
            },
            ..SolverOptions::default()
        })
        .unwrap();
        assert_eq!(profiles.milp.mip_start_algorithm, CplexLpMethod::Barrier);
        assert_eq!(profiles.milp.probing, CplexProbing::Off);
    }
}
