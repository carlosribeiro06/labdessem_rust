/*
 * Thin C layer between labdessem-solver and the IBM ILOG CPLEX callable library.
 * See cplex_wrapper.h for the contract of each function.
 */
#include "cplex_wrapper.h"

#include <errno.h>
#include <limits.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include <ilcplex/cplex.h>

struct ldw_cplex {
    CPXENVptr env;
    CPXLPptr lp;
    int error_code;
    char message[CPXMESSAGEBUFSIZE];
    /* The file ldw_cplex_open_log opened, or NULL. */
    FILE *log;
    /* errno of the first failed write to the log, or 0. */
    int log_errno;
};

/* Records a failed CPLEX call and returns LDW_ERR_CPLEX. */
static int fail(ldw_cplex *h, int code, const char *call) {
    char text[CPXMESSAGEBUFSIZE];
    size_t len;

    h->error_code = code;
    if (CPXgeterrorstring(h->env, code, text) == NULL) {
        snprintf(text, sizeof text, "CPLEX error %d", code);
    }
    len = strlen(text);
    while (len > 0 && (text[len - 1] == '\n' || text[len - 1] == ' ')) {
        text[--len] = '\0';
    }
    snprintf(h->message, sizeof h->message, "%s: %s", call, text);
    return LDW_ERR_CPLEX;
}

/* Reports a call made while no problem object exists (a previous load failed half-way). */
static int no_problem(ldw_cplex *h) {
    h->error_code = 0;
    snprintf(h->message, sizeof h->message, "no CPLEX problem object: the last load failed");
    return LDW_ERR_CPLEX;
}

/* Checks that the caller's counts are the problem's, so CPLEX writes only inside its arrays. */
static int check_dims(ldw_cplex *h, int num_cols, int num_rows) {
    const int cols = CPXgetnumcols(h->env, h->lp);
    const int rows = CPXgetnumrows(h->env, h->lp);

    if (cols == num_cols && rows == num_rows) {
        return LDW_OK;
    }
    h->error_code = 0;
    snprintf(h->message, sizeof h->message,
             "the CPLEX problem has %d columns and %d rows, the caller expected %d and %d", cols,
             rows, num_cols, num_rows);
    return LDW_ERR_DIMENSIONS;
}

static double clamp_bound(double value) {
    if (value >= CPX_INFBOUND) {
        return CPX_INFBOUND;
    }
    if (value <= -CPX_INFBOUND) {
        return -CPX_INFBOUND;
    }
    return value;
}

/* Classifies one row (see the header). Returns 0 when its bounds admit no value or are NaN. */
static int classify_row(double lower, double upper, char *sense, double *rhs, double *range) {
    const int lower_infinite = lower <= -CPX_INFBOUND;
    const int upper_infinite = upper >= CPX_INFBOUND;

    *range = 0.0;
    if (lower_infinite && upper_infinite) {
        *sense = 'L';
        *rhs = CPX_INFBOUND;
    } else if (lower_infinite) {
        if (!(upper > -CPX_INFBOUND)) {
            return 0;
        }
        *sense = 'L';
        *rhs = upper;
    } else if (upper_infinite) {
        if (!(lower < CPX_INFBOUND)) {
            return 0;
        }
        *sense = 'G';
        *rhs = lower;
    } else if (lower == upper) {
        *sense = 'E';
        *rhs = lower;
    } else if (lower < upper) {
        *sense = 'R';
        *rhs = lower;
        *range = upper - lower;
    } else {
        return 0;
    }
    return 1;
}

static int classify_rows(int count, const double *lower, const double *upper, char *sense,
                         double *rhs, double *rngval, int *bad_row) {
    int i;

    for (i = 0; i < count; ++i) {
        if (!classify_row(lower[i], upper[i], &sense[i], &rhs[i], &rngval[i])) {
            *bad_row = i;
            return LDW_ERR_ROW_BOUNDS;
        }
    }
    return LDW_OK;
}

/*
 * Sets the range of the 'R' rows among count classified rows. Row i is indices[i], or first + i
 * when indices is NULL. Compacts rngval in place: entry n is written only after entry i >= n
 * was read.
 */
static int set_ranges(ldw_cplex *h, int count, int first, const int *indices, const char *sense,
                      double *rngval, int *range_rows) {
    int i;
    int n = 0;
    int status;

    for (i = 0; i < count; ++i) {
        if (sense[i] == 'R') {
            range_rows[n] = indices != NULL ? indices[i] : first + i;
            rngval[n] = rngval[i];
            ++n;
        }
    }
    if (n == 0) {
        return LDW_OK;
    }
    status = CPXchgrngval(h->env, h->lp, n, range_rows, rngval);
    return status ? fail(h, status, "CPXchgrngval") : LDW_OK;
}

/*
 * Every status CPXlpopt and CPXmipopt can leave. Statuses only other procedures produce
 * (feasopt, populate, the conflict refiner, Benders, multi-objective) are absent: they reach
 * LDW_OUTCOME_UNKNOWN, which the caller reports with the raw code.
 */
