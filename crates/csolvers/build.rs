//! Compiles SUNDIALS CVODES/IDA (the submodule `third_party/sundials`) with `cc`.
//!
//! For a native target the C compiler is the one `cc` finds (`CC`, else `cc`), for a target of
//! MSVC without `CC` the `clang` of LLVM on the path, since `cl` reads neither the GNU attributes
//! of the configuration of SUNDIALS nor the flags below; for `wasm32-wasip1`
//! it is `$WASI_SDK_PATH/bin/clang` with the sysroot of wasi-sdk and `-msimd128`. Every compile
//! is `-O3 -DNDEBUG -ffp-contract=off -fno-fast-math`, so neither the optimization level of the
//! cargo profile, nor SIMD, nor the contraction into fused multiply-adds changes a result.
//! `sundials_config.h` is generated per target into `OUT_DIR`, the configuration CMake writes
//! with `SUNDIALS_INDEX_SIZE=32` and no third-party library enabled: the sparse direct linear
//! solver is the one of this crate (`csrc/sunlinsol_sparse.c` over `sbmlsim-sparse-lu`).
//!
//! Every source includes `sbmlsim_pow.h` first, which defines `pow` as the one of mathlib on every
//! target ([`write_pow`]).
//!
//! Every source is the one of `third_party` but `cvodes.c`, `cvodes_nls.c` and `ida.c` of
//! SUNDIALS, which are compiled from a copy in `OUT_DIR`: `cvodes.c` and `ida.c` with the secant
//! of their root finding patched ([`ROOTFIND_PATCH`]) and their automatic initial step taken from
//! the segment up to the stop time instead of the first output ([`INITIAL_STEP_PATCH`],
//! [`IDA_INITIAL_STEP_PATCH`]), `cvodes.c` with the weights of the
//! forward sensitivities patched as well ([`SENSITIVITY_WEIGHTS_PATCH`]), its prediction fused
//! into one pass over the Nordsieck array ([`PREDICT_PATCH`]) and the weights of a vector of
//! absolute tolerances in two passes ([`WEIGHTS_PATCH`]), and `cvodes_nls.c` with the residual
//! of the Newton iteration in one pass ([`RESIDUAL_PATCH`]); the last three give the bits of
//! the original.
//!
//! The flags of the environment are not used: `cc` appends `CFLAGS` (and `CFLAGS_<target>`,
//! `TARGET_CFLAGS`, `HOST_CFLAGS`) after the flags of the crate, so a stray `-ffast-math` there
//! would change the bits of every result, of a distributed `engine.wasm` too. The build script
//! removes them from its environment before `cc` reads it, and `cc` does not inherit flags of
//! rustc either.

use std::env;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

/// The release of SUNDIALS in `third_party/sundials`.
const SUNDIALS_VERSION: (u32, u32, u32) = (7, 9, 0);

/// The sources of SUNDIALS, relative to `third_party/sundials/src`.
const SUNDIALS_SOURCES: &[&str] = &[
    // the core library, `sundials_SOURCES` of `src/sundials/CMakeLists.txt` without MPI
    "sundials/sundatanode/sundatanode_inmem.c",
    "sundials/sundials_adaptcontroller.c",
    "sundials/sundials_adjointcheckpointscheme.c",
    "sundials/sundials_adjointstepper.c",
    "sundials/sundials_band.c",
    "sundials/sundials_cli.c",
    "sundials/sundials_context.c",
    "sundials/sundials_dense.c",
    "sundials/sundials_datanode.c",
    "sundials/sundials_direct.c",
    "sundials/sundials_errors.c",
    "sundials/sundials_domeigestimator.c",
    "sundials/sundials_futils.c",
    "sundials/sundials_hashmap.c",
    "sundials/sundials_iterative.c",
    "sundials/sundials_linearsolver.c",
    "sundials/sundials_logger.c",
    "sundials/sundials_math.c",
    "sundials/sundials_matrix.c",
    "sundials/sundials_memory.c",
    "sundials/sundials_nonlinearsolver.c",
    "sundials/sundials_nvector_senswrapper.c",
    "sundials/sundials_nvector.c",
    "sundials/sundials_stepper.c",
    "sundials/sundials_profiler.c",
    "sundials/sundials_version.c",
    // CVODES, `cvodes_SOURCES` without the band preconditioners `cvodes_bandpre.c` and
    // `cvodes_bbdpre.c`, which need the band matrix and are for the iterative linear
    // solvers. CVODES is CVODE of the same release
    // with the forward sensitivities added, and it carries the same public symbols
    // (`CVodeCreate`, `CVode`), so the two cannot be linked together and this is the one
    // which is linked: a run which asks for no sensitivity is the run of CVODE.
    "cvodes/cvodes.c",
    "cvodes/cvodea.c",
    "cvodes/cvodea_io.c",
    "cvodes/cvodes_cli.c",
    "cvodes/cvodes_diag.c",
    "cvodes/cvodes_io.c",
    "cvodes/cvodes_ls.c",
    "cvodes/cvodes_nls.c",
    "cvodes/cvodes_nls_sim.c",
    "cvodes/cvodes_nls_stg.c",
    "cvodes/cvodes_nls_stg1.c",
    "cvodes/cvodes_proj.c",
    // IDA with serial direct linear solvers (no band-block preconditioner).
    "ida/ida.c",
    "ida/ida_cli.c",
    "ida/ida_ic.c",
    "ida/ida_io.c",
    "ida/ida_ls.c",
    "ida/ida_nls.c",
    // the vector, the matrices (the band matrix for the difference quotient Jacobian of
    // `cvode_ls.c`), the linear and the nonlinear solvers
    "nvector/serial/nvector_serial.c",
    "sunmatrix/band/sunmatrix_band.c",
    "sunmatrix/dense/sunmatrix_dense.c",
    "sunmatrix/sparse/sunmatrix_sparse.c",
    "sunlinsol/dense/sunlinsol_dense.c",
    "sunlinsol/spgmr/sunlinsol_spgmr.c",
    "sunnonlinsol/newton/sunnonlinsol_newton.c",
    "sunnonlinsol/fixedpoint/sunnonlinsol_fixedpoint.c",
];

