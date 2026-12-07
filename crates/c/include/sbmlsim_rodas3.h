/* sbmlsim_rodas3.h: the integrator of the CUDA target of sbmlsim-core (sbmlsim-c), Rodas3 with
   an adaptive step per point, one GPU thread per point.

   CUDA C that also compiles as C++17 on the host: no allocation, no call outside the model and
   the math functions, no function pointer, every work array of a size the model fixes at
   compile time, every floating value REAL (double or float) and every literal cast to it.
   sbmlsim-c pastes this file into the source of a model after the math, the model functions
   and the macros below, with the prefix of every function and macro of the integrator made the
   symbol prefix of the model (<prefix>rodas3_ and <prefix>RODAS3_), so the integrator of a
   model is its own and the sources of several models may be one translation unit. The macros:

     SBMLSIM_CUDA_FN               the qualifier of every function but the per-point entry
                                   (static inline, and __host__ __device__ under a CUDA
                                   compiler)
     SBMLSIM_CUDA_ENTRY            the qualifier of the per-point entry sbmlsim_rodas3_point:
                                   that of every function under a CUDA compiler, extern "C" on
                                   the host, so a host build exports it
     SBMLSIM_RODAS3_N              the number of states, at least 1
     SBMLSIM_RODAS3_N_PARAMETERS   the number of the parameters of a point
     SBMLSIM_RODAS3_N_MEMORY       the length of p: the parameters of a point and the constants
                                   behind them, at least 1
     SBMLSIM_RODAS3_LU_NNZ         the number of the slots of the sparse LU
     SBMLSIM_RODAS3_CONSTANTS      void (REAL *p): the constants from the parameters
     SBMLSIM_RODAS3_RHS            void (REAL t, const REAL *y, const REAL *p, REAL *out): the
                                   right hand side
     SBMLSIM_RODAS3_DFDT           the same arguments: the derivative of the right hand side in
                                   the time, defined only for a model whose rates depend on it
     SBMLSIM_RODAS3_JAC_INTO_LU    void (REAL t, const REAL *y, const REAL *p, REAL g, REAL *a):
                                   g I - J into the slots of the LU, every slot written
     SBMLSIM_RODAS3_LU_FACTOR      void (REAL *a): the factorization in place, without pivoting
     SBMLSIM_RODAS3_LU_SOLVE       void (const REAL *a, REAL *b): solves with the factors in
                                   place of b

   The method is Rodas3 with the coefficients of KPP (the Rosenbrock integrators of the Kinetic
   PreProcessor, int/rosenbrock.f90, subroutine Rodas3; A. Sandu et al., Benchmarking stiff ODE
   solvers for atmospheric chemistry problems II: Rosenbrock solvers, Atmos. Environ. 31, 1997):
   4 stages, order 3 with an embedded solution of order 2, stiffly accurate, gamma = 1/2, so one
   LU of 1/(gamma h) I - J per step attempt. In KPP's formulation a stage is

     K_i = f(t + alpha_i h, y + sum_j a_ij K_j) + sum_j (c_ij / h) K_j + gamma_i h df/dt

   solved with the matrix, with alpha = (0, 0, 1, 1), a_31 = 2, a_41 = 2, a_43 = 1 (the others
   0, so stage 2 reuses the rates of stage 1), c_21 = 4, c_31 = 1, c_32 = -1, c_41 = 1,
   c_42 = -1, c_43 = -8/3, and for a model whose rates depend on the time gamma_1 = 1/2,
   gamma_2 = 3/2 (gamma_3 = gamma_4 = 0) times df/dt at (t, y). The solution is
   y + 2 K_1 + K_3 + K_4 (m = (2, 0, 1, 1)), the argument of stage 4 plus K_4, and K_4 the
   estimate of its error (e = (0, 0, 0, 1)).

   One step attempt (sbmlsim_rodas3_step) gives the candidate and the root mean square of K_4
   scaled by atol + rtol max(|y|, |y_new|); an error which is not finite, or a candidate which
   is not, is 1e30 and rejects the step hard. The step control is the standard one of an
   embedded pair of orders 3 and 2 (Hairer, Norsett and Wanner, Solving Ordinary Differential
   Equations I, section II.4): a step is accepted at an error of at most 1, the next step is
   h times 0.9 / err^(1/3) bounded by 0.2 and 6 (by 0.2 and 1 right after a rejection). A step
   which would pass t1 is shortened to end at t1; after it the next step is at least the one
   before the shortening, so a short last step of an interval does not shrink the first one of
   the next. A point without a step (h <= 0 or not finite) starts with the
   estimate of Hairer and Wanner (HINIT, one explicit Euler step) for a method of order 3. The
   first step, the caller's or the estimate, is at least h_min: one below it (a step kept from
   a longer interval, a state at 0 whose rate is tiny against atol) starts at h_min, and the
   point fails only where a step it takes would fall below it.

   A point integrates in the time tau from t0, from 0 to t1 - t0 (computed once), and the model
   reads the time t0 + tau: far from 0 a step stays far larger than the rounding of tau (a float
   at t0 = 86400, a day in seconds, has an ulp of 7.8e-3), only the time the model reads is
   rounded to REAL.

   The integration of a point ends with a status: 0 at t1; 1 where its next step (not the last
   one of the interval) is below h_min = 1e-10 (t1 - t0) or no longer advances tau; 2 where it
   made max_steps step attempts in the call. A point which fails keeps the state of its last
   accepted step and touches no other point.

   The points and every index of their arrays are 64-bit (long long): the arrays of a batch of
   n points and N states hold n N values, which may pass 2^31; the status of a point is an int. */