static int classify_status(int status) {
    switch (status) {
    case CPX_STAT_OPTIMAL:
    case CPXMIP_OPTIMAL:
    case CPXMIP_OPTIMAL_TOL:
        return LDW_OUTCOME_OPTIMAL;
    case CPX_STAT_INFEASIBLE:
    case CPXMIP_INFEASIBLE:
        return LDW_OUTCOME_INFEASIBLE;
    case CPX_STAT_UNBOUNDED:
    case CPXMIP_UNBOUNDED:
        return LDW_OUTCOME_UNBOUNDED;
    case CPX_STAT_INForUNBD:
    case CPXMIP_INForUNBD:
#ifdef CPXMIP_ABORT_RELAXATION_UNBOUNDED
    case CPXMIP_ABORT_RELAXATION_UNBOUNDED:
#endif
        return LDW_OUTCOME_INF_OR_UNBD;
    case CPX_STAT_OPTIMAL_INFEAS:
    case CPX_STAT_NUM_BEST:
    case CPXMIP_OPTIMAL_INFEAS:
        return LDW_OUTCOME_NUMERICAL;
    case CPX_STAT_ABORT_IT_LIM:
        return LDW_OUTCOME_ITERATION_LIMIT;
    case CPX_STAT_ABORT_TIME_LIM:
    case CPXMIP_TIME_LIM_FEAS:
    case CPXMIP_TIME_LIM_INFEAS:
        return LDW_OUTCOME_TIME_LIMIT;
    case CPX_STAT_ABORT_DETTIME_LIM:
    case CPXMIP_DETTIME_LIM_FEAS:
    case CPXMIP_DETTIME_LIM_INFEAS:
        return LDW_OUTCOME_DET_TIME_LIMIT;
    case CPXMIP_MEM_LIM_FEAS:
    case CPXMIP_MEM_LIM_INFEAS:
        return LDW_OUTCOME_TREE_MEMORY_LIMIT;
    case CPX_STAT_ABORT_OBJ_LIM:
    case CPX_STAT_ABORT_PRIM_OBJ_LIM:
    case CPX_STAT_ABORT_DUAL_OBJ_LIM:
    case CPX_STAT_ABORT_USER:
    case CPX_STAT_OPTIMAL_FACE_UNBOUNDED:
#ifdef CPX_STAT_FEASIBLE
    case CPX_STAT_FEASIBLE:
#endif
#ifdef CPX_STAT_FIRSTORDER
    case CPX_STAT_FIRSTORDER:
#endif
    case CPXMIP_SOL_LIM:
    case CPXMIP_NODE_LIM_FEAS:
    case CPXMIP_NODE_LIM_INFEAS:
    case CPXMIP_FAIL_FEAS:
    case CPXMIP_FAIL_INFEAS:
    case CPXMIP_ABORT_FEAS:
    case CPXMIP_ABORT_INFEAS:
    case CPXMIP_FAIL_FEAS_NO_TREE:
    case CPXMIP_FAIL_INFEAS_NO_TREE:
        return LDW_OUTCOME_NOT_SOLVED;
    default:
        return LDW_OUTCOME_UNKNOWN;
    }
}

/* CPLEX id of an LDW_PARAM_* int parameter, or -1. */
static int int_param_id(int param) {
    switch (param) {
    case LDW_PARAM_THREADS:
        return CPXPARAM_Threads;
    case LDW_PARAM_PARALLEL_MODE:
        return CPXPARAM_Parallel;
    case LDW_PARAM_PRESOLVE:
        return CPXPARAM_Preprocessing_Presolve;
    case LDW_PARAM_LP_METHOD:
        return CPXPARAM_LPMethod;
    case LDW_PARAM_SCREEN_OUTPUT:
        return CPXPARAM_ScreenOutput;
    case LDW_PARAM_ADVANCE:
        return CPXPARAM_Advance;
    case LDW_PARAM_SOLUTION_TYPE:
        return CPXPARAM_SolutionType;
    case LDW_PARAM_SCALING:
        return CPXPARAM_Read_Scale;
    case LDW_PARAM_NUMERICAL_EMPHASIS:
        return CPXPARAM_Emphasis_Numerical;
    case LDW_PARAM_DUAL_PRESOLVE:
        return CPXPARAM_Preprocessing_Dual;
    case LDW_PARAM_AGGREGATOR:
        return CPXPARAM_Preprocessing_Aggregator;
    case LDW_PARAM_MIP_EMPHASIS:
        return CPXPARAM_Emphasis_MIP;
    case LDW_PARAM_MIP_START_ALGORITHM:
        return CPXPARAM_MIP_Strategy_StartAlgorithm;
    case LDW_PARAM_MIP_NODE_ALGORITHM:
        return CPXPARAM_MIP_Strategy_SubAlgorithm;
    case LDW_PARAM_PROBING:
        return CPXPARAM_MIP_Strategy_Probe;
    default:
        return -1;
    }
}