/// The C sources of this crate, relative to its directory: the sparse direct linear solver
/// (the object of SUNDIALS, whose factorization `src/sparse.rs` drives), the fixed-pattern sparse
/// matrix adapter, the small serial-vector kernels, and the sizes of the objects of SUNDIALS.
const CRATE_SOURCES: &[&str] = &[
    "csrc/nvector_serial_fixed.c",
    "csrc/sunlinsol_sparse.c",
    "csrc/sunmatrix_sparse_fixed.c",
    "csrc/sizes.c",
];

/// The sources of SUNDIALS compiled with patches, relative to `third_party/sundials/src`, each
/// with the prefix of the members of its memory: [`ROOTFIND_PATCH`] in `cvodes.c` and `ida.c`,
/// the patches of CVODES in `cvodes.c` and [`RESIDUAL_PATCH`] in `cvodes_nls.c`.
const PATCHED_SOURCES: &[(&str, &str)] = &[
    ("cvodes/cvodes.c", "cv_mem->cv_"),
    ("cvodes/cvodes_nls.c", "cv_mem->cv_"),
    ("ida/ida.c", "IDA_mem->ida_"),
];

/// The automatic initial step of CVODES (`CVode` of SUNDIALS 7.9.0) and its replacement.
///
/// CVODES bounds the trial step of `cvHin` by the distance to the first requested output
/// `tout` (or to the stop time where that comes first), so the same simulation with another
/// output grid starts with another step and takes another sequence of adaptive steps. The
/// replacement takes the distance to the stop time of the segment whenever one is set, which
/// the engine always does, and `tout` only without one. CVODES has checked by then that the
/// stop time lies in the direction of integration, and reaches this block only without an
/// initial step of the settings. `tout` stays the output time of interpolation and roots.
const INITIAL_STEP_PATCH: (&str, &str) = (
    r#"      tout_hin = tout;
      if (cv_mem->cv_tstopset &&
          (tout - cv_mem->cv_tn) * (tout - cv_mem->cv_tstop) > ZERO)
      {
        tout_hin = cv_mem->cv_tstop;
      }"#,
    "      tout_hin = cv_mem->cv_tstopset ? cv_mem->cv_tstop : tout;",
);

/// The automatic initial step of IDA (`IDASolve` of SUNDIALS 7.9.0) and its replacement.
///
/// IDA starts with a thousandth of the distance to the first requested output `tout`, so the
/// output grid changes its first step as it does the one of CVODES ([`INITIAL_STEP_PATCH`]).
/// The replacement takes the distance to the stop time of the segment whenever one is set, and
/// `tout` only without one or with one at the current time. IDA checks the direction of the stop
/// time only right after this block, and refuses one at or behind the current time there as
/// before; the step stays limited by the derivative, the largest step and the stop time.
const IDA_INITIAL_STEP_PATCH: (&str, &str) = (
    "      IDA_mem->ida_hh = PT001 * tdist;",
    r#"      IDA_mem->ida_hh = PT001 * tdist;
      if (IDA_mem->ida_tstopset && IDA_mem->ida_tstop != IDA_mem->ida_tn)
      {
        IDA_mem->ida_hh = PT001 * SUNRabs(IDA_mem->ida_tstop - IDA_mem->ida_tn);
      }"#,
);

/// The secant of the root finding of CVODES and IDA (`cvRootfind`, `IDARootfind` of SUNDIALS
/// 7.9.0, unchanged on its `develop`), with `@` for the prefix of the members of the memory,
/// and its replacement.
///
/// `(thi - tlo) * ghi / (ghi - alph * glo)` multiplies the width of the bracket by a value of a
/// root function first: when the product falls below the smallest normal double (a root
/// function of values near the underflow, e.g. `0 - x / V` of a concentration which a
/// consumption holds at zero, whose rounding noise is about 1e-310, and a bracket of 1e-10) it
/// has lost its precision, the quotient exceeds 1 and the next guess lies outside the bracket,
/// before the start of the step. There the interpolation of the state fails, which the root
/// finding ignores: the root functions see a stale state, and the root finding either never
/// ends or returns a root before the start of the step, again at every call of CVODE, without
/// a step: a simulation which never ends. The replacement takes the ratio of the root functions
/// first in that case only: of opposite signs, it lies in `[0, 1]`, so the guess stays in the
/// bracket (a zero `glo` of the other sign bit, which SUNDIALS also takes for a change of sign,
/// gives the ratio 1 and the guess `tlo`, which its clamp moves inward); every other case keeps the
/// expression and its bits.
const ROOTFIND_PATCH: (&str, &str) = (
    "    tmid = @thi -
           (@thi - @tlo) * @ghi[imax] /
             (@ghi[imax] - alph * @glo[imax]);
",
    "    /* sbmlsim-core: the ratio first where the product underflows */
    if (SUNRabs((@thi - @tlo) * @ghi[imax]) < SUN_SMALL_REAL)
    {
      tmid = @thi - (@thi - @tlo) *
                      (@ghi[imax] / (@ghi[imax] - alph * @glo[imax]));
    }
    else
    {
      tmid = @thi - (@thi - @tlo) * @ghi[imax] /
                      (@ghi[imax] - alph * @glo[imax]);
    }
",
);