/* The error of a step which is not finite: it rejects the step and divides it by 5. */
#define SBMLSIM_RODAS3_HUGE ((REAL)1e30)

/* One step attempt of Rodas3 from (t0 + tau, y) with the step h: the candidate into y_new and
   the scaled error of K_4, SBMLSIM_RODAS3_HUGE where it or the candidate is not finite. p holds
   the parameters of the point and the constants. The model reads the time t0 + tau and, at
   stages 3 and 4, t0 + (tau + h). */
SBMLSIM_CUDA_FN REAL sbmlsim_rodas3_step(REAL t0, REAL tau, REAL h, const REAL *y, const REAL *p, REAL *y_new,
                                         REAL rtol, REAL atol) {
  enum { N = SBMLSIM_RODAS3_N };
  const REAL t = t0 + tau, t_next = t0 + (tau + h);
  const REAL ros_gamma = ((REAL)0.5);
  const REAL c21 = ((REAL)4.0), c31 = ((REAL)1.0), c32 = ((REAL)(-1.0)), c41 = ((REAL)1.0), c42 = ((REAL)(-1.0)),
             c43 = ((REAL)(-2.6666666666666665));
#ifdef SBMLSIM_RODAS3_DFDT
  const REAL ros_gamma1 = ((REAL)0.5), ros_gamma2 = ((REAL)1.5);
#endif
  REAL a[SBMLSIM_RODAS3_LU_NNZ], f[N], k1[N], k2[N], k3[N], k4[N];
  SBMLSIM_RODAS3_RHS(t, y, p, f);
  SBMLSIM_RODAS3_JAC_INTO_LU(t, y, p, ((REAL)1.0) / (ros_gamma * h), a);
  SBMLSIM_RODAS3_LU_FACTOR(a);
  const REAL hc21 = c21 / h, hc31 = c31 / h, hc32 = c32 / h, hc41 = c41 / h, hc42 = c42 / h, hc43 = c43 / h;
#ifdef SBMLSIM_RODAS3_DFDT
  REAL ft[N];
  SBMLSIM_RODAS3_DFDT(t, y, p, ft);
  const REAL hg1 = h * ros_gamma1, hg2 = h * ros_gamma2;
#endif
  /* stage 1, at (t, y) */
  for (int k = 0; k < N; k++) {
    k1[k] = f[k];
#ifdef SBMLSIM_RODAS3_DFDT
    k1[k] += hg1 * ft[k];
#endif
  }
  SBMLSIM_RODAS3_LU_SOLVE(a, k1);
  /* stage 2, at (t, y) again: the rates of stage 1 */
  for (int k = 0; k < N; k++) {
    k2[k] = f[k] + hc21 * k1[k];
#ifdef SBMLSIM_RODAS3_DFDT
    k2[k] += hg2 * ft[k];
#endif
  }
  SBMLSIM_RODAS3_LU_SOLVE(a, k2);
  /* stage 3, at (t + h, y + 2 K_1) */
  for (int k = 0; k < N; k++) y_new[k] = y[k] + ((REAL)2.0) * k1[k];
  SBMLSIM_RODAS3_RHS(t_next, y_new, p, k3);
  for (int k = 0; k < N; k++) k3[k] += hc31 * k1[k] + hc32 * k2[k];
  SBMLSIM_RODAS3_LU_SOLVE(a, k3);
  /* stage 4, at (t + h, y + 2 K_1 + K_3) */
  for (int k = 0; k < N; k++) y_new[k] = y[k] + ((REAL)2.0) * k1[k] + k3[k];
  SBMLSIM_RODAS3_RHS(t_next, y_new, p, k4);
  for (int k = 0; k < N; k++) k4[k] += hc41 * k1[k] + hc42 * k2[k] + hc43 * k3[k];
  SBMLSIM_RODAS3_LU_SOLVE(a, k4);
  /* the solution, the argument of stage 4 plus K_4, and the error K_4 */
  REAL sum    = ((REAL)0.0);
  int  all_finite = 1;
  for (int k = 0; k < N; k++) {
    const REAL y_next = y_new[k] + k4[k];
    const REAL scale  = atol + rtol * fmax(fabs(y[k]), fabs(y_next));
    const REAL e     = k4[k] / scale;
    y_new[k]          = y_next;
    all_finite        = all_finite && isfinite(y_next);
    sum += e * e;
  }
  const REAL err = sqrt(sum / ((REAL)N));
  return (all_finite && err <= SBMLSIM_RODAS3_HUGE) ? err : SBMLSIM_RODAS3_HUGE;
}