/* CPLEX id of an LDW_PARAM_* double parameter, or -1. */
static int double_param_id(int param) {
    switch (param) {
    case LDW_PARAM_FEASIBILITY_TOL:
        return CPXPARAM_Simplex_Tolerances_Feasibility;
    case LDW_PARAM_OPTIMALITY_TOL:
        return CPXPARAM_Simplex_Tolerances_Optimality;
    case LDW_PARAM_MIP_REL_GAP:
        return CPXPARAM_MIP_Tolerances_MIPGap;
    case LDW_PARAM_BARRIER_CONVERGE_TOL:
        return CPXPARAM_Barrier_ConvergeTol;
    case LDW_PARAM_INTEGRALITY_TOL:
        return CPXPARAM_MIP_Tolerances_Integrality;
    case LDW_PARAM_MIP_ABS_GAP:
        return CPXPARAM_MIP_Tolerances_AbsMIPGap;
    case LDW_PARAM_DET_TIME_LIMIT:
        return CPXPARAM_DetTimeLimit;
    case LDW_PARAM_TREE_MEMORY_LIMIT:
        return CPXPARAM_MIP_Limits_TreeMemory;
    case LDW_PARAM_WORK_MEMORY:
        return CPXPARAM_WorkMem;
    default:
        return -1;
    }
}

/* CPX_ALG_* of an LDW_LP_METHOD_* code. Returns 0 for an unknown code. */
static int algorithm_to_cplex(int value, int *out) {
    switch (value) {
    case LDW_LP_METHOD_AUTOMATIC:
        *out = CPX_ALG_AUTOMATIC;
        return 1;
    case LDW_LP_METHOD_PRIMAL:
        *out = CPX_ALG_PRIMAL;
        return 1;
    case LDW_LP_METHOD_DUAL:
        *out = CPX_ALG_DUAL;
        return 1;
    case LDW_LP_METHOD_NETWORK:
        *out = CPX_ALG_NET;
        return 1;
    case LDW_LP_METHOD_BARRIER:
        *out = CPX_ALG_BARRIER;
        return 1;
    case LDW_LP_METHOD_SIFTING:
        *out = CPX_ALG_SIFTING;
        return 1;
    case LDW_LP_METHOD_CONCURRENT:
        *out = CPX_ALG_CONCURRENT;
        return 1;
    default:
        return 0;
    }
}

/* Inverse of algorithm_to_cplex. Returns 0 for a CPLEX value the wrapper has no code for. */
static int algorithm_from_cplex(int value, int *out) {
    switch (value) {
    case CPX_ALG_AUTOMATIC:
        *out = LDW_LP_METHOD_AUTOMATIC;
        return 1;
    case CPX_ALG_PRIMAL:
        *out = LDW_LP_METHOD_PRIMAL;
        return 1;
    case CPX_ALG_DUAL:
        *out = LDW_LP_METHOD_DUAL;
        return 1;
    case CPX_ALG_NET:
        *out = LDW_LP_METHOD_NETWORK;
        return 1;
    case CPX_ALG_BARRIER:
        *out = LDW_LP_METHOD_BARRIER;
        return 1;
    case CPX_ALG_SIFTING:
        *out = LDW_LP_METHOD_SIFTING;
        return 1;
    case CPX_ALG_CONCURRENT:
        *out = LDW_LP_METHOD_CONCURRENT;
        return 1;
    default:
        return 0;
    }
}

/* CPX_MIPEMPHASIS_* of an LDW_MIP_EMPHASIS_* code. Returns 0 for an unknown code. */
static int mip_emphasis_to_cplex(int value, int *out) {
    switch (value) {
    case LDW_MIP_EMPHASIS_BALANCED:
        *out = CPX_MIPEMPHASIS_BALANCED;
        return 1;
    case LDW_MIP_EMPHASIS_FEASIBILITY:
        *out = CPX_MIPEMPHASIS_FEASIBILITY;
        return 1;
    case LDW_MIP_EMPHASIS_OPTIMALITY:
        *out = CPX_MIPEMPHASIS_OPTIMALITY;
        return 1;
    case LDW_MIP_EMPHASIS_BEST_BOUND:
        *out = CPX_MIPEMPHASIS_BESTBOUND;
        return 1;
    case LDW_MIP_EMPHASIS_HIDDEN_FEASIBILITY:
        *out = CPX_MIPEMPHASIS_HIDDENFEAS;
        return 1;
    case LDW_MIP_EMPHASIS_HEURISTIC:
        *out = CPX_MIPEMPHASIS_HEURISTIC;
        return 1;
    default:
        return 0;
    }
}

/* Inverse of mip_emphasis_to_cplex. Returns 0 for a CPLEX value the wrapper has no code for. */
static int mip_emphasis_from_cplex(int value, int *out) {
    switch (value) {
    case CPX_MIPEMPHASIS_BALANCED:
        *out = LDW_MIP_EMPHASIS_BALANCED;
        return 1;
    case CPX_MIPEMPHASIS_FEASIBILITY:
        *out = LDW_MIP_EMPHASIS_FEASIBILITY;
        return 1;
    case CPX_MIPEMPHASIS_OPTIMALITY:
        *out = LDW_MIP_EMPHASIS_OPTIMALITY;
        return 1;
    case CPX_MIPEMPHASIS_BESTBOUND:
        *out = LDW_MIP_EMPHASIS_BEST_BOUND;
        return 1;
    case CPX_MIPEMPHASIS_HIDDENFEAS:
        *out = LDW_MIP_EMPHASIS_HIDDEN_FEASIBILITY;
        return 1;
    case CPX_MIPEMPHASIS_HEURISTIC:
        *out = LDW_MIP_EMPHASIS_HEURISTIC;
        return 1;
    default:
        return 0;
    }
}