/// The error weights of the forward sensitivities of CVODES (`cvSensEwtSetEE` of SUNDIALS
/// 7.9.0, the tolerances of the states for the sensitivities, `CVodeSensEEtolerances`) and
/// their replacement, which raises the absolute tolerance of every component of a sensitivity
/// to what its rounding allows.
///
/// The sensitivities take part in the error test of a step (`CVodeSetSensErrCon(1)` where the
/// model carries the analytic `df/dp`), and their corrector converges in these weights. Both
/// see the rounding of a component, which does not shrink with the tolerance: below it the
/// corrections of the Newton iteration of a component stall, or its error estimate stays above
/// its tolerance, and the step size collapses until the run stops at its maximum number of
/// steps where the simulation without sensitivities succeeds. The replacement adds three
/// floors to the absolute tolerance of the component `i` of a sensitivity `s`, each of them
/// the rounding of one source:
///
/// - a thousand roundings of the largest component of `s`, `1000 u max|s|`: the rounding of
///   the linear solve, which spreads over every component (a component near 0 of a sensitivity
///   whose largest component is `1e6`);
/// - ten roundings of the residual of the corrector in that component,
///   `10 u |h| sum_j |J_ij s_j|` with the jacobian of the last setup of the linear solver: a
///   fast reaction (a rate constant of `1e8`) puts terms into the residual which are far larger
///   than the component itself and cancel, and their rounding grows with the step;
/// - a hundredth of the tolerance of the state, `0.01 (rtol |y_i| + atol_i)`: the rounding of
///   `df/dp` and of the right hand side, whose terms scale with the states (`turnover * (68190
///   - EGFR)` of `Fujita_SciSignal2010`, whose two terms cancel at the steady state of `EGFR`
///   and leave its sensitivity `2e-5` beside a rounding of `1e-11`).
///
/// Each floor is far below the tolerance of a component which matters for an objective: the
/// gradient of `Fujita_SciSignal2010` is the one of AMICI to `2e-4` of itself at the tolerances
/// `1e-8`, `1e-10` and `1e-12` where the error test without them stalls from `1e-10` on, and at
/// 20 points drawn in the bounds every sensitivity integrates at those tolerances (see
/// `tests/sensitivities.rs` of `sbmlsim-petab`). The jacobian is read where the linear solver
/// holds one (a dense or sparse matrix); the vectors are serial, the ones of the engine.
const SENSITIVITY_WEIGHTS_PATCH: (&str, &str) = (
    "static int cvSensEwtSetEE(CVodeMem cv_mem, N_Vector* yScur, N_Vector* weightS)
{
  int is;
  N_Vector pyS;
  int flag;

  /* Use tempvS[0] as temporary storage for the scaled sensitivity */
  pyS = cv_mem->cv_tempvS[0];

  for (is = 0; is < cv_mem->cv_Ns; is++)
  {
    N_VScale(cv_mem->cv_pbar[is], yScur[is], pyS);
    flag = cv_mem->cv_efun(pyS, weightS[is], cv_mem->cv_e_data);
    if (flag != 0) { return (-1); }
    N_VScale(cv_mem->cv_pbar[is], weightS[is], weightS[is]);
  }
  return (0);
}
",
    "#include \"cvodes_ls_impl.h\"
#include <sunmatrix/sunmatrix_dense.h>
#include <sunmatrix/sunmatrix_sparse.h>

/* sbmlsim-core: the floors of the absolute tolerance of a component of a sensitivity, in
   roundings of its largest component, in roundings of the residual of its corrector and as a
   share of the tolerance of its state */
#define SBMLSIM_SENS_LARGEST SUN_RCONST(1000.0)
#define SBMLSIM_SENS_RESIDUAL SUN_RCONST(10.0)
#define SBMLSIM_SENS_STATE SUN_RCONST(0.01)

static int cvSensEwtSetEE(CVodeMem cv_mem, N_Vector* yScur, N_Vector* weightS)
{
  int is;
  N_Vector pyS;
  int flag;
  CVLsMem ls;
  SUNMatrix jac;
  sunindextype n, i, k, col;
  sunindextype *pointers, *rows;
  sunrealtype largest, residual, *s, *w, *r, *ewt, *data;

  /* Use tempvS[0] as temporary storage for the scaled sensitivity */
  pyS = cv_mem->cv_tempvS[0];

  /* sbmlsim-core: the jacobian of the last setup of the linear solver, if it holds one */
  ls  = (CVLsMem)cv_mem->cv_lmem;
  jac = (ls != NULL && ls->savedJ != NULL && ls->nje > 0) ? ls->savedJ : NULL;
  if (jac != NULL && SUNMatGetID(jac) != SUNMATRIX_DENSE &&
      SUNMatGetID(jac) != SUNMATRIX_SPARSE)
  {
    jac = NULL;
  }
  residual = SBMLSIM_SENS_RESIDUAL * cv_mem->cv_uround * SUNRabs(cv_mem->cv_h);
  ewt      = N_VGetArrayPointer(cv_mem->cv_ewt);
  n        = N_VGetLength(cv_mem->cv_ewt);

  for (is = 0; is < cv_mem->cv_Ns; is++)
  {
    N_VScale(cv_mem->cv_pbar[is], yScur[is], pyS);
    flag = cv_mem->cv_efun(pyS, weightS[is], cv_mem->cv_e_data);
    if (flag != 0) { return (-1); }
    N_VScale(cv_mem->cv_pbar[is], weightS[is], weightS[is]);
    /* sbmlsim-core: the floors of the absolute tolerance of every component */
    s       = N_VGetArrayPointer(yScur[is]);
    w       = N_VGetArrayPointer(weightS[is]);
    r       = N_VGetArrayPointer(pyS);
    largest = SBMLSIM_SENS_LARGEST * cv_mem->cv_uround * N_VMaxNorm(yScur[is]);
    for (i = 0; i < n; i++) { r[i] = ZERO; }
    if (jac != NULL && SUNMatGetID(jac) == SUNMATRIX_SPARSE)
    {
      pointers = SUNSparseMatrix_IndexPointers(jac);
      rows     = SUNSparseMatrix_IndexValues(jac);
      data     = SUNSparseMatrix_Data(jac);
      for (col = 0; col < n; col++)
      {
        for (k = pointers[col]; k < pointers[col + 1]; k++)
        {
          r[rows[k]] += SUNRabs(data[k] * s[col]);
        }
      }
    }
    else if (jac != NULL)
    {
      data = SUNDenseMatrix_Data(jac);
      for (col = 0; col < n; col++)
      {
        for (i = 0; i < n; i++) { r[i] += SUNRabs(data[col * n + i] * s[col]); }
      }
    }
    for (i = 0; i < n; i++)
    {
      w[i] = ONE / (ONE / w[i] + largest + residual * r[i] + SBMLSIM_SENS_STATE / ewt[i]);
    }
  }
  return (0);
}
",
);