/* The first step at (t, y), at most rest: HINIT of Hairer and Wanner for a method of order 3,
   with the norm of the error of sbmlsim_rodas3_step at y. */
SBMLSIM_CUDA_FN REAL sbmlsim_rodas3_first_step(REAL t, REAL rest, const REAL *y, const REAL *p, REAL rtol,
                                               REAL atol) {
  enum { N = SBMLSIM_RODAS3_N };
  REAL f0[N], y_euler[N], f1[N];
  SBMLSIM_RODAS3_RHS(t, y, p, f0);
  REAL d0 = ((REAL)0.0), d1 = ((REAL)0.0);
  for (int k = 0; k < N; k++) {
    const REAL scale = atol + rtol * fabs(y[k]);
    d0 += (y[k] / scale) * (y[k] / scale);
    d1 += (f0[k] / scale) * (f0[k] / scale);
  }
  d0      = sqrt(d0 / ((REAL)N));
  d1      = sqrt(d1 / ((REAL)N));
  REAL h0 = (d0 < ((REAL)1e-5) || d1 < ((REAL)1e-5)) ? ((REAL)1e-6) : ((REAL)0.01) * d0 / d1;
  h0      = fmin(h0, rest);
  for (int k = 0; k < N; k++) y_euler[k] = y[k] + h0 * f0[k];
  SBMLSIM_RODAS3_RHS(t + h0, y_euler, p, f1);
  REAL d2 = ((REAL)0.0);
  for (int k = 0; k < N; k++) {
    const REAL x = (f1[k] - f0[k]) / (atol + rtol * fabs(y[k]));
    d2 += x * x;
  }
  d2              = sqrt(d2 / ((REAL)N)) / h0;
  const REAL d12  = fmax(d1, d2);
  const REAL h1   = (d12 <= ((REAL)1e-15) || !isfinite(d12)) ? fmax(((REAL)1e-6), h0 * ((REAL)1e-3))
                                                             : pow(((REAL)0.01) / d12, ((REAL)0.3333333333333333));
  const REAL first = fmin(fmin(((REAL)100.0) * h0, h1), rest);
  return (first > ((REAL)0.0) && isfinite(first)) ? first : rest;
}

/* Integrates y from t0 to t1 with the step *h to start with (an estimate where it is not
   positive and finite), see the top of the file: the status; *h becomes the step the next
   interval starts with, the accepted and rejected step attempts are added. The integration runs
   in the time tau from t0, from 0 to span = t1 - t0. */