/* value itself when it lies in [low, high], for the parameters IBM documents by number only.
 * Returns 0 outside. */
static int in_range(int value, int low, int high, int *out) {
    if (value < low || value > high) {
        return 0;
    }
    *out = value;
    return 1;
}

/* Translates a wrapper value of an int parameter into CPLEX's. Returns 0 for an unknown value. */
static int int_value_to_cplex(int param, int value, int *out) {
    switch (param) {
    case LDW_PARAM_THREADS:
        *out = value;
        return value >= 0;
    case LDW_PARAM_PARALLEL_MODE:
        switch (value) {
        case LDW_PARALLEL_DETERMINISTIC:
            *out = CPX_PARALLEL_DETERMINISTIC;
            return 1;
        case LDW_PARALLEL_OPPORTUNISTIC:
            *out = CPX_PARALLEL_OPPORTUNISTIC;
            return 1;
        case LDW_PARALLEL_AUTO:
            *out = CPX_PARALLEL_AUTO;
            return 1;
        default:
            return 0;
        }
    case LDW_PARAM_LP_METHOD:
    case LDW_PARAM_MIP_START_ALGORITHM:
        return algorithm_to_cplex(value, out);
    case LDW_PARAM_MIP_NODE_ALGORITHM:
        /* The concurrent optimizer does not solve node relaxations. */
        return value != LDW_LP_METHOD_CONCURRENT && algorithm_to_cplex(value, out);
    case LDW_PARAM_MIP_EMPHASIS:
        return mip_emphasis_to_cplex(value, out);
    case LDW_PARAM_SCALING:
    case LDW_PARAM_DUAL_PRESOLVE:
        return in_range(value, -1, 1, out);
    case LDW_PARAM_PROBING:
        return in_range(value, -1, 3, out);
    case LDW_PARAM_AGGREGATOR:
        return in_range(value, -1, INT_MAX, out);
    case LDW_PARAM_PRESOLVE:
    case LDW_PARAM_SCREEN_OUTPUT:
    case LDW_PARAM_NUMERICAL_EMPHASIS:
        if (value != 0 && value != 1) {
            return 0;
        }
        *out = value ? CPX_ON : CPX_OFF;
        return 1;
    case LDW_PARAM_ADVANCE:
        /* CPXPARAM_Advance has no named values: 0 ignores starting information, 1 uses an
         * advanced basis. */
        if (value != 0 && value != 1) {
            return 0;
        }
        *out = value;
        return 1;
    case LDW_PARAM_SOLUTION_TYPE:
        switch (value) {
        case LDW_SOLUTION_TYPE_AUTOMATIC:
            *out = CPX_AUTO_SOLN;
            return 1;
        case LDW_SOLUTION_TYPE_BASIC:
            *out = CPX_BASIC_SOLN;
            return 1;
        case LDW_SOLUTION_TYPE_NONBASIC:
            *out = CPX_NONBASIC_SOLN;
            return 1;
        default:
            return 0;
        }
    default:
        return 0;
    }
}

/* Inverse of int_value_to_cplex. Returns 0 for a CPLEX value the wrapper has no code for. */
static int int_value_from_cplex(int param, int value, int *out) {
    switch (param) {
    case LDW_PARAM_THREADS:
        *out = value;
        return 1;
    case LDW_PARAM_PARALLEL_MODE:
        switch (value) {
        case CPX_PARALLEL_DETERMINISTIC:
            *out = LDW_PARALLEL_DETERMINISTIC;
            return 1;
        case CPX_PARALLEL_OPPORTUNISTIC:
            *out = LDW_PARALLEL_OPPORTUNISTIC;
            return 1;
        case CPX_PARALLEL_AUTO:
            *out = LDW_PARALLEL_AUTO;
            return 1;
        default:
            return 0;
        }
    case LDW_PARAM_LP_METHOD:
    case LDW_PARAM_MIP_START_ALGORITHM:
    case LDW_PARAM_MIP_NODE_ALGORITHM:
        return algorithm_from_cplex(value, out);
    case LDW_PARAM_MIP_EMPHASIS:
        return mip_emphasis_from_cplex(value, out);
    case LDW_PARAM_SCALING:
    case LDW_PARAM_DUAL_PRESOLVE:
        return in_range(value, -1, 1, out);
    case LDW_PARAM_PROBING:
        return in_range(value, -1, 3, out);
    case LDW_PARAM_AGGREGATOR:
        return in_range(value, -1, INT_MAX, out);
    case LDW_PARAM_PRESOLVE:
    case LDW_PARAM_SCREEN_OUTPUT:
    case LDW_PARAM_NUMERICAL_EMPHASIS:
        *out = value == CPX_ON;
        return value == CPX_ON || value == CPX_OFF;
    case LDW_PARAM_ADVANCE:
        *out = value;
        return value == 0 || value == 1;
    case LDW_PARAM_SOLUTION_TYPE:
        switch (value) {
        case CPX_AUTO_SOLN:
            *out = LDW_SOLUTION_TYPE_AUTOMATIC;
            return 1;
        case CPX_BASIC_SOLN:
            *out = LDW_SOLUTION_TYPE_BASIC;
            return 1;
        case CPX_NONBASIC_SOLN:
            *out = LDW_SOLUTION_TYPE_NONBASIC;
            return 1;
        default:
            return 0;
        }
    default:
        return 0;
    }
}