fn main() {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let third_party = manifest.join("../../third_party");
    let sundials = third_party.join("sundials");
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let target = env::var("TARGET").unwrap();
    let wasm = target == "wasm32-wasip1";
    // windows has no POSIX timers: SUNDIALS profiles with the timers of windows, as its CMake
    // build configures it; no solver reads a timer
    let windows = env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows");

    for source in SUNDIALS_SOURCES {
        require(&sundials.join("src").join(source));
    }
    for source in CRATE_SOURCES {
        require(&manifest.join(source));
    }

    for key in c_flag_variables() {
        // SAFETY: the build script is single threaded here (`cc` starts its threads later)
        unsafe { env::remove_var(key) };
    }
    let mut build = cc::Build::new();
    build.inherit_rustflags(false);
    let compiler_name = if wasm {
        println!("cargo:rerun-if-env-changed=WASI_SDK_PATH");
        let sdk = PathBuf::from(env::var("WASI_SDK_PATH").unwrap_or_else(|_| {
            panic!("building for wasm32-wasip1 needs WASI_SDK_PATH, the directory of wasi-sdk 34")
        }));
        require(&sdk.join("bin/clang"));
        build
            .compiler(sdk.join("bin/clang"))
            .archiver(sdk.join("bin/llvm-ar"))
            .flag(format!(
                "--sysroot={}",
                sdk.join("share/wasi-sysroot").display()
            ))
            .flag("-msimd128");
        "Clang"
    } else {
        if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") && !compiler_given() {
            // cl of MSVC reads neither the GNU attributes of the configuration of SUNDIALS nor
            // the flags which fix the bits (`-ffp-contract=off`), so a windows build compiles the
            // C with clang of LLVM for the target of MSVC unless a compiler is given
            build.compiler("clang");
        }
        if build.get_compiler().is_like_clang() {
            "Clang"
        } else {
            "GNU"
        }
    };
    let flags = if wasm {
        "-O3 -DNDEBUG -ffp-contract=off -fno-fast-math -msimd128"
    } else {
        "-O3 -DNDEBUG -ffp-contract=off -fno-fast-math"
    };
    build
        .opt_level(3)
        .debug(false)
        .define("NDEBUG", None)
        .flag("-ffp-contract=off")
        .flag("-fno-fast-math")
        .flag("-std=gnu11")
        // SUNDIALS as a static library
        .define("SUNDIALS_STATIC_DEFINE", None)
        // `-w`: the warnings of the C of SUNDIALS are not ours; what the compiler
        // still writes, the errors, reaches the output of cargo
        .warnings(false)
        .cargo_warnings(true);

    let include = out.join("include");
    write_config(&include, compiler_name, flags, !windows);
    // `pow` of mathlib for every C source (`SUNRpowerR` of the step size control), on every
    // target, see [`write_pow`]
    let pow = write_pow(&include);
    build.flag("-include").flag(pow.display().to_string());
    build
        .include(&include)
        .include(sundials.join("include"))
        .include(sundials.join("src/sundials"))
        // the headers of the patched sources, which are compiled from `OUT_DIR`
        .include(sundials.join("src/cvodes"))
        .include(sundials.join("src/ida"));
    for source in SUNDIALS_SOURCES {
        match PATCHED_SOURCES.iter().find(|(path, _)| path == source) {
            Some((path, prefix)) => build.file(patched(
                &sundials.join("src").join(path),
                prefix,
                &out.join("patched"),
            )),
            None => build.file(sundials.join("src").join(source)),
        };
    }
    for source in CRATE_SOURCES {
        build.file(manifest.join(source));
    }
    build.compile("sbmlsim_csolvers");
    if !wasm && env::var("CARGO_CFG_TARGET_FAMILY").as_deref() == Ok("unix") {
        println!("cargo:rustc-link-lib=m");
    }

    println!("cargo:rerun-if-changed=build.rs");
    for dir in [
        manifest.join("csrc"),
        sundials.join("include"),
        sundials.join("src/sundials"),
        sundials.join("src/cvode"),
        sundials.join("src/cvodes"),
        sundials.join("src/ida"),
        sundials.join("src/nvector/serial"),
        sundials.join("src/sunmatrix/band"),
        sundials.join("src/sunmatrix/dense"),
        sundials.join("src/sunmatrix/sparse"),
        sundials.join("src/sunlinsol/dense"),
        sundials.join("src/sunnonlinsol/newton"),
        sundials.join("src/sunnonlinsol/fixedpoint"),
    ] {
        println!("cargo:rerun-if-changed={}", dir.display());
    }
}

