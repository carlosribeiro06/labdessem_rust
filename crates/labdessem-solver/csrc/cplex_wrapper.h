/*
 * Thin C layer between labdessem-solver and the IBM ILOG CPLEX callable library.
 *
 * Rust declares only the functions below (src/cplex_ffi.rs). Every CPLEX constant (status codes,
 * parameter ids, CPX_INFBOUND, sense and bound characters, problem types, basis codes) is read
 * from the real <ilcplex/cplex.h> here and translated into the wrapper's own codes, which this
 * header fixes. src/cplex_ffi.rs mirrors those codes; its tests check the two copies agree.
 *
 * Conventions shared by every call:
 *   - Bounds use IEEE infinities. A value at or beyond +-CPX_INFBOUND is sent as +-CPX_INFBOUND.
 *   - Rows are given as lower/upper bounds and classified here:
 *       both infinite        -> 'L', rhs = CPX_INFBOUND (kept, so row and dual indices align)
 *       lower infinite       -> 'L', rhs = upper
 *       upper infinite       -> 'G', rhs = lower
 *       lower == upper       -> 'E', rhs = lower
 *       lower <  upper       -> 'R', rhs = lower, range = upper - lower
 *       anything else (NaN, lower > upper, lower = +inf, upper = -inf) -> LDW_ERR_ROW_BOUNDS
 *     A call that reports LDW_ERR_ROW_BOUNDS changed nothing in the problem.
 *   - Scratch arrays are owned and sized by the caller, so no call allocates.
 *   - Duals follow labdessem's convention (see SolverInterface::solve): each row's dual is the
 *     CPLEX dual of its a.x <= b form. 'L' and 'E' rows keep CPLEX's pi; 'G' rows, and 'R' rows
 *     whose lower side is active (pi > 0), are negated.
 *   - Basis codes are the BasisStatus discriminants. For a row they describe its activity a.x:
 *     LOWER = at its lower bound, UPPER = at its upper bound, BASIC = between.
 */
#ifndef LABDESSEM_CPLEX_WRAPPER_H
#define LABDESSEM_CPLEX_WRAPPER_H

/* Opaque handle: one CPLEX environment and one problem object. */
typedef struct ldw_cplex ldw_cplex;

/* Return codes. */
enum {
    LDW_OK = 0,
    /* A CPLEX call failed: ldw_cplex_error_code and ldw_cplex_message describe it. */
    LDW_ERR_CPLEX = 1,
    /* A row's bounds admit no value or are NaN: *bad_row names it. */
    LDW_ERR_ROW_BOUNDS = 2,
    /* malloc failed in ldw_cplex_open. */
    LDW_ERR_ALLOC = 3,
    /* A basis code outside the LDW_BASIS_* range was passed to ldw_cplex_copy_basis. */
    LDW_ERR_BASIS_CODE = 4,
    /* ldw_cplex_set_* or ldw_cplex_get_* got an unknown parameter or value code. */
    LDW_ERR_PARAM = 5,
    /* The counts passed to a read differ from the problem's column or row count. */
    LDW_ERR_DIMENSIONS = 6,
    /* The log could not be created or written: ldw_cplex_message gives the reason (strerror). */
    LDW_ERR_LOG = 7,
};

/* Outcome of ldw_cplex_optimize, from the CPLEX solution status. */
enum {
    LDW_OUTCOME_OPTIMAL = 0,
    LDW_OUTCOME_INFEASIBLE = 1,
    LDW_OUTCOME_UNBOUNDED = 2,
    LDW_OUTCOME_INF_OR_UNBD = 3,
    LDW_OUTCOME_NUMERICAL = 4,
    LDW_OUTCOME_ITERATION_LIMIT = 5,
    LDW_OUTCOME_TIME_LIMIT = 6,
    /* A known status that stops short of an answer: user abort, objective, node or solution
     * limits, CPLEX failures, feasible but not proved optimal. */
    LDW_OUTCOME_NOT_SOLVED = 7,
    /* A status this wrapper does not know. */
    LDW_OUTCOME_UNKNOWN = 8,
    /* The deterministic time limit (CPXPARAM_DetTimeLimit) stopped the solve. */
    LDW_OUTCOME_DET_TIME_LIMIT = 9,
    /* The tree memory limit (CPXPARAM_MIP_Limits_TreeMemory) stopped the MIP solve. */
    LDW_OUTCOME_TREE_MEMORY_LIMIT = 10,
};