static int bad_param(ldw_cplex *h, int param, int value) {
    h->error_code = 0;
    snprintf(h->message, sizeof h->message, "wrapper parameter %d: unknown code or value %d",
             param, value);
    return LDW_ERR_PARAM;
}

/* A column's basis code, or -1 for a CPLEX value the wrapper does not know. */
static int column_code_from_cplex(int code) {
    switch (code) {
    case CPX_AT_LOWER:
        return LDW_BASIS_LOWER;
    case CPX_BASIC:
        return LDW_BASIS_BASIC;
    case CPX_AT_UPPER:
        return LDW_BASIS_UPPER;
    case CPX_FREE_SUPER:
        return LDW_BASIS_FREE;
    default:
        return -1;
    }
}

/*
 * A row's basis code. CPLEX reports the row's slack: at 0 (CPX_AT_LOWER) an 'L' row sits at its
 * upper bound and a 'G' or 'E' row at its lower bound. A ranged row is represented by an internal
 * variable equal to a.x - rhs (CPXgetslack reference); with rhs = lower and rngval = upper - lower
 * >= 0, as classify_row sets them, it runs from 0 (CPX_AT_LOWER, a.x at its lower bound) to rngval
 * (CPX_AT_UPPER, a.x at its upper bound). Returns -1 for any other pair.
 */
static int row_code_from_cplex(int code, char sense) {
    switch (code) {
    case CPX_BASIC:
        return LDW_BASIS_BASIC;
    case CPX_AT_LOWER:
        return sense == 'L' ? LDW_BASIS_UPPER : LDW_BASIS_LOWER;
    case CPX_AT_UPPER:
        return sense == 'R' ? LDW_BASIS_UPPER : -1;
    default:
        return -1;
    }
}

/* Inverse of column_code_from_cplex; NONBASIC becomes CPX_AT_LOWER. -1 for an unknown code. */
static int column_code_to_cplex(int code) {
    switch (code) {
    case LDW_BASIS_LOWER:
    case LDW_BASIS_NONBASIC:
        return CPX_AT_LOWER;
    case LDW_BASIS_BASIC:
        return CPX_BASIC;
    case LDW_BASIS_UPPER:
        return CPX_AT_UPPER;
    case LDW_BASIS_FREE:
        return CPX_FREE_SUPER;
    default:
        return -1;
    }
}

/*
 * Inverse of row_code_from_cplex. A non-basic row other than a ranged one at its upper bound has
 * a single non-basic position, CPX_AT_LOWER. -1 for an unknown code.
 */
static int row_code_to_cplex(int code, char sense) {
    switch (code) {
    case LDW_BASIS_BASIC:
        return CPX_BASIC;
    case LDW_BASIS_UPPER:
        return sense == 'R' ? CPX_AT_UPPER : CPX_AT_LOWER;
    case LDW_BASIS_LOWER:
    case LDW_BASIS_FREE:
    case LDW_BASIS_NONBASIC:
        return CPX_AT_LOWER;
    default:
        return -1;
    }
}

static int bad_basis_code(ldw_cplex *h, const char *what, int index, int code) {
    h->error_code = 0;
    snprintf(h->message, sizeof h->message, "%s %d: basis code %d has no translation", what,
             index, code);
    return LDW_ERR_BASIS_CODE;
}

void ldw_cplex_version(int *version, int *release, int *modification, int *fix) {
    /* CPX_VERSION packs VVRRMMFF: 22010100 is 22.1.1.0, 12100000 is 12.10.0.0. */
    *version = CPX_VERSION / 1000000;
    *release = CPX_VERSION / 10000 % 100;
    *modification = CPX_VERSION / 100 % 100;
    *fix = CPX_VERSION % 100;
}

int ldw_cplex_open(ldw_cplex **out) {
    int status = 0;
    ldw_cplex *h = calloc(1, sizeof *h);

    *out = h;
    if (h == NULL) {
        return LDW_ERR_ALLOC;
    }
    h->env = CPXopenCPLEX(&status);
    if (h->env == NULL) {
        return fail(h, status, "CPXopenCPLEX");
    }
    h->lp = CPXcreateprob(h->env, &status, "labdessem");
    if (h->lp == NULL) {
        return fail(h, status, "CPXcreateprob");
    }
    return LDW_OK;
}

void ldw_cplex_close(ldw_cplex *h) {
    if (h == NULL) {
        return;
    }
    if (h->lp != NULL) {
        CPXfreeprob(h->env, &h->lp);
    }
    if (h->env != NULL) {
        CPXcloseCPLEX(&h->env);
    }
    /* After the environment: CPLEX may still send messages while it closes. */
    if (h->log != NULL) {
        fclose(h->log);
    }
    free(h);
}