/// The prediction of CVODES (`cvPredict`), the Nordsieck array multiplied by the Pascal
/// triangle, `q (q + 1) / 2` sums of two vectors of the array, and its replacement: one pass
/// over the array which computes the same sums in the same order element by element in
/// registers (every sum of the original reads and writes the same element of the vectors, so
/// the order of the sums of one element is all that fixes its bits), for the serial vectors of
/// the engine; another vector keeps the original loop.
const PREDICT_PATCH: (&str, &str) = (
    "  for (k = 1; k <= cv_mem->cv_q; k++)
  {
    for (j = cv_mem->cv_q; j >= k; j--)
    {
      N_VLinearSum(ONE, cv_mem->cv_zn[j - 1], ONE, cv_mem->cv_zn[j],
                   cv_mem->cv_zn[j - 1]);
    }
  }

  SUNLogExtraDebugVec(CV_LOGGER, \"forward\", cv_mem->cv_zn[0], \"zn_0(:) =\");
",
    "  /* sbmlsim-core: the sums element by element in one pass */
  if (!sbmlsim_predict(cv_mem->cv_zn, cv_mem->cv_q))
  {
    for (k = 1; k <= cv_mem->cv_q; k++)
    {
      for (j = cv_mem->cv_q; j >= k; j--)
      {
        N_VLinearSum(ONE, cv_mem->cv_zn[j - 1], ONE, cv_mem->cv_zn[j],
                     cv_mem->cv_zn[j - 1]);
      }
    }
  }

  SUNLogExtraDebugVec(CV_LOGGER, \"forward\", cv_mem->cv_zn[0], \"zn_0(:) =\");
",
);

/// The weights of CVODES for a vector of absolute tolerances (`cvEwtSetSV`), which it sets at
/// every step: `|y|`, `rtol |y| + atol`, the minimum of that and its reciprocal, four passes
/// over the vectors and four calls of the vector operations, and their replacement for the
/// serial vectors of the engine: one pass for `rtol |y| + atol` (the operations of `N_VAbs` and
/// of `N_VLinearSum`, whose special cases of a coefficient 1 give the same bits), the minimum
/// as `N_VMin` takes it, and one pass for the reciprocals, so every weight has its bits.
/// Another vector keeps the original.
const WEIGHTS_PATCH: (&str, &str) = (
    "static int cvEwtSetSV(CVodeMem cv_mem, N_Vector ycur, N_Vector weight)
{
  N_VAbs(ycur, cv_mem->cv_tempv);",
    "static int cvEwtSetSV(CVodeMem cv_mem, N_Vector ycur, N_Vector weight)
{
  /* sbmlsim-core: two passes over the arrays (WEIGHTS_PATCH of build.rs) */
  sunrealtype* yd = N_VGetArrayPointer(ycur);
  sunrealtype* td = N_VGetArrayPointer(cv_mem->cv_tempv);
  sunrealtype* ad = N_VGetArrayPointer(cv_mem->cv_Vabstol);
  sunrealtype* wd = N_VGetArrayPointer(weight);
  if (yd != NULL && td != NULL && ad != NULL && wd != NULL)
  {
    sunindextype n    = N_VGetLength(ycur);
    sunrealtype rtol = cv_mem->cv_reltol;
    for (sunindextype i = 0; i < n; i++) { td[i] = rtol * SUNRabs(yd[i]) + ad[i]; }
    if (cv_mem->cv_atolmin0)
    {
      sunrealtype min = td[0];
      for (sunindextype i = 1; i < n; i++)
      {
        if (td[i] < min) { min = td[i]; }
      }
      if (min <= ZERO) { return (-1); }
    }
    for (sunindextype i = 0; i < n; i++) { wd[i] = ONE / td[i]; }
    return (0);
  }
  N_VAbs(ycur, cv_mem->cv_tempv);",
);

/// The residual of the Newton iteration of CVODES (`cvNlsResidual`), `rl1 zn[1] + ycor` and then
/// `- gamma ftemp` added, two passes and two calls of `N_VLinearSum`, and its replacement for the
/// serial vectors of the engine: both in one pass, element by element in the same order (the
/// special cases of `N_VLinearSum` for a coefficient of 1 or -1 give the same bits). Another
/// vector keeps the original.
const RESIDUAL_PATCH: (&str, &str) = (
    "  /* compute the resiudal */
  N_VLinearSum(cv_mem->cv_rl1, cv_mem->cv_zn[1], ONE, ycor, res);
  N_VLinearSum(-cv_mem->cv_gamma, cv_mem->cv_ftemp, ONE, res, res);
",
    "  /* compute the resiudal */
  /* sbmlsim-core: in one pass over the arrays (RESIDUAL_PATCH of build.rs) */
  {
    sunrealtype* zd = N_VGetArrayPointer(cv_mem->cv_zn[1]);
    sunrealtype* yd = N_VGetArrayPointer(ycor);
    sunrealtype* fd = N_VGetArrayPointer(cv_mem->cv_ftemp);
    sunrealtype* rd = N_VGetArrayPointer(res);
    if (zd != NULL && yd != NULL && fd != NULL && rd != NULL)
    {
      sunindextype n  = N_VGetLength(res);
      sunrealtype rl1 = cv_mem->cv_rl1;
      sunrealtype g   = -cv_mem->cv_gamma;
      for (sunindextype i = 0; i < n; i++)
      {
        sunrealtype r = rl1 * zd[i] + yd[i];
        rd[i]         = r + g * fd[i];
      }
      return (CV_SUCCESS);
    }
  }
  N_VLinearSum(cv_mem->cv_rl1, cv_mem->cv_zn[1], ONE, ycor, res);
  N_VLinearSum(-cv_mem->cv_gamma, cv_mem->cv_ftemp, ONE, res, res);
",
);

/// The fused prediction of [`PREDICT_PATCH`], put before `cvPredict`: 0 where a vector of the
/// array has no array of values (the original loop then runs), else 1 after the prediction.
/// `z[j - 1] += z[j]` in the order of the loops of the original, per element; the orders of
/// BDF (up to 5) are unrolled.
const PREDICT_KERNEL: &str = r#"/* sbmlsim-core: the prediction element by element (PREDICT_PATCH of build.rs) */
#define SBMLSIM_PREDICT_ORDER(Q)                                              \
  for (sunindextype i = 0; i < n; i++)                                        \
  {                                                                           \
    sunrealtype z[Q + 1];                                                     \
    for (int j = 0; j <= Q; j++) { z[j] = d[j][i]; }                          \
    for (int k = 1; k <= Q; k++)                                              \
    {                                                                         \
      for (int j = Q; j >= k; j--) { z[j - 1] += z[j]; }                      \
    }                                                                         \
    for (int j = 0; j < Q; j++) { d[j][i] = z[j]; }                           \
  }
static int sbmlsim_predict(N_Vector* zn, int q)
{
  sunrealtype* d[L_MAX];
  if (q < 1 || q >= L_MAX) { return 0; }
  for (int j = 0; j <= q; j++)
  {
    d[j] = N_VGetArrayPointer(zn[j]);
    if (d[j] == NULL) { return 0; }
  }
  sunindextype n = N_VGetLength(zn[0]);
  switch (q)
  {
  case 1: SBMLSIM_PREDICT_ORDER(1) break;
  case 2: SBMLSIM_PREDICT_ORDER(2) break;
  case 3: SBMLSIM_PREDICT_ORDER(3) break;
  case 4: SBMLSIM_PREDICT_ORDER(4) break;
  case 5: SBMLSIM_PREDICT_ORDER(5) break;
  default:
    for (sunindextype i = 0; i < n; i++)
    {
      sunrealtype z[L_MAX];
      for (int j = 0; j <= q; j++) { z[j] = d[j][i]; }
      for (int k = 1; k <= q; k++)
      {
        for (int j = q; j >= k; j--) { z[j - 1] += z[j]; }
      }
      for (int j = 0; j < q; j++) { d[j][i] = z[j]; }
    }
  }
  return 1;
}

static void cvPredict(CVodeMem cv_mem)
{"#;

/// Writes `sbmlsim_pow.h` into `include` and gives its path: `pow` of mathlib as C
/// (`sbmlsim_mathlib::arm::c_source`), which every source of the crate includes first, and
/// `pow` defined as a macro of it, so the `SUNRpowerR` of SUNDIALS (the factors of the step
/// size of CVODES and IDA) computes the bits of mathlib and not those of the C library of the
/// target: `<math.h>` of glibc takes another `pow` on a processor with fused multiply adds, which
/// differs in the last bit of about 1 in 1500 results and with it the step sizes, from those of
/// wasi-libc, whose `pow` is the one of mathlib (both are ARM optimized-routines).
fn write_pow(include: &Path) -> PathBuf {
    fs::create_dir_all(include).unwrap();
    let path = include.join("sbmlsim_pow.h");
    let text = format!(
        "/* pow of mathlib (sbmlsim-csolvers, build.rs) */\n\
         #ifndef SBMLSIM_POW_H\n#define SBMLSIM_POW_H\n#include <math.h>\n{}\n\
         #define pow(x, y) sbmlsim_sundials_pow((x), (y))\n#endif\n",
        sbmlsim_mathlib::arm::c_source("sbmlsim_sundials_")
    );
    fs::write(&path, text).unwrap();
    path
}

/// Writes `source` with [`ROOTFIND_PATCH`] for the members of `prefix`, the one of IDA with
/// [`IDA_INITIAL_STEP_PATCH`] and the one of CVODES with [`INITIAL_STEP_PATCH`],
/// [`SENSITIVITY_WEIGHTS_PATCH`] and [`PREDICT_PATCH`] as well, into `dir` and gives the path of
/// the copy; panics when the source has a patched block not exactly once (another release of
/// SUNDIALS, which needs the patch checked).
fn patched(source: &Path, prefix: &str, dir: &Path) -> PathBuf {
    // a checkout of windows may have the line ends of windows, the patch has the ones of unix
    let mut text = fs::read_to_string(source).unwrap().replace("\r\n", "\n");
    let mut patches = Vec::new();
    if source.ends_with("cvodes/cvodes_nls.c") {
        patches.push((
            RESIDUAL_PATCH.0.to_string(),
            RESIDUAL_PATCH.1.to_string(),
            "the residual of its Newton iteration: check RESIDUAL_PATCH",
        ));
    } else {
        patches.push((
            ROOTFIND_PATCH.0.replace('@', prefix),
            ROOTFIND_PATCH.1.replace('@', prefix),
            "the secant of its root finding: check ROOTFIND_PATCH",
        ));
    }
    if source.ends_with("ida/ida.c") {
        patches.push((
            IDA_INITIAL_STEP_PATCH.0.to_string(),
            IDA_INITIAL_STEP_PATCH.1.to_string(),
            "the automatic initial step: check IDA_INITIAL_STEP_PATCH",
        ));
    }
    if source.ends_with("cvodes/cvodes.c") {
        patches.push((
            INITIAL_STEP_PATCH.0.to_string(),
            INITIAL_STEP_PATCH.1.to_string(),
            "the automatic initial step: check INITIAL_STEP_PATCH",
        ));
        patches.push((
            SENSITIVITY_WEIGHTS_PATCH.0.to_string(),
            SENSITIVITY_WEIGHTS_PATCH.1.to_string(),
            "the weights of its sensitivities: check SENSITIVITY_WEIGHTS_PATCH",
        ));
        patches.push((
            PREDICT_PATCH.0.to_string(),
            PREDICT_PATCH.1.to_string(),
            "the prediction: check PREDICT_PATCH",
        ));
        patches.push((
            WEIGHTS_PATCH.0.to_string(),
            WEIGHTS_PATCH.1.to_string(),
            "the weights of a vector of absolute tolerances: check WEIGHTS_PATCH",
        ));
        patches.push((
            "static void cvPredict(CVodeMem cv_mem)\n{".to_string(),
            PREDICT_KERNEL.to_string(),
            "the definition of cvPredict: check PREDICT_KERNEL",
        ));
    }
    for (old, new, what) in patches {
        assert_eq!(
            text.matches(&old).count(),
            1,
            "{} has {what} not exactly once",
            source.display()
        );
        text = text.replace(&old, &new);
    }
    fs::create_dir_all(dir).unwrap();
    let path = dir.join(source.file_name().unwrap());
    fs::write(&path, text).unwrap();
    path
}

/// Panics with the hint to check out the submodules when `path` does not exist.
fn require(path: &Path) {
    assert!(
        path.exists(),
        "{} does not exist; run `git submodule update --init` (and set WASI_SDK_PATH for wasm32-wasip1)",
        path.display()
    );
}

/// The variables of C flags in the environment which `cc` would append to the flags of the
/// crate: `CFLAGS` and its variants of a target and a kind (`CFLAGS_<target>`,
/// `TARGET_CFLAGS`, `HOST_CFLAGS`).
fn c_flag_variables() -> Vec<std::ffi::OsString> {
    env::vars_os()
        .map(|(key, _)| key)
        .filter(|key| {
            key.to_str().is_some_and(|key| {
                key == "CFLAGS"
                    || key.starts_with("CFLAGS_")
                    || key == "TARGET_CFLAGS"
                    || key == "HOST_CFLAGS"
            })
        })
        .collect()
}

/// Whether the environment names the C compiler `cc` takes: `CC`, its variants of a target
/// (`CC_<target>`, with `-` or `_`) and `TARGET_CC`.
fn compiler_given() -> bool {
    let target = env::var("TARGET").unwrap_or_default();
    let names = [
        "CC".to_string(),
        format!("CC_{target}"),
        format!("CC_{}", target.replace('-', "_")),
        "TARGET_CC".to_string(),
    ];
    for name in &names {
        println!("cargo:rerun-if-env-changed={name}");
    }
    names.iter().any(|name| env::var_os(name).is_some())
}

/// Writes `sundials/sundials_config.h` and `sundials/sundials_export.h` into `include`.
///
/// The configuration is the one CMake writes for this build: double precision, `int32_t`
/// indices, `long int` counters, no third-party library, no MPI, the logging level 0 (no logging: the logger of a
/// context reads no environment variable and writes nothing, the engine records the errors with
/// an error handler of its own), the POSIX timers of the profiler where the target has them
/// (`posix_timers`, every target but windows), and the modules of [`SUNDIALS_SOURCES`].
///
/// The indices are 32 bits, also natively, so every target computes with the same code: half
/// the memory of the index arrays of the sparse matrix and of the factors of the sparse solver,
/// whose indices are 32 bits as well, and no conversion of a 64 bit index into a 32 bit address
/// in wasm32 (with KLU, the sparse solver before, this made the runs 3 to 6% faster in wasm). The engine refuses a model whose matrix would
/// not fit (`sbmlsim-engine`, `solver::check_index_range`).
fn write_config(include: &Path, compiler: &str, flags: &str, posix_timers: bool) {
    let dir = include.join("sundials");
    fs::create_dir_all(&dir).unwrap();
    let (major, minor, patch) = SUNDIALS_VERSION;
    let mut config = String::new();
    let lines = [
        "/* Generated by the build script of sbmlsim-csolvers. */",
        "#ifndef _SUNDIALS_CONFIG_H",
        "#define _SUNDIALS_CONFIG_H",
        "#include \"sundials/sundials_export.h\"",
        "#if defined(__cplusplus)",
        "#define SUNDIALS_NOEXCEPT noexcept",
        "#else",
        "#define SUNDIALS_NOEXCEPT",
        "#endif",
        "#ifndef SUNDIALS_DEPRECATED_MSG",
        "#define SUNDIALS_DEPRECATED_MSG(msg) __attribute__((__deprecated__(msg)))",
        "#endif",
        "#ifndef SUNDIALS_DEPRECATED_EXPORT_MSG",
        "#define SUNDIALS_DEPRECATED_EXPORT_MSG(msg) SUNDIALS_EXPORT SUNDIALS_DEPRECATED_MSG(msg)",
        "#endif",
        "#ifndef SUNDIALS_DEPRECATED_NO_EXPORT_MSG",
        "#define SUNDIALS_DEPRECATED_NO_EXPORT_MSG(msg) SUNDIALS_NO_EXPORT SUNDIALS_DEPRECATED_MSG(msg)",
        "#endif",
    ];
    for line in lines {
        writeln!(config, "{line}").unwrap();
    }
    writeln!(
        config,
        "#define SUNDIALS_VERSION \"{major}.{minor}.{patch}\""
    )
    .unwrap();
    writeln!(config, "#define SUNDIALS_VERSION_MAJOR {major}").unwrap();
    writeln!(config, "#define SUNDIALS_VERSION_MINOR {minor}").unwrap();
    writeln!(config, "#define SUNDIALS_VERSION_PATCH {patch}").unwrap();
    writeln!(config, "#define SUNDIALS_VERSION_LABEL \"\"").unwrap();
    writeln!(
        config,
        "#define SUNDIALS_GIT_VERSION \"v{major}.{minor}.{patch}\""
    )
    .unwrap();
    let defines = [
        ("SUNDIALS_C_COMPILER_HAS_BUILTIN_EXPECT", ""),
        ("SUNDIALS_C_COMPILER_HAS_ATTRIBUTE_ASSUME", ""),
        ("SUNDIALS_C_COMPILER_HAS_ATTRIBUTE_UNUSED", ""),
        ("SUNDIALS_DOUBLE_PRECISION", "1"),
        ("SUNDIALS_INT32_T", "1"),
        ("SUNDIALS_INDEX_TYPE", "int32_t"),
        ("SUNDIALS_COUNTER_TYPE", "long int"),
        ("SUNDIALS_LOGGING_LEVEL", "0"),
        ("SUN_C_COMPILER", &format!("\"{compiler}\"")),
        ("SUN_C_COMPILER_VERSION", "\"\""),
        ("SUN_C_COMPILER_FLAGS", &format!("\"{flags}\"")),
        ("SUN_CXX_COMPILER", "\"\""),
        ("SUN_CXX_COMPILER_VERSION", "\"\""),
        ("SUN_CXX_COMPILER_FLAGS", "\"\""),
        ("SUN_FORTRAN_COMPILER", "\"\""),
        ("SUN_FORTRAN_COMPILER_VERSION", "\"\""),
        ("SUN_FORTRAN_COMPILER_FLAGS", "\"\""),
        ("SUN_BUILD_TYPE", "\"Release\""),
        ("SUN_JOB_ID", "\"sbmlsim-csolvers\""),
        ("SUN_JOB_START_TIME", "\"\""),
        ("SUN_TPL_LIST", "\"\""),
        ("SUN_TPL_LIST_SIZE", "\"\""),
        ("SUNDIALS_SPACK_VERSION", "\"\""),
        ("SUNDIALS_MPI_ENABLED", "0"),
        ("SUNDIALS_CVODE", "1"),
        ("SUNDIALS_IDA", "1"),
        ("SUNDIALS_NVECTOR_SERIAL", "1"),
        ("SUNDIALS_SUNMATRIX_BAND", "1"),
        ("SUNDIALS_SUNMATRIX_DENSE", "1"),
        ("SUNDIALS_SUNMATRIX_SPARSE", "1"),
        ("SUNDIALS_SUNLINSOL_DENSE", "1"),
        ("SUNDIALS_SUNNONLINSOL_NEWTON", "1"),
        ("SUNDIALS_SUNNONLINSOL_FIXEDPOINT", "1"),
    ];
    for (name, value) in defines {
        writeln!(config, "#define {name} {value}").unwrap();
    }
    if posix_timers {
        writeln!(config, "#define SUNDIALS_HAVE_POSIX_TIMERS").unwrap();
    }
    writeln!(config, "#endif /* _SUNDIALS_CONFIG_H */").unwrap();
    write_if_changed(&dir.join("sundials_config.h"), &config);

    let export = "\
/* Generated by the build script of sbmlsim-csolvers: a static library, nothing is exported. */
#ifndef SUNDIALS_EXPORT_H
#define SUNDIALS_EXPORT_H
#define SUNDIALS_EXPORT
#define SUNDIALS_NO_EXPORT
#ifndef SUNDIALS_DEPRECATED_ATTRIBUTE
#define SUNDIALS_DEPRECATED_ATTRIBUTE __attribute__((__deprecated__))
#endif
#ifndef SUNDIALS_DEPRECATED_ATTRIBUTE_EXPORT
#define SUNDIALS_DEPRECATED_ATTRIBUTE_EXPORT SUNDIALS_EXPORT SUNDIALS_DEPRECATED_ATTRIBUTE
#endif
#ifndef SUNDIALS_DEPRECATED_ATTRIBUTE_NO_EXPORT
#define SUNDIALS_DEPRECATED_ATTRIBUTE_NO_EXPORT SUNDIALS_NO_EXPORT SUNDIALS_DEPRECATED_ATTRIBUTE
#endif
#endif /* SUNDIALS_EXPORT_H */
";
    write_if_changed(&dir.join("sundials_export.h"), export);
}

/// Writes `contents` to `path` unless it has them already.
fn write_if_changed(path: &Path, contents: &str) {
    if fs::read_to_string(path).ok().as_deref() != Some(contents) {
        fs::write(path, contents).unwrap();
    }
}