/* Basis codes (the BasisStatus discriminants). */
enum {
    LDW_BASIS_LOWER = 0,
    LDW_BASIS_BASIC = 1,
    LDW_BASIS_UPPER = 2,
    LDW_BASIS_FREE = 3,
    LDW_BASIS_NONBASIC = 4,
};

/* Parameters the backend sets. */
enum {
    LDW_PARAM_THREADS = 0,          /* int: CPXPARAM_Threads, 0 = CPLEX chooses */
    LDW_PARAM_PARALLEL_MODE = 1,    /* int: CPXPARAM_Parallel, an LDW_PARALLEL_* code */
    LDW_PARAM_FEASIBILITY_TOL = 2,  /* double: CPXPARAM_Simplex_Tolerances_Feasibility */
    LDW_PARAM_OPTIMALITY_TOL = 3,   /* double: CPXPARAM_Simplex_Tolerances_Optimality */
    LDW_PARAM_MIP_REL_GAP = 4,      /* double: CPXPARAM_MIP_Tolerances_MIPGap */
    LDW_PARAM_PRESOLVE = 5,         /* int: CPXPARAM_Preprocessing_Presolve, 0 = off, 1 = on */
    LDW_PARAM_LP_METHOD = 6,        /* int: CPXPARAM_LPMethod, an LDW_LP_METHOD_* code */
    LDW_PARAM_SCREEN_OUTPUT = 7,    /* int: CPXPARAM_ScreenOutput, 0 = off, 1 = on */
    LDW_PARAM_ADVANCE = 8,          /* int: CPXPARAM_Advance, 0 = ignore starting info, 1 = use it */
    LDW_PARAM_SOLUTION_TYPE = 9,    /* int: CPXPARAM_SolutionType, an LDW_SOLUTION_TYPE_* code */
    LDW_PARAM_BARRIER_CONVERGE_TOL = 10, /* double: CPXPARAM_Barrier_ConvergeTol */
    LDW_PARAM_SCALING = 11,         /* int: CPXPARAM_Read_Scale, -1 none, 0 equilibration, 1 more */
    LDW_PARAM_NUMERICAL_EMPHASIS = 12, /* int: CPXPARAM_Emphasis_Numerical, 0 = off, 1 = on */
    LDW_PARAM_DUAL_PRESOLVE = 13,   /* int: CPXPARAM_Preprocessing_Dual, -1 off, 0 auto, 1 on */
    LDW_PARAM_AGGREGATOR = 14,      /* int: CPXPARAM_Preprocessing_Aggregator, -1 auto, n >= 0 */
    LDW_PARAM_MIP_EMPHASIS = 15,    /* int: CPXPARAM_Emphasis_MIP, an LDW_MIP_EMPHASIS_* code */
    LDW_PARAM_MIP_START_ALGORITHM = 16, /* int: CPXPARAM_MIP_Strategy_StartAlgorithm, an
                                         * LDW_LP_METHOD_* code */
    LDW_PARAM_MIP_NODE_ALGORITHM = 17, /* int: CPXPARAM_MIP_Strategy_SubAlgorithm, an
                                        * LDW_LP_METHOD_* code other than CONCURRENT */
    LDW_PARAM_PROBING = 18,         /* int: CPXPARAM_MIP_Strategy_Probe, -1 off, 0 auto, 1 to 3 */
    LDW_PARAM_INTEGRALITY_TOL = 19, /* double: CPXPARAM_MIP_Tolerances_Integrality */
    LDW_PARAM_MIP_ABS_GAP = 20,     /* double: CPXPARAM_MIP_Tolerances_AbsMIPGap */
    LDW_PARAM_DET_TIME_LIMIT = 21,  /* double: CPXPARAM_DetTimeLimit, in ticks */
    LDW_PARAM_TREE_MEMORY_LIMIT = 22, /* double: CPXPARAM_MIP_Limits_TreeMemory, in megabytes */
    LDW_PARAM_WORK_MEMORY = 23,     /* double: CPXPARAM_WorkMem, in megabytes */
};
/*
 * SCALING, DUAL_PRESOLVE, AGGREGATOR and PROBING take the numbers IBM documents for them, which
 * cplex.h does not name; the wrapper checks their range.
 */