/* Records a failure of the log, with its reason, and returns LDW_ERR_LOG. */
static int log_failed(ldw_cplex *h, int err) {
    h->error_code = 0;
    snprintf(h->message, sizeof h->message, "%s", strerror(err));
    return LDW_ERR_LOG;
}

/* Appends text to the log and flushes it. The first failure stops later writes. */
static void write_log(ldw_cplex *h, const char *text) {
    if (h->log == NULL || h->log_errno != 0) {
        return;
    }
    errno = 0;
    if (fputs(text, h->log) == EOF || fflush(h->log) == EOF) {
        h->log_errno = errno != 0 ? errno : EIO;
    }
}

/* The message destination of every CPLEX channel. */
static void CPXPUBLIC log_message(void *handle, const char *message) {
    write_log((ldw_cplex *)handle, message);
}

int ldw_cplex_open_log(ldw_cplex *h, const char *path) {
    CPXCHANNELptr channels[4];
    int status;
    int i;

    h->log = fopen(path, "w");
    if (h->log == NULL) {
        return log_failed(h, errno);
    }
    status = CPXgetchannels(h->env, &channels[0], &channels[1], &channels[2], &channels[3]);
    if (status) {
        return fail(h, status, "CPXgetchannels");
    }
    for (i = 0; i < 4; ++i) {
        status = CPXaddfuncdest(h->env, channels[i], h, log_message);
        if (status) {
            return fail(h, status, "CPXaddfuncdest");
        }
    }
    return LDW_OK;
}

void ldw_cplex_log_note(ldw_cplex *h, const char *line) {
    write_log(h, line);
    write_log(h, "\n");
}

int ldw_cplex_log_status(ldw_cplex *h) {
    return h->log_errno != 0 ? log_failed(h, h->log_errno) : LDW_OK;
}

int ldw_cplex_error_code(const ldw_cplex *h) {
    return h->error_code;
}

const char *ldw_cplex_message(const ldw_cplex *h) {
    return h->message;
}

int ldw_cplex_set_int(ldw_cplex *h, int param, int value) {
    const int id = int_param_id(param);
    int cplex_value;
    int status;

    if (id < 0 || !int_value_to_cplex(param, value, &cplex_value)) {
        return bad_param(h, param, value);
    }
    status = CPXsetintparam(h->env, id, cplex_value);
    return status ? fail(h, status, "CPXsetintparam") : LDW_OK;
}

int ldw_cplex_set_double(ldw_cplex *h, int param, double value) {
    const int id = double_param_id(param);
    int status;

    if (id < 0) {
        return bad_param(h, param, 0);
    }
    status = CPXsetdblparam(h->env, id, value);
    return status ? fail(h, status, "CPXsetdblparam") : LDW_OK;
}

int ldw_cplex_get_int(ldw_cplex *h, int param, int *value) {
    const int id = int_param_id(param);
    CPXINT cplex_value = 0;
    int status;

    if (id < 0) {
        return bad_param(h, param, 0);
    }
    status = CPXgetintparam(h->env, id, &cplex_value);
    if (status) {
        return fail(h, status, "CPXgetintparam");
    }
    if (!int_value_from_cplex(param, cplex_value, value)) {
        return bad_param(h, param, cplex_value);
    }
    return LDW_OK;
}

int ldw_cplex_get_double(ldw_cplex *h, int param, double *value) {
    const int id = double_param_id(param);
    int status;

    if (id < 0) {
        return bad_param(h, param, 0);
    }
    status = CPXgetdblparam(h->env, id, value);
    return status ? fail(h, status, "CPXgetdblparam") : LDW_OK;
}

int ldw_cplex_copy_lp(ldw_cplex *h, int num_cols, int num_rows, const double *objective,
                      const int *col_starts, const int *row_indices, const double *values,
                      const double *col_lower, const double *col_upper, const double *row_lower,
                      const double *row_upper, const unsigned char *binary, int *matcnt,
                      double *lb, double *ub, char *ctype, char *sense, double *rhs,
                      double *rngval, int *bad_row) {
    int j;
    int status = 0;
    const int classified =
        classify_rows(num_rows, row_lower, row_upper, sense, rhs, rngval, bad_row);

    if (classified != LDW_OK) {
        return classified;
    }
    for (j = 0; j < num_cols; ++j) {
        matcnt[j] = col_starts[j + 1] - col_starts[j];
        lb[j] = clamp_bound(col_lower[j]);
        ub[j] = clamp_bound(col_upper[j]);
    }

    /* A fresh problem object drops whatever the previous model left: column types, basis and
     * any other starting information. */
    if (h->lp != NULL) {
        status = CPXfreeprob(h->env, &h->lp);
        if (status) {
            return fail(h, status, "CPXfreeprob");
        }
    }
    h->lp = CPXcreateprob(h->env, &status, "labdessem");
    if (h->lp == NULL) {
        return fail(h, status, "CPXcreateprob");
    }
    status = CPXcopylp(h->env, h->lp, num_cols, num_rows, CPX_MIN, objective, rhs, sense,
                       col_starts, matcnt, row_indices, values, lb, ub, rngval);
    if (status) {
        return fail(h, status, "CPXcopylp");
    }
    if (binary != NULL) {
        for (j = 0; j < num_cols; ++j) {
            ctype[j] = binary[j] ? CPX_BINARY : CPX_CONTINUOUS;
        }
        status = CPXcopyctype(h->env, h->lp, ctype);
        if (status) {
            return fail(h, status, "CPXcopyctype");
        }
    }
    return LDW_OK;
}

