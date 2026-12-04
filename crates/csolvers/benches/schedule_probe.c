/* Native benchmark-only link wrappers. Link the ode_performance executable with
 * --wrap=N_VNew_Serial, --wrap=CVodeSetLinearSolver and --wrap=IDASetLinearSolver.
 * Each process can then run identical precompiled workloads with one change to
 * SUNDIALS settings. The crate build script never compiles this file.
 */
#include <errno.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>

#include <cvodes/cvodes.h>
#include <cvodes/cvodes_ls.h>
#include <idas/idas.h>
#include <idas/idas_ls.h>
#include <nvector/nvector_serial.h>

extern N_Vector __real_N_VNew_Serial(sunindextype length, SUNContext context);
extern int __real_CVodeSetLinearSolver(void *memory, SUNLinearSolver solver,
                                       SUNMatrix matrix);
extern int __real_IDASetLinearSolver(void *memory, SUNLinearSolver solver,
                                     SUNMatrix matrix);

static double delta_gamma;
static double delta_cj;

static double ratio_setting(const char *name)
{
    const char *text = getenv(name);
    if (!text) return -1.0;
    char *end = NULL;
    errno = 0;
    double value = strtod(text, &end);
    if (errno || text == end || *end != '\0' || !isfinite(value) ||
        value < 0.0 || value >= 1.0) {
        fprintf(stderr, "%s requires a finite ratio in [0, 1)\n", name);
        exit(EXIT_FAILURE);
    }
    return value;
}

/* Read these process-wide benchmark inputs before any timed simulation. */
__attribute__((constructor))
static void read_setup_thresholds(void)
{
    delta_gamma = ratio_setting("SBMLSIM_BENCH_DELTA_GAMMA");
    delta_cj = ratio_setting("SBMLSIM_BENCH_DELTA_CJ");
}

static long setting(const char *name)
{
    const char *text = getenv(name);
    if (!text) return 0;
    char *end = NULL;
    errno = 0;
    long value = strtol(text, &end, 10);
    if (errno || text == end || *end != '\0' || value < 0) {
        fprintf(stderr, "%s requires a nonnegative integer\n", name);
        exit(EXIT_FAILURE);
    }
    return value;
}

N_Vector __wrap_N_VNew_Serial(sunindextype length, SUNContext context)
{
    N_Vector vector = __real_N_VNew_Serial(length, context);
    if (vector && setting("SBMLSIM_BENCH_FUSED") &&
        N_VEnableFusedOps_Serial(vector, SUNTRUE) != SUN_SUCCESS) {
        fprintf(stderr, "Enabling fused serial vector operations failed\n");
        exit(EXIT_FAILURE);
    }
    return vector;
}

int __wrap_CVodeSetLinearSolver(void *memory, SUNLinearSolver solver,
                                SUNMatrix matrix)
{
    int flag = __real_CVodeSetLinearSolver(memory, solver, matrix);
    long setup = setting("SBMLSIM_BENCH_SETUP_INTERVAL");
    long jac = setting("SBMLSIM_BENCH_JAC_INTERVAL");
    if (flag == CV_SUCCESS && setup) flag = CVodeSetLSetupFrequency(memory, setup);
    if (flag == CV_SUCCESS && jac) flag = CVodeSetJacEvalFrequency(memory, jac);
    if (flag == CV_SUCCESS && delta_gamma >= 0.0)
        flag = CVodeSetDeltaGammaMaxLSetup(memory, delta_gamma);
    return flag;
}

int __wrap_IDASetLinearSolver(void *memory, SUNLinearSolver solver,
                              SUNMatrix matrix)
{
    int flag = __real_IDASetLinearSolver(memory, solver, matrix);
    if (flag == IDA_SUCCESS && delta_cj >= 0.0)
        flag = IDASetDeltaCjLSetup(memory, delta_cj);
    return flag;
}
