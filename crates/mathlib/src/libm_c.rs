//! The C of the functions of mathlib which are those of the crate libm, for the C target of a
//! native model (`sbmlsim-c`): `sin`, `cos`, `tan`, `asin`, `acos`, `atan`, `sinh`, `cosh`,
//! `tanh`, `log1p`, `expm1`, `erf` and `erfc`, and the `exp` and `log` of libm which `cosh`,
//! `sinh`, `erf`, `erfc` and the normal quantile of [`crate::f`] call (not those of [`crate::arm`]).
//!
//! The source is that of libm 0.2.16 (<https://github.com/rust-lang/compiler-builtins>, the
//! port of musl, which has it from FreeBSD msun, the fdlibm of Sun Microsystems), written back
//! into C operation for operation: the same constants, the same order of every floating point
//! operation, the same argument reduction (`rem_pio2`, `rem_pio2_large` with the 66 words of
//! `2/pi` that a double needs). Left out are only the statements which raise floating point
//! exceptions (`force_eval!`), which change no result. As [`crate::arm::c_source`], it is exact
//! only when the C compiler neither contracts nor reassociates (`-ffp-contract=off`, no fast
//! math) and computes in binary64, which the flags of the C target give; then the native
//! model computes the bits of `mathlib.wasm` wherever it calls them.
//!
//! Copyright (C) 1993 by Sun Microsystems, Inc. All rights reserved. Developed at SunPro, a
//! Sun Microsystems, Inc. business. Permission to use, copy, modify, and distribute this
//! software is freely granted, provided that this notice is preserved. The port of musl and of
//! the crate libm is under the MIT License (`LICENSE-libm` and `LICENSE-fdlibm` of the crate, also in `THIRD_PARTY.md`).

/// The functions, `$P` the prefix of their names, `$GUARD` the guard.
const TEMPLATE: &str = r#"#ifndef $GUARD
#define $GUARD
/*
 * The functions of the crate libm 0.2.16 (the port of musl, from FreeBSD msun), written back
 * into C operation for operation, so a native model computes the bits of mathlib.wasm.
 *
 * Copyright (C) 1993 by Sun Microsystems, Inc. All rights reserved.
 * Developed at SunPro, a Sun Microsystems, Inc. business.
 * Permission to use, copy, modify, and distribute this
 * software is freely granted, provided that this notice
 * is preserved.
 */
