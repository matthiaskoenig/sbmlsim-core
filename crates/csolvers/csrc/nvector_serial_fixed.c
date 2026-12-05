/* Serial-vector kernels for the small systems common in SBML. The ordinary
 * SUNDIALS implementation remains the fallback for other lengths and sums.
 * Keep the arithmetic order of nvector_serial.c, including its axpy cases. */
#include <math.h>
#include <nvector/nvector_serial.h>
#include <sundials/priv/sundials_errors_impl.h>

#define FIXED(N)                                                               \
  static void linear_##N(sunrealtype a, N_Vector x, sunrealtype b, N_Vector y, \
                         N_Vector z)                                           \
  {                                                                            \
    sunrealtype *xd = NV_DATA_S(x), *yd = NV_DATA_S(y);                        \
    if (b == 1.0 && z == y)                                                    \
    {                                                                          \
      if (a == 1.0)                                                            \
        for (int i = 0; i < N; ++i) yd[i] += xd[i];                            \
      else if (a == -1.0)                                                      \
        for (int i = 0; i < N; ++i) yd[i] -= xd[i];                            \
      else                                                                     \
        for (int i = 0; i < N; ++i) yd[i] += a * xd[i];                        \
      return;                                                                  \
    }                                                                          \
    if (a == 1.0 && z == x)                                                    \
    {                                                                          \
      if (b == 1.0)                                                            \
        for (int i = 0; i < N; ++i) xd[i] += yd[i];                            \
      else if (b == -1.0)                                                      \
        for (int i = 0; i < N; ++i) xd[i] -= yd[i];                            \
      else                                                                     \
        for (int i = 0; i < N; ++i) xd[i] += b * yd[i];                        \
      return;                                                                  \
    }                                                                          \
    N_VLinearSum_Serial(a, x, b, y, z);                                        \
  }                                                                            \
  static sunrealtype norm_##N(N_Vector x, N_Vector w)                          \
  {                                                                            \
    SUNFunctionBegin(x->sunctx);                                               \
    sunrealtype *xd = NV_DATA_S(x), *wd = NV_DATA_S(w), sum = 0.0;             \
    for (int i = 0; i < N; ++i)                                                \
    {                                                                          \
      sunrealtype product = xd[i] * wd[i];                                     \
      sum += product * product;                                                \
    }                                                                          \
    SUNCheckLastErrNoRet();                                                    \
    return sqrt(sum / N);                                                      \
  }

FIXED(1)
FIXED(2)
FIXED(3)
FIXED(4)
FIXED(5)
FIXED(6)
FIXED(7)
FIXED(8)
FIXED(9)
FIXED(10)
FIXED(11)
FIXED(12)
FIXED(13)
FIXED(14)
FIXED(15)
FIXED(16)

#define CASE(N)                       \
  case N:                             \
    v->ops->nvlinearsum = linear_##N; \
    v->ops->nvwrmsnorm  = norm_##N;   \
    break

N_Vector SBMLSim_N_VNew_Serial(sunindextype n, SUNContext context)
{
  N_Vector v = N_VNew_Serial(n, context);
  if (!v) return v;
  switch (n)
  {
    CASE(1);
    CASE(2);
    CASE(3);
    CASE(4);
    CASE(5);
    CASE(6);
    CASE(7);
    CASE(8);
    CASE(9);
    CASE(10);
    CASE(11);
    CASE(12);
    CASE(13);
    CASE(14);
    CASE(15);
    CASE(16);
  default: break;
  }
  return v;
}