enum {
    LDW_PARALLEL_DETERMINISTIC = 0,
    LDW_PARALLEL_OPPORTUNISTIC = 1,
    LDW_PARALLEL_AUTO = 2,
};

enum {
    LDW_LP_METHOD_AUTOMATIC = 0,
    LDW_LP_METHOD_PRIMAL = 1,
    LDW_LP_METHOD_DUAL = 2,
    LDW_LP_METHOD_NETWORK = 3,
    LDW_LP_METHOD_BARRIER = 4,
    LDW_LP_METHOD_SIFTING = 5,
    LDW_LP_METHOD_CONCURRENT = 6,
};

enum {
    LDW_MIP_EMPHASIS_BALANCED = 0,
    LDW_MIP_EMPHASIS_FEASIBILITY = 1,
    LDW_MIP_EMPHASIS_OPTIMALITY = 2,
    LDW_MIP_EMPHASIS_BEST_BOUND = 3,
    LDW_MIP_EMPHASIS_HIDDEN_FEASIBILITY = 4,
    LDW_MIP_EMPHASIS_HEURISTIC = 5,
};

enum {
    LDW_SOLUTION_TYPE_AUTOMATIC = 0,
    LDW_SOLUTION_TYPE_BASIC = 1,
    LDW_SOLUTION_TYPE_NONBASIC = 2,
};

/* Version of the CPLEX headers the wrapper was compiled against (CPX_VERSION). */
void ldw_cplex_version(int *version, int *release, int *modification, int *fix);

/*
 * Opens a CPLEX environment and an empty problem. On LDW_OK, *out owns both. On LDW_ERR_CPLEX,
 * *out is a handle that only reports the error (read it, then close it). On LDW_ERR_ALLOC, *out
 * is NULL.
 */
int ldw_cplex_open(ldw_cplex **out);

/* Frees the problem, closes the environment, closes the log and frees the handle. Accepts NULL. */
void ldw_cplex_close(ldw_cplex *h);

/*
 * Creates (or truncates) the text file at path and, from now on, writes there every message of
 * CPLEX's four channels (results, warning, error, log), each one flushed as it arrives, so that
 * the file follows the run. LDW_ERR_LOG when the file cannot be created; LDW_ERR_CPLEX when CPLEX
 * refuses the message destination. Call it at most once per handle.
 */
int ldw_cplex_open_log(ldw_cplex *h, const char *path);

/* Writes line and a newline to the log, flushed. Does nothing without a log. */
void ldw_cplex_log_note(ldw_cplex *h, const char *line);

/*
 * LDW_OK while every write to the log has succeeded, or without a log. After a failed write,
 * the log gets nothing more and this returns LDW_ERR_LOG, with the first failure's reason.
 */
int ldw_cplex_log_status(ldw_cplex *h);

/* CPLEX error code of the last LDW_ERR_CPLEX, or 0. */
int ldw_cplex_error_code(const ldw_cplex *h);

/*
 * NUL-terminated text of the last LDW_ERR_CPLEX, or of the status the last ldw_cplex_optimize
 * reached. Owned by the handle; valid until the next call on it.
 */
const char *ldw_cplex_message(const ldw_cplex *h);

int ldw_cplex_set_int(ldw_cplex *h, int param, int value);
int ldw_cplex_set_double(ldw_cplex *h, int param, double value);
int ldw_cplex_get_int(ldw_cplex *h, int param, int *value);
int ldw_cplex_get_double(ldw_cplex *h, int param, double *value);

/*
 * Replaces the problem with a fresh one holding the given LP, minimized. CSC matrix: column j
 * holds entries col_starts[j] .. col_starts[j + 1] - 1 of row_indices/values. binary is NULL for
 * an LP; otherwise binary[j] != 0 marks column j binary and the problem becomes a MIP.
 * Scratch: matcnt, lb, ub, ctype hold num_cols entries; sense, rhs, rngval hold num_rows.
 */
int ldw_cplex_copy_lp(ldw_cplex *h, int num_cols, int num_rows, const double *objective,
                      const int *col_starts, const int *row_indices, const double *values,
                      const double *col_lower, const double *col_upper, const double *row_lower,
                      const double *row_upper, const unsigned char *binary, int *matcnt,
                      double *lb, double *ub, char *ctype, char *sense, double *rhs,
                      double *rngval, int *bad_row);