#include <math.h>
#include <stdint.h>
#include <string.h>
static inline uint64_t $Pl_bits(double d) { uint64_t i; memcpy(&i, &d, 8); return i; }
static inline double $Pl_double(uint64_t i) { double d; memcpy(&d, &i, 8); return d; }
static inline uint32_t $Pl_high(double x) { return (uint32_t)($Pl_bits(x) >> 32); }
static inline double $Pl_zero_low(double x) { return $Pl_double($Pl_bits(x) & 0xffffffff00000000ull); }
static double $Pl_scalbn(double x, int n) {
    double big = $Pl_double(0x7fe0000000000000ull); /* 0x1p1023 */
    double small = $Pl_double(0x0010000000000000ull) * $Pl_double(0x4340000000000000ull); /* 0x1p-1022 * 0x1p53 */
    if (n > 1023) {
        x *= big;
        n -= 1023;
        if (n > 1023) {
            x *= big;
            n -= 1023;
            if (n > 1023) n = 1023;
        }
    } else if (n < -1022) {
        x *= small;
        n += 1022 - 53;
        if (n < -1022) {
            x *= small;
            n += 1022 - 53;
            if (n < -1022) n = -1022;
        }
    }
    return x * $Pl_double((uint64_t)(0x3ff + n) << 52);
}
/* exp of libm (FreeBSD e_exp.c) */
static double $Plibm_exp(double x) {
    double x1p1023 = $Pl_double(0x7fe0000000000000ull);
    double hi, lo, c, xx, y;
    int k;
    uint32_t hx = $Pl_high(x);
    int sign = (int)(hx >> 31);
    hx &= 0x7fffffff;
    if (hx >= 0x4086232b) {
        if (x != x) return x;
        if (x > 709.782712893383973096) {
            x *= x1p1023;
            return x;
        }
        if (x < -708.39641853226410622) {
            if (x < -745.13321910194110842) return 0.;
        }
    }
    if (hx > 0x3fd62e42) {
        if (hx >= 0x3ff0a2b2) {
            k = (int)(1.44269504088896338700e+00 * x + (sign ? -0.5 : 0.5));
        } else {
            k = 1 - sign - sign;
        }
        hi = x - (double)k * 6.93147180369123816490e-01;
        lo = (double)k * 1.90821492927058770002e-10;
        x = hi - lo;
    } else if (hx > 0x3e300000) {
        k = 0;
        hi = x;
        lo = 0.;
    } else {
        return 1. + x;
    }
    xx = x * x;
    c = x - xx * (1.66666666666666019037e-01 + xx * (-2.77777777770155933842e-03
        + xx * (6.61375632143793436117e-05 + xx * (-1.65339022054652515390e-06
        + xx * 4.13813679705723846039e-08))));
    y = 1. + (x * c / (2. - c) - lo + hi);
    return k == 0 ? y : $Pl_scalbn(y, k);
}
/* log of libm (FreeBSD e_log.c) */
static double $Plibm_log(double x) {
    double x1p54 = $Pl_double(0x4350000000000000ull);
    uint64_t ui = $Pl_bits(x);
    uint32_t hx = (uint32_t)(ui >> 32);
    int k = 0;
    if (hx < 0x00100000 || (hx >> 31) != 0) {
        if ((ui << 1) == 0) return -1. / (x * x);
        if ((hx >> 31) != 0) return (x - x) / 0.0;
        k -= 54;
        x *= x1p54;
        ui = $Pl_bits(x);
        hx = (uint32_t)(ui >> 32);
    } else if (hx >= 0x7ff00000) {
        return x;
    } else if (hx == 0x3ff00000 && (ui << 32) == 0) {
        return 0.;
    }
    hx += 0x3ff00000 - 0x3fe6a09e;
    k += (int)(hx >> 20) - 0x3ff;
    hx = (hx & 0x000fffff) + 0x3fe6a09e;
    ui = ((uint64_t)hx << 32) | (ui & 0xffffffffull);
    x = $Pl_double(ui);
    double f = x - 1.0;
    double hfsq = 0.5 * f * f;
    double s = f / (2.0 + f);
    double z = s * s;
    double w = z * z;
    double t1 = w * (3.999999999940941908e-01 + w * (2.222219843214978396e-01 + w * 1.531383769920937332e-01));
    double t2 = z * (6.666666666666735130e-01 + w * (2.857142874366239149e-01
        + w * (1.818357216161805012e-01 + w * 1.479819860511658591e-01)));
    double r = t2 + t1;
    double dk = (double)k;
    return s * (hfsq + r) + dk * 1.90821492927058770002e-10 - hfsq + f + dk * 6.93147180369123816490e-01;
}
/* exp(x - k ln2) * 2^(k-1), k = 2043 (expo2, k_expo2) */
static double $Pl_expo2(double x) {
    double kln2 = $Pl_double(0x40962066151add8bull);
    double scale = $Pl_double((uint64_t)((uint32_t)(0x3ff + 2043 / 2) << 20) << 32);
    return $Plibm_exp(x - kln2) * scale * scale;
}
static double $Pexpm1(double x) {
    double hi, lo, c, t, y;
    int k;
    uint64_t ui = $Pl_bits(x);
    uint32_t hx = (uint32_t)((ui >> 32) & 0x7fffffff);
    int sign = (int)(ui >> 63);
    if (hx >= 0x4043687A) {
        if (x != x) return x;
        if (sign != 0) return -1.0;
        if (x > 7.09782712893383973096e+02) {
            x *= $Pl_double(0x7fe0000000000000ull);
            return x;
        }
    }
    if (hx > 0x3fd62e42) {
        if (hx < 0x3FF0A2B2) {
            if (sign == 0) {
                hi = x - 6.93147180369123816490e-01;
                lo = 1.90821492927058770002e-10;
                k = 1;
            } else {
                hi = x + 6.93147180369123816490e-01;
                lo = -1.90821492927058770002e-10;
                k = -1;
            }
        } else {
            k = (int)(1.44269504088896338700e+00 * x + (sign != 0 ? -0.5 : 0.5));
            t = (double)k;
            hi = x - t * 6.93147180369123816490e-01;
            lo = t * 1.90821492927058770002e-10;
        }
        x = hi - lo;
        c = (hi - x) - lo;
    } else if (hx < 0x3c900000) {
        return x;
    } else {
        c = 0.0;
        k = 0;
    }
    double hfx = 0.5 * x;
    double hxs = x * hfx;
    double r1 = 1.0 + hxs * (-3.33333333333331316428e-02 + hxs * (1.58730158725481460165e-03
        + hxs * (-7.93650757867487942473e-05 + hxs * (4.00821782732936239552e-06
        + hxs * -2.01099218183624371326e-07))));
    t = 3.0 - r1 * hfx;
    double e = hxs * ((r1 - t) / (6.0 - x * t));
    if (k == 0) return x - (x * e - hxs);
    e = x * (e - c) - c;
    e -= hxs;
    if (k == -1) return 0.5 * (x - e) - 0.5;
    if (k == 1) {
        if (x < -0.25) return -2.0 * (e - (x + 0.5));
        return 1.0 + 2.0 * (x - e);
    }
    double twopk = $Pl_double((uint64_t)(0x3ff + k) << 52);
    if (k < 0 || k > 56) {
        y = x - e + 1.0;
        if (k == 1024) {
            y = y * 2.0 * $Pl_double(0x7fe0000000000000ull);
        } else {
            y = y * twopk;
        }
        return y - 1.0;
    }
    double uf = $Pl_double((uint64_t)(0x3ff - k) << 52);
    if (k < 20) {
        y = (x - e + (1.0 - uf)) * twopk;
    } else {
        y = (x - (e + uf) + 1.0) * twopk;
    }
    return y;
}
static double $Plog1p(double x) {
    uint64_t ui = $Pl_bits(x);
    double f = 0., c = 0.;
    uint32_t hx = (uint32_t)(ui >> 32);
    uint32_t hu;
    int k = 1;
    if (hx < 0x3fda827a || (hx >> 31) > 0) {
        if (hx >= 0xbff00000) {
            if (x == -1.) return x / 0.0;
            return (x - x) / 0.0;
        }
        if ((uint32_t)(hx << 1) < (uint32_t)(0x3ca00000u << 1)) return x;
        if (hx <= 0xbfd2bec4) {
            k = 0;
            c = 0.;
            f = x;
        }
    } else if (hx >= 0x7ff00000) {
        return x;
    }
    if (k > 0) {
        ui = $Pl_bits(1. + x);
        hu = (uint32_t)(ui >> 32);
        hu += 0x3ff00000 - 0x3fe6a09e;
        k = (int)(hu >> 20) - 0x3ff;
        if (k < 54) {
            c = k >= 2 ? 1. - ($Pl_double(ui) - x) : x - ($Pl_double(ui) - 1.);
            c /= $Pl_double(ui);
        } else {
            c = 0.;
        }
        hu = (hu & 0x000fffff) + 0x3fe6a09e;
        ui = ((uint64_t)hu << 32) | (ui & 0xffffffffull);
        f = $Pl_double(ui) - 1.;
    }
    double hfsq = 0.5 * f * f;
    double s = f / (2.0 + f);
    double z = s * s;
    double w = z * z;
    double t1 = w * (3.999999999940941908e-01 + w * (2.222219843214978396e-01 + w * 1.531383769920937332e-01));
    double t2 = z * (6.666666666666735130e-01 + w * (2.857142874366239149e-01
        + w * (1.818357216161805012e-01 + w * 1.479819860511658591e-01)));
    double r = t2 + t1;
    double dk = (double)k;
    return s * (hfsq + r) + (dk * 1.90821492927058770002e-10 + c) - hfsq + f + dk * 6.93147180369123816490e-01;
}
static double $Psinh(double x) {
    uint64_t ui = $Pl_bits(x);
    double t, h = 0.5;
    if ((ui >> 63) != 0) h = -h;
    ui &= 0x7fffffffffffffffull;
    double absx = $Pl_double(ui);
    uint32_t w = (uint32_t)(ui >> 32);
    if (w < 0x40862e42) {
        t = $Pexpm1(absx);
        if (w < 0x3ff00000) {
            if (w < 0x3ff00000 - (26 << 20)) return x;
            return h * (2.0 * t - t * t / (t + 1.0));
        }
        return h * (t + t / (t + 1.0));
    }
    t = 2.0 * h * $Pl_expo2(absx);
    return t;
}
static double $Pcosh(double x) {
    uint64_t ix = $Pl_bits(x) & 0x7fffffffffffffffull;
    x = $Pl_double(ix);
    uint64_t w = ix >> 32;
    if (w < 0x3fe62e42) {
        if (w < 0x3ff00000 - (26 << 20)) return 1.;
        double t = $Pexpm1(x);
        return 1. + t * t / (2. * (1. + t));
    }
    if (w < 0x40862e42) {
        double t = $Plibm_exp(x);
        return 0.5 * (t + 1. / t);
    }
    return $Pl_expo2(x);
}
static double $Ptanh(double x) {
    uint64_t ui = $Pl_bits(x);
    double t;
    int sign = (ui >> 63) != 0;
    ui &= 0x7fffffffffffffffull;
    x = $Pl_double(ui);
    uint32_t w = (uint32_t)(ui >> 32);
    if (w > 0x3fe193ea) {
        if (w > 0x40340000) {
            t = 1.0 - 0.0 / x;
        } else {
            t = $Pexpm1(2.0 * x);
            t = 1.0 - 2.0 / (t + 2.0);
        }
    } else if (w > 0x3fd058ae) {
        t = $Pexpm1(2.0 * x);
        t = t / (t + 2.0);
    } else if (w >= 0x00100000) {
        t = $Pexpm1(-2.0 * x);
        t = -t / (t + 2.0);
    } else {
        t = x;
    }
    return sign ? -t : t;
}
/* the kernels of sin, cos and tan on [-pi/4, pi/4] */
static inline double $Pl_k_sin(double x, double y, int iy) {
    double z = x * x;
    double w = z * z;
    double r = 8.33333333332248946124e-03 + z * (-1.98412698298579493134e-04 + z * 2.75573137070700676789e-06)
        + z * w * (-2.50507602534068634195e-08 + z * 1.58969099521155010221e-10);
    double v = z * x;
    if (iy == 0) return x + v * (-1.66666666666666324348e-01 + z * r);
    return x - ((z * (0.5 * y - v * r) - y) - v * -1.66666666666666324348e-01);
}
static inline double $Pl_k_cos(double x, double y) {
    double z = x * x;
    double w = z * z;
    double r = z * (4.16666666666666019037e-02 + z * (-1.38888888888741095749e-03 + z * 2.48015872894767294178e-05))
        + w * w * (-2.75573143513906633035e-07 + z * (2.08757232129817482790e-09 + z * -1.13596475577881948265e-11));
    double hz = 0.5 * z;
    w = 1.0 - hz;
    return w + (((1.0 - w) - hz) + (z * r - x * y));
}
static const double $Pl_tan_t[13] = {
    3.33333333333334091986e-01, 1.33333333333201242699e-01, 5.39682539762260521377e-02,
    2.18694882948595424599e-02, 8.86323982359930005737e-03, 3.59207910759131235356e-03,
    1.45620945432529025516e-03, 5.88041240820264096874e-04, 2.46463134818469906812e-04,
    7.81794442939557092300e-05, 7.14072491382608190305e-05, -1.85586374855275456654e-05,
    2.59073051863633712884e-05,
};
static double $Pl_k_tan(double x, double y, int odd) {
    const double *T = $Pl_tan_t;
    uint32_t hx = $Pl_high(x);
    int big = (hx & 0x7fffffff) >= 0x3FE59428;
    if (big) {
        if ((hx >> 31) != 0) {
            x = -x;
            y = -y;
        }
        x = (7.85398163397448278999e-01 - x) + (3.06161699786838301793e-17 - y);
        y = 0.0;
    }
    double z = x * x;
    double w = z * z;
    double r = T[1] + w * (T[3] + w * (T[5] + w * (T[7] + w * (T[9] + w * T[11]))));
    double v = z * (T[2] + w * (T[4] + w * (T[6] + w * (T[8] + w * (T[10] + w * T[12])))));
    double s = z * x;
    r = y + z * (s * (r + v) + y) + s * T[0];
    w = x + r;
    if (big) {
        s = 1.0 - 2.0 * (double)odd;
        v = s - 2.0 * (x + (r - w * w / (w + s)));
        return (hx >> 31) != 0 ? -v : v;
    }
    if (odd == 0) return w;
    double w0 = $Pl_zero_low(w);
    v = r - (w0 - x);
    double a = -1.0 / w;
    double a0 = $Pl_zero_low(a);
    return a0 + a * (1.0 + a0 * w0 + a0 * v);
}
/* the words of 2/pi a double needs */
static const int32_t $Pl_ipio2[66] = {
    0xA2F983, 0x6E4E44, 0x1529FC, 0x2757D1, 0xF534DD, 0xC0DB62, 0x95993C, 0x439041, 0xFE5163,
    0xABDEBB, 0xC561B7, 0x246E3A, 0x424DD2, 0xE00649, 0x2EEA09, 0xD1921C, 0xFE1DEB, 0x1CB129,
    0xA73EE8, 0x8235F5, 0x2EBB44, 0x84E99C, 0x7026B4, 0x5F7E41, 0x3991D6, 0x398353, 0x39F49C,
    0x845F8B, 0xBDF928, 0x3B1FF8, 0x97FFDE, 0x05980F, 0xEF2F11, 0x8B5A0A, 0x6D1F6D, 0x367ECF,
    0x27CB09, 0xB74F46, 0x3F669E, 0x5FEA2D, 0x7527BA, 0xC7EBE5, 0xF17B3D, 0x0739F7, 0x8A5292,
    0xEA6BFB, 0x5FB11F, 0x8D5D08, 0x560330, 0x46FC7B, 0x6BABF0, 0xCFBC20, 0x9AF436, 0x1DA9E3,
    0x91615E, 0xE61B08, 0x659985, 0x5F14A0, 0x68408D, 0xFFD880, 0x4D7327, 0x310606, 0x1556CA,
    0x73A8C9, 0x60E27B, 0xC08C6B,
};
static const double $Pl_pio2[8] = {
    1.57079625129699707031e+00, 7.54978941586159635335e-08, 5.39030252995776476554e-15,
    3.28200341580791294123e-22, 1.27065575308067607349e-29, 1.22933308981111328932e-36,
    2.73370053816464559624e-44, 2.16741683877804819444e-51,
};
/* rem_pio2_large of precision 1 (jk = jp = 4): y[0] + y[1] = x mod pi/2, returns n & 7 */
static int $Pl_rem_pio2_large(const double *x, int nx, double *y, int e0) {
    double x1p24 = $Pl_double(0x4170000000000000ull);
    double x1p_24 = $Pl_double(0x3e70000000000000ull);
    const int jk = 4, jp = 4;
    double f[20], fq[20], q[20], fw, z;
    int32_t iq[20];
    int n, ih, i, j, k;
    for (i = 0; i < 20; i++) { f[i] = 0.; fq[i] = 0.; q[i] = 0.; iq[i] = 0; }
    int jx = nx - 1;
    int jv = (e0 - 3) / 24;
    if (jv < 0) jv = 0;
    int q0 = e0 - 24 * (jv + 1);
    j = jv - jx;
    int m = jx + jk;
    for (i = 0; i <= m; i++, j++) f[i] = j < 0 ? 0. : (double)$Pl_ipio2[j];
    for (i = 0; i <= jk; i++) {
        fw = 0.;
        for (j = 0; j <= jx; j++) fw += x[j] * f[jx + i - j];
        q[i] = fw;
    }
    int jz = jk;
    for (;;) {
        i = 0;
        z = q[jz];
        for (j = jz; j >= 1; j--) {
            fw = (double)(int32_t)(x1p_24 * z);
            iq[i] = (int32_t)(z - x1p24 * fw);
            z = q[j - 1] + fw;
            i++;
        }
        z = $Pl_scalbn(z, q0);
        z -= 8.0 * floor(z * 0.125);
        n = (int32_t)z;
        z -= (double)n;
        ih = 0;
        if (q0 > 0) {
            i = iq[jz - 1] >> (24 - q0);
            n += i;
            iq[jz - 1] -= i << (24 - q0);
            ih = iq[jz - 1] >> (23 - q0);
        } else if (q0 == 0) {
            ih = iq[jz - 1] >> 23;
        } else if (z >= 0.5) {
            ih = 2;
        }
        if (ih > 0) {
            n += 1;
            int carry = 0;
            for (i = 0; i < jz; i++) {
                j = iq[i];
                if (carry == 0) {
                    if (j != 0) {
                        carry = 1;
                        iq[i] = 0x1000000 - j;
                    }
                } else {
                    iq[i] = 0xffffff - j;
                }
            }
            if (q0 > 0) {
                switch (q0) {
                case 1: iq[jz - 1] &= 0x7fffff; break;
                case 2: iq[jz - 1] &= 0x3fffff; break;
                default: break;
                }
            }
            if (ih == 2) {
                z = 1. - z;
                if (carry != 0) z -= $Pl_scalbn(1., q0);
            }
        }
        if (z == 0.) {
            j = 0;
            for (i = jz - 1; i >= jk; i--) j |= iq[i];
            if (j == 0) {
                k = 1;
                while (iq[jk - k] == 0) k++;
                for (i = jz + 1; i <= jz + k; i++) {
                    f[jx + i] = (double)$Pl_ipio2[jv + i];
                    fw = 0.;
                    for (j = 0; j <= jx; j++) fw += x[j] * f[jx + i - j];
                    q[i] = fw;
                }
                jz += k;
                continue;
            }
        }
        break;
    }
    if (z == 0.) {
        jz -= 1;
        q0 -= 24;
        while (iq[jz] == 0) {
            jz -= 1;
            q0 -= 24;
        }
    } else {
        z = $Pl_scalbn(z, -q0);
        if (z >= x1p24) {
            fw = (double)(int32_t)(x1p_24 * z);
            iq[jz] = (int32_t)(z - x1p24 * fw);
            jz += 1;
            q0 += 24;
            iq[jz] = (int32_t)fw;
        } else {
            iq[jz] = (int32_t)z;
        }
    }
    fw = $Pl_scalbn(1., q0);
    for (i = jz; i >= 0; i--) {
        q[i] = fw * (double)iq[i];
        fw *= x1p_24;
    }
    for (i = jz; i >= 0; i--) {
        fw = 0.;
        for (k = 0; k <= jp && k <= jz - i; k++) fw += $Pl_pio2[k] * q[i + k];
        fq[jz - i] = fw;
    }
    fw = 0.;
    for (i = jz; i >= 0; i--) fw += fq[i];
    y[0] = ih == 0 ? fw : -fw;
    fw = fq[0] - fw;
    for (i = 1; i <= jz; i++) fw += fq[i];
    y[1] = ih == 0 ? fw : -fw;
    return n & 7;
}
static int $Pl_rem_pio2_medium(double x, uint32_t ix, double *y) {
    /* rint(x / (pi/2)), the shift 1.5 / DBL_EPSILON = 0x1.8p52 */
    double tmp = x * 6.36619772367581382433e-01 + 6755399441055744.0;
    double f_n = tmp - 6755399441055744.0;
    int n = (int32_t)f_n;
    double r = x - f_n * 1.57079632673412561417e+00;
    double w = f_n * 6.07710050650619224932e-11;
    double y0 = r - w;
    int ey = (int)($Pl_bits(y0) >> 52) & 0x7ff;
    int ex = (int)(ix >> 20);
    if (ex - ey > 16) {
        double t = r;
        w = f_n * 6.07710050630396597660e-11;
        r = t - w;
        w = f_n * 2.02226624879595063154e-21 - ((t - r) - w);
        y0 = r - w;
        ey = (int)($Pl_bits(y0) >> 52) & 0x7ff;
        if (ex - ey > 49) {
            t = r;
            w = f_n * 2.02226624871116645580e-21;
            r = t - w;
            w = f_n * 8.47842766036889956997e-32 - ((t - r) - w);
            y0 = r - w;
        }
    }
    y[0] = y0;
    y[1] = (r - y0) - w;
    return n;
}
/* y[0] + y[1] = x - n pi/2, returns n */
static int $Pl_rem_pio2(double x, double *y) {
    const double pio2_1 = 1.57079632673412561417e+00, pio2_1t = 6.07710050650619224932e-11;
    int sign = (int)($Pl_bits(x) >> 63);
    uint32_t ix = $Pl_high(x) & 0x7fffffff;
    double z;
    if (ix <= 0x400f6a7a) {
        if ((ix & 0xfffff) == 0x921fb) return $Pl_rem_pio2_medium(x, ix, y);
        if (ix <= 0x4002d97c) {
            if (sign == 0) {
                z = x - pio2_1;
                y[0] = z - pio2_1t;
                y[1] = (z - y[0]) - pio2_1t;
                return 1;
            }
            z = x + pio2_1;
            y[0] = z + pio2_1t;
            y[1] = (z - y[0]) + pio2_1t;
            return -1;
        }
        if (sign == 0) {
            z = x - 2.0 * pio2_1;
            y[0] = z - 2.0 * pio2_1t;
            y[1] = (z - y[0]) - 2.0 * pio2_1t;
            return 2;
        }
        z = x + 2.0 * pio2_1;
        y[0] = z + 2.0 * pio2_1t;
        y[1] = (z - y[0]) + 2.0 * pio2_1t;
        return -2;
    }
    if (ix <= 0x401c463b) {
        if (ix <= 0x4015fdbc) {
            if (ix == 0x4012d97c) return $Pl_rem_pio2_medium(x, ix, y);
            if (sign == 0) {
                z = x - 3.0 * pio2_1;
                y[0] = z - 3.0 * pio2_1t;
                y[1] = (z - y[0]) - 3.0 * pio2_1t;
                return 3;
            }
            z = x + 3.0 * pio2_1;
            y[0] = z + 3.0 * pio2_1t;
            y[1] = (z - y[0]) + 3.0 * pio2_1t;
            return -3;
        }
        if (ix == 0x401921fb) return $Pl_rem_pio2_medium(x, ix, y);
        if (sign == 0) {
            z = x - 4.0 * pio2_1;
            y[0] = z - 4.0 * pio2_1t;
            y[1] = (z - y[0]) - 4.0 * pio2_1t;
            return 4;
        }
        z = x + 4.0 * pio2_1;
        y[0] = z + 4.0 * pio2_1t;
        y[1] = (z - y[0]) + 4.0 * pio2_1t;
        return -4;
    }
    if (ix < 0x413921fb) return $Pl_rem_pio2_medium(x, ix, y);
    if (ix >= 0x7ff00000) {
        y[0] = x - x;
        y[1] = y[0];
        return 0;
    }
    double x1p24 = $Pl_double(0x4170000000000000ull);
    uint64_t ui = $Pl_bits(x);
    ui &= 0x000fffffffffffffull;
    ui |= (uint64_t)(0x3ff + 23) << 52;
    z = $Pl_double(ui);
    double tx[3], ty[2];
    for (int i = 0; i < 2; i++) {
        tx[i] = (double)(int32_t)z;
        z = (z - tx[i]) * x1p24;
    }
    tx[2] = z;
    int i = 2;
    while (i != 0 && tx[i] == 0.0) i--;
    int n = $Pl_rem_pio2_large(tx, i + 1, ty, (int)(ix >> 20) - (0x3ff + 23));
    if (sign != 0) {
        y[0] = -ty[0];
        y[1] = -ty[1];
        return -n;
    }
    y[0] = ty[0];
    y[1] = ty[1];
    return n;
}
static double $Psin(double x) {
    uint32_t ix = $Pl_high(x) & 0x7fffffff;
    if (ix <= 0x3fe921fb) {
        if (ix < 0x3e500000) return x;
        return $Pl_k_sin(x, 0.0, 0);
    }
    if (ix >= 0x7ff00000) return x - x;
    double y[2];
    int n = $Pl_rem_pio2(x, y);
    switch (n & 3) {
    case 0: return $Pl_k_sin(y[0], y[1], 1);
    case 1: return $Pl_k_cos(y[0], y[1]);
    case 2: return -$Pl_k_sin(y[0], y[1], 1);
    default: return -$Pl_k_cos(y[0], y[1]);
    }
}
static double $Pcos(double x) {
    uint32_t ix = $Pl_high(x) & 0x7fffffff;
    if (ix <= 0x3fe921fb) {
        if (ix < 0x3e46a09e) {
            if ((int32_t)x == 0) return 1.0;
        }
        return $Pl_k_cos(x, 0.0);
    }
    if (ix >= 0x7ff00000) return x - x;
    double y[2];
    int n = $Pl_rem_pio2(x, y);
    switch (n & 3) {
    case 0: return $Pl_k_cos(y[0], y[1]);
    case 1: return -$Pl_k_sin(y[0], y[1], 1);
    case 2: return -$Pl_k_cos(y[0], y[1]);
    default: return $Pl_k_sin(y[0], y[1], 1);
    }
}
static double $Ptan(double x) {
    uint32_t ix = $Pl_high(x) & 0x7fffffff;
    if (ix <= 0x3fe921fb) {
        if (ix < 0x3e400000) return x;
        return $Pl_k_tan(x, 0.0, 0);
    }
    if (ix >= 0x7ff00000) return x - x;
    double y[2];
    int n = $Pl_rem_pio2(x, y);
    return $Pl_k_tan(y[0], y[1], n & 1);
}
/* the rational function of asin and acos */
static inline double $Pl_asin_r(double z) {
    double p = z * (1.66666666666666657415e-01 + z * (-3.25565818622400915405e-01 + z * (2.01212532134862925881e-01
        + z * (-4.00555345006794114027e-02 + z * (7.91534994289814532176e-04 + z * 3.47933107596021167570e-05)))));
    double q = 1.0 + z * (-2.40339491173441421878e+00 + z * (2.02094576023350569471e+00
        + z * (-6.88283971605453293030e-01 + z * 7.70381505559019352791e-02)));
    return p / q;
}
static double $Pasin(double x) {
    const double pio2_hi = 1.57079632679489655800e+00, pio2_lo = 6.12323399573676603587e-17;
    uint32_t hx = $Pl_high(x);
    uint32_t ix = hx & 0x7fffffff;
    if (ix >= 0x3ff00000) {
        uint32_t lx = (uint32_t)$Pl_bits(x);
        if (((ix - 0x3ff00000) | lx) == 0) return x * pio2_hi + $Pl_double(0x3870000000000000ull);
        return 0.0 / (x - x);
    }
    if (ix < 0x3fe00000) {
        if (ix >= 0x00100000 && ix < 0x3e500000) return x;
        return x + x * $Pl_asin_r(x * x);
    }
    double z = (1.0 - fabs(x)) * 0.5;
    double s = sqrt(z);
    double r = $Pl_asin_r(z);
    if (ix >= 0x3fef3333) {
        x = pio2_hi - (2. * (s + s * r) - pio2_lo);
    } else {
        double f = $Pl_zero_low(s);
        double c = (z - f * f) / (s + f);
        x = 0.5 * pio2_hi - (2.0 * s * r - (pio2_lo - 2.0 * c) - (0.5 * pio2_hi - 2.0 * f));
    }
    return (hx >> 31) != 0 ? -x : x;
}
static double $Pacos(double x) {
    const double pio2_hi = 1.57079632679489655800e+00, pio2_lo = 6.12323399573676603587e-17;
    double x1p_120f = $Pl_double(0x3870000000000000ull);
    double z, w, s, c, df;
    uint32_t hx = $Pl_high(x);
    uint32_t ix = hx & 0x7fffffff;
    if (ix >= 0x3ff00000) {
        uint32_t lx = (uint32_t)$Pl_bits(x);
        if (((ix - 0x3ff00000) | lx) == 0) {
            if ((hx >> 31) != 0) return 2. * pio2_hi + x1p_120f;
            return 0.;
        }
        return 0. / (x - x);
    }
    if (ix < 0x3fe00000) {
        if (ix <= 0x3c600000) return pio2_hi + x1p_120f;
        return pio2_hi - (x - (pio2_lo - x * $Pl_asin_r(x * x)));
    }
    if ((hx >> 31) != 0) {
        z = (1.0 + x) * 0.5;
        s = sqrt(z);
        w = $Pl_asin_r(z) * s - pio2_lo;
        return 2. * (pio2_hi - (s + w));
    }
    z = (1.0 - x) * 0.5;
    s = sqrt(z);
    df = $Pl_zero_low(s);
    c = (z - df * df) / (s + df);
    w = $Pl_asin_r(z) * s + c;
    return 2. * (df + w);
}
static double $Patan(double x) {
    static const double atanhi[4] = {
        4.63647609000806093515e-01, 7.85398163397448278999e-01,
        9.82793723247329054082e-01, 1.57079632679489655800e+00,
    };
    static const double atanlo[4] = {
        2.26987774529616870924e-17, 3.06161699786838301793e-17,
        1.39033110312309984516e-17, 6.12323399573676603587e-17,
    };
    static const double at[11] = {
        3.33333333333329318027e-01, -1.99999999998764832476e-01, 1.42857142725034663711e-01,
        -1.11111104054623557880e-01, 9.09088713343650656196e-02, -7.69187620504482999495e-02,
        6.66107313738753120669e-02, -5.83357013379057348645e-02, 4.97687799461593236017e-02,
        -3.65315727442169155270e-02, 1.62858201153657823623e-02,
    };
    uint32_t ix = $Pl_high(x);
    uint32_t sign = ix >> 31;
    int id;
    ix &= 0x7fffffff;
    if (ix >= 0x44100000) {
        if (x != x) return x;
        /* as libm writes it: the double of the bits 0x03800000, which rounds away */
        double z = atanhi[3] + $Pl_double(0x03800000ull);
        return sign != 0 ? -z : z;
    }
    if (ix < 0x3fdc0000) {
        if (ix < 0x3e400000) return x;
        id = -1;
    } else {
        x = fabs(x);
        if (ix < 0x3ff30000) {
            if (ix < 0x3fe60000) {
                x = (2. * x - 1.) / (2. + x);
                id = 0;
            } else {
                x = (x - 1.) / (x + 1.);
                id = 1;
            }
        } else if (ix < 0x40038000) {
            x = (x - 1.5) / (1. + 1.5 * x);
            id = 2;
        } else {
            x = -1. / x;
            id = 3;
        }
    }
    double z = x * x;
    double w = z * z;
    double s1 = z * (at[0] + w * (at[2] + w * (at[4] + w * (at[6] + w * (at[8] + w * at[10])))));
    double s2 = w * (at[1] + w * (at[3] + w * (at[5] + w * (at[7] + w * at[9]))));
    if (id < 0) return x - x * (s1 + s2);
    z = atanhi[id] - (x * (s1 + s2) - atanlo[id] - x);
    return sign != 0 ? -z : z;
}
/* erf and erfc (FreeBSD s_erf.c) */
static double $Pl_erfc1(double x) {
    double s = fabs(x) - 1.0;
    double p = -2.36211856075265944077e-03 + s * (4.14856118683748331666e-01 + s * (-3.72207876035701323847e-01
        + s * (3.18346619901161753674e-01 + s * (-1.10894694282396677476e-01 + s * (3.54783043256182359371e-02
        + s * -2.16637559486879084300e-03)))));
    double q = 1.0 + s * (1.06420880400844228286e-01 + s * (5.40397917702171048937e-01 + s * (7.18286544141962662868e-02
        + s * (1.26171219808761642112e-01 + s * (1.36370839120290507362e-02 + s * 1.19844998467991074170e-02)))));
    return 1.0 - 8.45062911510467529297e-01 - p / q;
}
static double $Pl_erfc2(uint32_t ix, double x) {
    double s, r, big_s, z;
    if (ix < 0x3ff40000) return $Pl_erfc1(x);
    x = fabs(x);
    s = 1.0 / (x * x);
    if (ix < 0x4006db6d) {
        r = -9.86494403484714822705e-03 + s * (-6.93858572707181764372e-01 + s * (-1.05586262253232909814e+01
            + s * (-6.23753324503260060396e+01 + s * (-1.62396669462573470355e+02 + s * (-1.84605092906711035994e+02
            + s * (-8.12874355063065934246e+01 + s * -9.81432934416914548592e+00))))));
        big_s = 1.0 + s * (1.96512716674392571292e+01 + s * (1.37657754143519042600e+02 + s * (4.34565877475229228821e+02
            + s * (6.45387271733267880336e+02 + s * (4.29008140027567833386e+02 + s * (1.08635005541779435134e+02
            + s * (6.57024977031928170135e+00 + s * -6.04244152148580987438e-02)))))));
    } else {
        r = -9.86494292470009928597e-03 + s * (-7.99283237680523006574e-01 + s * (-1.77579549177547519889e+01
            + s * (-1.60636384855821916062e+02 + s * (-6.37566443368389627722e+02 + s * (-1.02509513161107724954e+03
            + s * -4.83519191608651397019e+02)))));
        big_s = 1.0 + s * (3.03380607434824582924e+01 + s * (3.25792512996573918826e+02 + s * (1.53672958608443695994e+03
            + s * (3.19985821950859553908e+03 + s * (2.55305040643316442583e+03 + s * (4.74528541206955367215e+02
            + s * -2.24409524465858183362e+01))))));
    }
    z = $Pl_zero_low(x);
    return $Plibm_exp(-z * z - 0.5625) * $Plibm_exp((z - x) * (z + x) + r / big_s) / x;
}
/* the polynomials of erf and erfc for |x| < 0.84375 */
static inline double $Pl_erf_y(double z) {
    double r = 1.28379167095512558561e-01 + z * (-3.25042107247001499370e-01 + z * (-2.84817495755985104766e-02
        + z * (-5.77027029648944159157e-03 + z * -2.37630166566501626084e-05)));
    double s = 1.0 + z * (3.97917223959155352819e-01 + z * (6.50222499887672944485e-02 + z * (5.08130628187576562776e-03
        + z * (1.32494738004321644526e-04 + z * -3.96022827877536812320e-06))));
    return r / s;
}
static double $Perf(double x) {
    double y;
    uint32_t ix = $Pl_high(x);
    int sign = (int)(ix >> 31);
    ix &= 0x7fffffff;
    if (ix >= 0x7ff00000) return 1.0 - 2.0 * (double)sign + 1.0 / x;
    if (ix < 0x3feb0000) {
        if (ix < 0x3e300000) return 0.125 * (8.0 * x + 1.02703333676410069053e+00 * x);
        y = $Pl_erf_y(x * x);
        return x + x * y;
    }
    if (ix < 0x40180000) {
        y = 1.0 - $Pl_erfc2(ix, x);
    } else {
        y = 1.0 - $Pl_double(0x0010000000000000ull);
    }
    return sign != 0 ? -y : y;
}
static double $Perfc(double x) {
    double y;
    uint32_t ix = $Pl_high(x);
    int sign = (int)(ix >> 31);
    ix &= 0x7fffffff;
    if (ix >= 0x7ff00000) return 2.0 * (double)sign + 1.0 / x;
    if (ix < 0x3feb0000) {
        if (ix < 0x3c700000) return 1.0 - x;
        y = $Pl_erf_y(x * x);
        if (sign != 0 || ix < 0x3fd00000) return 1.0 - (x + x * y);
        return 0.5 - (x - 0.5 + x * y);
    }
    if (ix < 0x403c0000) {
        if (sign != 0) return 2.0 - $Pl_erfc2(ix, x);
        return $Pl_erfc2(ix, x);
    }
    double tiny = $Pl_double(0x0010000000000000ull);
    return sign != 0 ? 2.0 - tiny : tiny * tiny;
}
#endif
"#;

/// The C of the functions of the module doc, their names prefixed by `prefix` (`sin` is
/// `{prefix}sin`, the `exp` and `log` of libm are `{prefix}libm_exp` and `{prefix}libm_log`;
/// the helpers are `{prefix}l_...`), guarded on `{PREFIX}LIBM`, so the source may be included
/// more than once. Every function is `static`: a model which calls none of them carries none of
/// their code.
pub fn c_source(prefix: &str) -> String {
    let guard = format!("{}LIBM", prefix.to_ascii_uppercase());
    TEMPLATE.replace("$GUARD", &guard).replace("$P", prefix)
}