int ldw_cplex_add_rows(ldw_cplex *h, int num_rows, const int *row_starts, const int *col_indices,
                       const double *values, const double *row_lower, const double *row_upper,
                       char *sense, double *rhs, double *rngval, int *range_rows, int *bad_row) {
    int first;
    int status;
    const int classified =
        classify_rows(num_rows, row_lower, row_upper, sense, rhs, rngval, bad_row);

    if (classified != LDW_OK) {
        return classified;
    }
    if (h->lp == NULL) {
        return no_problem(h);
    }
    if (num_rows == 0) {
        return LDW_OK;
    }
    first = CPXgetnumrows(h->env, h->lp);
    status = CPXaddrows(h->env, h->lp, 0, num_rows, row_starts[num_rows], rhs, sense, row_starts,
                        col_indices, values, NULL, NULL);
    if (status) {
        return fail(h, status, "CPXaddrows");
    }
    return set_ranges(h, num_rows, first, NULL, sense, rngval, range_rows);
}

int ldw_cplex_chg_row_bounds(ldw_cplex *h, int count, const int *indices, const double *lower,
                             const double *upper, char *sense, double *rhs, double *rngval,
                             int *range_rows, int *bad_row) {
    int status;
    const int classified = classify_rows(count, lower, upper, sense, rhs, rngval, bad_row);

    if (classified != LDW_OK) {
        return classified;
    }
    if (h->lp == NULL) {
        return no_problem(h);
    }
    if (count == 0) {
        return LDW_OK;
    }
    status = CPXchgsense(h->env, h->lp, count, indices, sense);
    if (status) {
        return fail(h, status, "CPXchgsense");
    }
    status = CPXchgrhs(h->env, h->lp, count, indices, rhs);
    if (status) {
        return fail(h, status, "CPXchgrhs");
    }
    return set_ranges(h, count, 0, indices, sense, rngval, range_rows);
}

int ldw_cplex_chg_col_bounds(ldw_cplex *h, int count, const int *indices, const double *lower,
                             const double *upper, int *pair_index, char *lu, double *bd) {
    int i;
    int status;

    if (h->lp == NULL) {
        return no_problem(h);
    }
    if (count == 0) {
        return LDW_OK;
    }
    for (i = 0; i < count; ++i) {
        pair_index[2 * i] = indices[i];
        lu[2 * i] = 'L';
        bd[2 * i] = clamp_bound(lower[i]);
        pair_index[2 * i + 1] = indices[i];
        lu[2 * i + 1] = 'U';
        bd[2 * i + 1] = clamp_bound(upper[i]);
    }
    status = CPXchgbds(h->env, h->lp, 2 * count, pair_index, lu, bd);
    return status ? fail(h, status, "CPXchgbds") : LDW_OK;
}

int ldw_cplex_optimize(ldw_cplex *h, int is_mip, int *outcome, int *status,
                       long long *simplex_iterations, long long *barrier_iterations, int *basic,
                       double *deterministic_ticks) {
    int rc;
    int solnmethod;
    int solntype;
    int pfeasind;
    int dfeasind;
    double ticks_before;
    double ticks_after;

    if (h->lp == NULL) {
        return no_problem(h);
    }
    rc = CPXgetdettime(h->env, &ticks_before);
    if (rc) {
        return fail(h, rc, "CPXgetdettime");
    }
    rc = is_mip ? CPXmipopt(h->env, h->lp) : CPXlpopt(h->env, h->lp);
    if (rc) {
        return fail(h, rc, is_mip ? "CPXmipopt" : "CPXlpopt");
    }
    rc = CPXgetdettime(h->env, &ticks_after);
    if (rc) {
        return fail(h, rc, "CPXgetdettime");
    }
    *deterministic_ticks = ticks_after - ticks_before;
    *status = CPXgetstat(h->env, h->lp);
    *outcome = classify_status(*status);
    if (is_mip) {
        *simplex_iterations = (long long)CPXgetmipitcnt(h->env, h->lp);
        *barrier_iterations = 0;
    } else {
        *simplex_iterations = (long long)CPXgetitcnt(h->env, h->lp);
        *barrier_iterations = (long long)CPXgetbaritcnt(h->env, h->lp);
    }
    *basic = 0;
    if (*outcome == LDW_OUTCOME_OPTIMAL) {
        rc = CPXsolninfo(h->env, h->lp, &solnmethod, &solntype, &pfeasind, &dfeasind);
        if (rc) {
            return fail(h, rc, "CPXsolninfo");
        }
        *basic = solntype == CPX_BASIC_SOLN;
    }
    h->error_code = 0;
    if (CPXgetstatstring(h->env, *status, h->message) == NULL) {
        snprintf(h->message, sizeof h->message, "CPLEX status %d", *status);
    }
    return LDW_OK;
}