/*
 * Appends num_rows rows. CSR matrix: row i holds entries row_starts[i] .. row_starts[i + 1] - 1
 * of col_indices/values. Scratch: sense, rhs, rngval, range_rows hold num_rows entries.
 */
int ldw_cplex_add_rows(ldw_cplex *h, int num_rows, const int *row_starts, const int *col_indices,
                       const double *values, const double *row_lower, const double *row_upper,
                       char *sense, double *rhs, double *rngval, int *range_rows, int *bad_row);

/*
 * Sets the bounds of count rows, re-classifying each (a row may change sense). *bad_row is the
 * position in indices of a rejected row. Scratch: sense, rhs, rngval, range_rows hold count.
 */
int ldw_cplex_chg_row_bounds(ldw_cplex *h, int count, const int *indices, const double *lower,
                             const double *upper, char *sense, double *rhs, double *rngval,
                             int *range_rows, int *bad_row);

/* Sets the bounds of count columns. Scratch: pair_index, lu, bd hold 2 * count entries. */
int ldw_cplex_chg_col_bounds(ldw_cplex *h, int count, const int *indices, const double *lower,
                             const double *upper, int *pair_index, char *lu, double *bd);

/*
 * Runs CPXmipopt (is_mip != 0) or CPXlpopt. On LDW_OK, *outcome is an LDW_OUTCOME_* code,
 * *status the raw CPLEX status, and ldw_cplex_message the status text. The iteration counts of
 * this run: for a MIP, *simplex_iterations is CPXgetmipitcnt and *barrier_iterations 0; for an
 * LP, *simplex_iterations is CPXgetitcnt (the simplex iterations, or after the barrier the
 * crossover's) and *barrier_iterations CPXgetbaritcnt. *basic is 1 when the outcome is optimal and
 * the solution basic (CPXsolninfo reports CPX_BASIC_SOLN), so that ldw_cplex_get_basis can read
 * it, and 0 otherwise. *deterministic_ticks is the deterministic time of the run: the difference
 * of CPXgetdettime read before and after it.
 */
int ldw_cplex_optimize(ldw_cplex *h, int is_mip, int *outcome, int *status,
                       long long *simplex_iterations, long long *barrier_iterations, int *basic,
                       double *deterministic_ticks);

/*
 * The branch-and-bound progress of the last CPXmipopt, whatever its outcome: *nodes is
 * CPXgetnodecnt. When the run left an incumbent (CPXsolninfo's solution type is not
 * CPX_NO_SOLN), *has_gap is 1 and *gap is CPXgetmiprelgap; otherwise *has_gap is 0 and *gap is
 * not written.
 */
int ldw_cplex_mip_progress(ldw_cplex *h, long long *nodes, int *has_gap, double *gap);

/*
 * Reads the objective and x after an optimal outcome. num_cols and num_rows must equal the
 * problem's counts (else LDW_ERR_DIMENSIONS, nothing written). With with_duals != 0 (LPs only) also reads
 * the duals in labdessem's sign convention and the reduced costs (CPXgetdj, unchanged).
 * Scratch: sense holds num_rows entries.
 */
int ldw_cplex_get_solution(ldw_cplex *h, int num_cols, int num_rows, int with_duals,
                           double *objective, double *x, double *pi, double *dj, char *sense);

/*
 * Reads the basis of the last LP solve into cstat/rstat as LDW_BASIS_* codes; only a basic
 * solution has one (see ldw_cplex_optimize's *basic). num_cols and
 * num_rows must equal the problem's counts (else LDW_ERR_DIMENSIONS, nothing written).
 * Scratch: sense holds num_rows entries.
 */
int ldw_cplex_get_basis(ldw_cplex *h, int num_cols, int num_rows, int *cstat, int *rstat,
                        char *sense);

/*
 * Installs a starting basis given as LDW_BASIS_* codes. cstat and rstat are translated in place.
 * num_cols and num_rows must equal the problem's counts (else LDW_ERR_DIMENSIONS).
 * It takes effect on the next optimize only while LDW_PARAM_ADVANCE is 1.
 * Scratch: sense holds num_rows entries.
 */
int ldw_cplex_copy_basis(ldw_cplex *h, int num_cols, int num_rows, int *cstat, int *rstat,
                         char *sense);

#endif /* LABDESSEM_CPLEX_WRAPPER_H */