SBMLSIM_CUDA_FN int sbmlsim_rodas3_integrate(REAL t0, REAL t1, REAL *y, const REAL *p, REAL *h_io, REAL rtol,
                                             REAL atol, int max_steps, int *accepted, int *rejected) {
  enum { N = SBMLSIM_RODAS3_N };
  if (!(t1 > t0)) return 0;
  const REAL span  = t1 - t0;
  const REAL h_min = ((REAL)1e-10) * span;
  REAL       y_new[N];
  REAL       tau = ((REAL)0.0), h = *h_io;
  if (!(h > ((REAL)0.0)) || !isfinite(h)) h = sbmlsim_rodas3_first_step(t0, span, y, p, rtol, atol);
  /* the first step at least h_min, the caller's as the estimate (as the QFunction target's): a
     step kept from an interval before, below the h_min of a shorter interval, or an estimate
     below it (a state at 0 whose rate is tiny against atol) starts at h_min instead of failing
     before the first step; the estimate is positive, finite and at most span, and a step above
     span is the last one, shortened to end at t1 */
  h = fmax(h, h_min);
  int status = 0, attempts = 0, rejected_last = 0;
  while (tau < span) {
    if (attempts >= max_steps) {
      status = 2;
      break;
    }
    /* the step before it is shortened to t1 */
    const REAL proposal = h;
    const int  last     = !(tau + h < span);
    if (last) h = span - tau;
    if (!last && (h < h_min || !(tau + h > tau))) {
      status = 1;
      break;
    }
    attempts++;
    const REAL err = sbmlsim_rodas3_step(t0, tau, h, y, p, y_new, rtol, atol);
    REAL       fac = ((REAL)0.9) / pow(fmax(err, ((REAL)1e-10)), ((REAL)0.3333333333333333));
    fac            = fmin(rejected_last ? ((REAL)1.0) : ((REAL)6.0), fmax(((REAL)0.2), fac));
    if (err <= ((REAL)1.0)) {
      for (int k = 0; k < N; k++) y[k] = y_new[k];
      tau = last ? span : tau + h;
      (*accepted)++;
      rejected_last = 0;
      h             = h * fac;
      if (last && h < proposal) h = proposal;
    } else {
      (*rejected)++;
      rejected_last = 1;
      h             = h * fac;
    }
  }
  *h_io = h;
  return status;
}

/* The parameters of the point i of n (p[k * n + i], the index in 64 bits) and the constants
   behind them into m. */
SBMLSIM_CUDA_FN void sbmlsim_rodas3_memory(const REAL *p, long long i, long long n, REAL *m) {
  for (int k = 0; k < SBMLSIM_RODAS3_N_PARAMETERS; k++) m[k] = p[(long long)k * n + i];
  SBMLSIM_RODAS3_CONSTANTS(m);
}

/* The per-point entry, stable: the point i of n of the kernel, every array a structure of arrays
   (y[k * n + i], the index in 64 bits): integrates it from t0 to t1, writes its state, step and
   status and adds its step attempts to steps[2 i] (accepted) and steps[2 i + 1] (rejected). The
   kernel and the loop of the host call it; a kernel of the caller compiled in the same
   translation unit (static inline under a CUDA compiler: the same nvcc source file or NVRTC
   program), or the caller of a host build (extern "C"), may call it too, with i = 0 and n = 1
   on the arrays of one point. */
SBMLSIM_CUDA_ENTRY void sbmlsim_rodas3_point(long long i, long long n, REAL t0, REAL t1, REAL *y, const REAL *p,
                                             REAL *h, int *status, int *steps, REAL rtol, REAL atol, int max_steps) {
  REAL yi[SBMLSIM_RODAS3_N], m[SBMLSIM_RODAS3_N_MEMORY];
  for (int k = 0; k < SBMLSIM_RODAS3_N; k++) yi[k] = y[(long long)k * n + i];
  sbmlsim_rodas3_memory(p, i, n, m);
  REAL hi = h[i];
  int  accepted = 0, rejected = 0;
  status[i] = sbmlsim_rodas3_integrate(t0, t1, yi, m, &hi, rtol, atol, max_steps, &accepted, &rejected);
  for (int k = 0; k < SBMLSIM_RODAS3_N; k++) y[(long long)k * n + i] = yi[k];
  h[i] = hi;
  steps[2 * i] += accepted;
  steps[2 * i + 1] += rejected;
}

/* One step attempt of one point of the parameters p (N_PARAMETERS) at (t, y) with the step h:
   sbmlsim_rodas3_step after the constants of the point. */
SBMLSIM_CUDA_FN REAL sbmlsim_rodas3_point_step(REAL t, REAL h, const REAL *y, const REAL *p, REAL *y_new, REAL rtol,
                                               REAL atol) {
  REAL m[SBMLSIM_RODAS3_N_MEMORY];
  sbmlsim_rodas3_memory(p, 0, 1, m);
  return sbmlsim_rodas3_step(t, ((REAL)0.0), h, y, m, y_new, rtol, atol);
}