int ldw_cplex_mip_progress(ldw_cplex *h, long long *nodes, int *has_gap, double *gap) {
    int rc;
    int solnmethod;
    int solntype;
    int pfeasind;
    int dfeasind;

    if (h->lp == NULL) {
        return no_problem(h);
    }
    *nodes = (long long)CPXgetnodecnt(h->env, h->lp);
    rc = CPXsolninfo(h->env, h->lp, &solnmethod, &solntype, &pfeasind, &dfeasind);
    if (rc) {
        return fail(h, rc, "CPXsolninfo");
    }
    *has_gap = solntype != CPX_NO_SOLN;
    if (*has_gap) {
        rc = CPXgetmiprelgap(h->env, h->lp, gap);
        if (rc) {
            return fail(h, rc, "CPXgetmiprelgap");
        }
    }
    h->error_code = 0;
    return LDW_OK;
}

int ldw_cplex_get_solution(ldw_cplex *h, int num_cols, int num_rows, int with_duals,
                           double *objective, double *x, double *pi, double *dj, char *sense) {
    int i;
    int status;

    if (h->lp == NULL) {
        return no_problem(h);
    }
    status = check_dims(h, num_cols, num_rows);
    if (status != LDW_OK) {
        return status;
    }
    status = CPXgetobjval(h->env, h->lp, objective);
    if (status) {
        return fail(h, status, "CPXgetobjval");
    }
    if (num_cols > 0) {
        status = CPXgetx(h->env, h->lp, x, 0, num_cols - 1);
        if (status) {
            return fail(h, status, "CPXgetx");
        }
    }
    if (!with_duals) {
        return LDW_OK;
    }
    if (num_rows > 0) {
        status = CPXgetpi(h->env, h->lp, pi, 0, num_rows - 1);
        if (status) {
            return fail(h, status, "CPXgetpi");
        }
        status = CPXgetsense(h->env, h->lp, sense, 0, num_rows - 1);
        if (status) {
            return fail(h, status, "CPXgetsense");
        }
        /* The dual of the row's a.x <= b form. Zeros stay +0.0. */
        for (i = 0; i < num_rows; ++i) {
            if (pi[i] != 0.0 && (sense[i] == 'G' || (sense[i] == 'R' && pi[i] > 0.0))) {
                pi[i] = -pi[i];
            }
        }
    }
    if (num_cols > 0) {
        status = CPXgetdj(h->env, h->lp, dj, 0, num_cols - 1);
        if (status) {
            return fail(h, status, "CPXgetdj");
        }
    }
    return LDW_OK;
}

int ldw_cplex_get_basis(ldw_cplex *h, int num_cols, int num_rows, int *cstat, int *rstat,
                        char *sense) {
    int i;
    int status;

    if (h->lp == NULL) {
        return no_problem(h);
    }
    status = check_dims(h, num_cols, num_rows);
    if (status != LDW_OK) {
        return status;
    }
    status = CPXgetbase(h->env, h->lp, cstat, rstat);
    if (status) {
        return fail(h, status, "CPXgetbase");
    }
    for (i = 0; i < num_cols; ++i) {
        const int code = column_code_from_cplex(cstat[i]);
        if (code < 0) {
            return bad_basis_code(h, "column", i, cstat[i]);
        }
        cstat[i] = code;
    }
    if (num_rows == 0) {
        return LDW_OK;
    }
    status = CPXgetsense(h->env, h->lp, sense, 0, num_rows - 1);
    if (status) {
        return fail(h, status, "CPXgetsense");
    }
    for (i = 0; i < num_rows; ++i) {
        const int code = row_code_from_cplex(rstat[i], sense[i]);
        if (code < 0) {
            return bad_basis_code(h, "row", i, rstat[i]);
        }
        rstat[i] = code;
    }
    return LDW_OK;
}

int ldw_cplex_copy_basis(ldw_cplex *h, int num_cols, int num_rows, int *cstat, int *rstat,
                         char *sense) {
    int i;
    int status;

    if (h->lp == NULL) {
        return no_problem(h);
    }
    status = check_dims(h, num_cols, num_rows);
    if (status != LDW_OK) {
        return status;
    }
    for (i = 0; i < num_cols; ++i) {
        const int code = column_code_to_cplex(cstat[i]);
        if (code < 0) {
            return bad_basis_code(h, "column", i, cstat[i]);
        }
        cstat[i] = code;
    }
    if (num_rows > 0) {
        status = CPXgetsense(h->env, h->lp, sense, 0, num_rows - 1);
        if (status) {
            return fail(h, status, "CPXgetsense");
        }
    }
    for (i = 0; i < num_rows; ++i) {
        const int code = row_code_to_cplex(rstat[i], sense[i]);
        if (code < 0) {
            return bad_basis_code(h, "row", i, rstat[i]);
        }
        rstat[i] = code;
    }
    status = CPXcopybase(h->env, h->lp, cstat, rstat);
    return status ? fail(h, status, "CPXcopybase") : LDW_OK;
}
