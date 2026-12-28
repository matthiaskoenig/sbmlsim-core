//! The C of `exp`, `log` and `pow` of [`super`], for the C target of a native model
//! (`sbmlsim-c`): the same operations in the same order on the same tables, so the native
//! model computes the bits of `mathlib.wasm` and of [`crate::f`] wherever it calls them, on a
//! processor with fused multiply adds as on one without.
//!
//! The source is that of ARM optimized-routines with `HAVE_FAST_FMA == 0` (`math/exp.c`,
//! `math/log.c`, `math/pow.c`), as the Rust port of [`super`] reads it, its tables and
//! coefficients printed from those of the port. It is exact only when the C compiler neither
//! contracts nor reassociates (`-ffp-contract=off`, no fast math) and computes in binary64
//! (SSE2 on x86-64, every 64-bit target), which the flags of the C target give.
//!
//! Copyright (c) 2018-2026, Arm Limited. SPDX-License-Identifier: MIT OR Apache-2.0 WITH
//! LLVM-exception (`LICENSE-optimized-routines` of the crate, also in `THIRD_PARTY.md`).

use std::fmt::Write as _;

use super::data::*;

/// The functions, `$P` the prefix of their names, `$(NAME)` a coefficient and `$TABLES` the
/// tables.
const TEMPLATE: &str = r#"#ifndef $GUARD
#define $GUARD
#include <stdint.h>
#include <string.h>
$TABLES
static inline double $Pasdouble(uint64_t i) { double d; memcpy(&d, &i, 8); return d; }
static inline uint64_t $Pasuint64(double d) { uint64_t i; memcpy(&i, &d, 8); return i; }
static inline uint32_t $Ptop12(double x) { return (uint32_t)($Pasuint64(x) >> 52); }
static double $Pspecialcase(double tmp, uint64_t sbits, uint64_t ki) {
    double scale, y;
    if ((ki & 0x80000000) == 0) {
        sbits -= 1009ull << 52;
        scale = $Pasdouble(sbits);
        y = scale + scale * tmp;
        return y * $(P1009);
    }
    sbits += 1022ull << 52;
    scale = $Pasdouble(sbits);
    y = scale + scale * tmp;
    if ((y < 0.0 ? -y : y) < 1.0) {
        double one = y < 0.0 ? -1.0 : 1.0;
        double lo = scale - y + scale * tmp;
        double hi = one + y;
        lo = one - hi + y + lo;
        y = (hi + lo) - one;
        if (y == 0.0) y = $Pasdouble(sbits & 0x8000000000000000ull);
    }
    return $(PM1022) * y;
}
static inline double $Pexp_inline(double x, double xtail, int tail, uint64_t sign_bias) {
    uint32_t abstop = $Ptop12(x) & 0x7ff;
    if (abstop - $(TOP12_P_54) >= $(TOP12_512) - $(TOP12_P_54)) {
        if (abstop - $(TOP12_P_54) >= 0x80000000u) {
            double one = 1.0 + x;
            return sign_bias ? -one : one;
        }
        if (abstop >= $(TOP12_1024)) {
            if ($Pasuint64(x) >> 63) return sign_bias ? -0.0 : 0.0;
            return sign_bias ? -INFINITY : INFINITY;
        }
        abstop = 0;
    }
    double z = $(EXP_INV_LN2_N) * x;
    double kd = z + $(EXP_SHIFT);
    uint64_t ki = $Pasuint64(kd);
    kd -= $(EXP_SHIFT);
    double r = x + kd * $(EXP_NEG_LN2_HI_N) + kd * $(EXP_NEG_LN2_LO_N);
    if (tail) r += xtail;
    uint64_t idx = 2 * (ki % 128);
    uint64_t top = (ki + sign_bias) << 45;
    double t = $Pasdouble($Pexp_tab[idx]);
    uint64_t sbits = $Pexp_tab[idx + 1] + top;
    double r2 = r * r;
    double tmp = t + r + r2 * ($(EXP_POLY0) + r * $(EXP_POLY1))
        + r2 * r2 * ($(EXP_POLY2) + r * $(EXP_POLY3));
    if (abstop == 0) return $Pspecialcase(tmp, sbits, ki);
    double scale = $Pasdouble(sbits);
    return scale + scale * tmp;
}
static inline double $Pexp(double x) {
    uint32_t abstop = $Ptop12(x) & 0x7ff;
    if (abstop >= $(TOP12_1024)) {
        if ($Pasuint64(x) == 0xfff0000000000000ull) return 0.0;
        if (abstop >= 0x7ff) return 1.0 + x;
        return ($Pasuint64(x) >> 63) ? 0.0 : INFINITY;
    }
    return $Pexp_inline(x, 0.0, 0, 0);
}
static inline double $Plog(double x) {
    uint64_t ix = $Pasuint64(x);
    uint32_t top = (uint32_t)(ix >> 48);
    if (ix - $(LOG_LO) < $(LOG_HI) - $(LOG_LO)) {
        if (ix == 0x3ff0000000000000ull) return 0.0;
        double r = x - 1.0;
        double r2 = r * r;
        double r3 = r * r2;
        double y = r3 * ($(LOG_POLY1_1) + r * $(LOG_POLY1_2) + r2 * $(LOG_POLY1_3)
            + r3 * ($(LOG_POLY1_4) + r * $(LOG_POLY1_5) + r2 * $(LOG_POLY1_6)
            + r3 * ($(LOG_POLY1_7) + r * $(LOG_POLY1_8) + r2 * $(LOG_POLY1_9)
            + r3 * $(LOG_POLY1_10))));
        double w = r * $(P27);
        double rhi = r + w - w;
        double rlo = r - rhi;
        w = rhi * rhi * $(LOG_POLY1_0);
        double hi = r + w;
        double lo = r - hi + w;
        lo += $(LOG_POLY1_0) * rlo * (rhi + r);
        y += lo;
        y += hi;
        return y;
    }
    if (top - 0x0010 >= 0x7ff0 - 0x0010) {
        if ((ix << 1) == 0) return -INFINITY;
        if (ix == 0x7ff0000000000000ull) return x;
        if ((top & 0x8000) || (top & 0x7ff0) == 0x7ff0) return (x - x) / (x - x);
        ix = $Pasuint64(x * $(P52));
        ix -= 52ull << 52;
    }
    uint64_t tmp = ix - 0x3fe6000000000000ull;
    int i = (int)((tmp >> 45) % 128);
    int64_t k = (int64_t)tmp >> 52;
    uint64_t iz = ix - (tmp & (0xfffull << 52));
    double invc = $Plog_tab[2 * i];
    double logc = $Plog_tab[2 * i + 1];
    double z = $Pasdouble(iz);
    double r = (z - $Plog_tab2[2 * i] - $Plog_tab2[2 * i + 1]) * invc;
    double kd = (double)k;
    double w = kd * $(LOG_LN2_HI) + logc;
    double hi = w + r;
    double lo = w - hi + r + kd * $(LOG_LN2_LO);
    double r2 = r * r;
    return lo + r2 * $(LOG_POLY0) + r * r2 * ($(LOG_POLY1) + r * $(LOG_POLY2)
        + r2 * ($(LOG_POLY3) + r * $(LOG_POLY4))) + hi;
}
static inline int $Pcheckint(uint64_t iy) {
    int e = (int)(iy >> 52 & 0x7ff);
    if (e < 0x3ff) return 0;
    if (e > 0x3ff + 52) return 2;
    if (iy & ((1ull << (0x3ff + 52 - e)) - 1)) return 0;
    if (iy & (1ull << (0x3ff + 52 - e))) return 1;
    return 2;
}
static inline int $Pzeroinfnan(uint64_t i) {
    return 2 * i - 1 >= 2 * 0x7ff0000000000000ull - 1;
}
static inline int $Pissignaling(double x) {
    uint64_t ix = $Pasuint64(x);
    return 2 * (ix ^ 0x0008000000000000ull) > 2 * 0x7ff8000000000000ull;
}
static inline double $Plog_inline(uint64_t ix, double *tail) {
    uint64_t tmp = ix - 0x3fe6955500000000ull;
    int i = (int)((tmp >> 45) % 128);
    int64_t k = (int64_t)tmp >> 52;
    uint64_t iz = ix - (tmp & (0xfffull << 52));
    double z = $Pasdouble(iz);
    double kd = (double)k;
    double invc = $Ppow_log_tab[3 * i];
    double logc = $Ppow_log_tab[3 * i + 1];
    double logctail = $Ppow_log_tab[3 * i + 2];
    double zhi = $Pasdouble((iz + (1ull << 31)) & (~0ull << 32));
    double zlo = z - zhi;
    double rhi = zhi * invc - 1.0;
    double rlo = zlo * invc;
    double r = rhi + rlo;
    double t1 = kd * $(POW_LN2_HI) + logc;
    double t2 = t1 + r;
    double lo1 = kd * $(POW_LN2_LO) + logctail;
    double lo2 = t1 - t2 + r;
    double ar = $(POW_POLY0) * r;
    double ar2 = r * ar;
    double ar3 = r * ar2;
    double arhi = $(POW_POLY0) * rhi;
    double arhi2 = rhi * arhi;
    double hi = t2 + arhi2;
    double lo3 = rlo * (ar + arhi);
    double lo4 = t2 - hi + arhi2;
    double p = ar3 * ($(POW_POLY1) + r * $(POW_POLY2) + ar2 * ($(POW_POLY3) + r * $(POW_POLY4)
        + ar2 * ($(POW_POLY5) + r * $(POW_POLY6))));
    double lo = lo1 + lo2 + lo3 + lo4 + p;
    double y = hi + lo;
    *tail = hi - y + lo;
    return y;
}
static inline double $Ppow(double x, double y) {
    uint64_t sign_bias = 0;
    uint64_t ix = $Pasuint64(x);
    uint64_t iy = $Pasuint64(y);
    uint32_t topx = $Ptop12(x);
    uint32_t topy = $Ptop12(y);
    if (topx - 0x001 >= 0x7ff - 0x001 || (topy & 0x7ff) - 0x3be >= 0x43e - 0x3be) {
        if ($Pzeroinfnan(iy)) {
            if (2 * iy == 0) return $Pissignaling(x) ? x + y : 1.0;
            if (ix == 0x3ff0000000000000ull) return $Pissignaling(y) ? x + y : 1.0;
            if (2 * ix > 2 * 0x7ff0000000000000ull || 2 * iy > 2 * 0x7ff0000000000000ull)
                return x + y;
            if (2 * ix == 2 * 0x3ff0000000000000ull) return 1.0;
            if ((2 * ix < 2 * 0x3ff0000000000000ull) == !(iy >> 63)) return 0.0;
            return y * y;
        }
        if ($Pzeroinfnan(ix)) {
            double x2 = x * x;
            if ((ix >> 63) && $Pcheckint(iy) == 1) x2 = -x2;
            return (iy >> 63) ? 1.0 / x2 : x2;
        }
        if (ix >> 63) {
            int yint = $Pcheckint(iy);
            if (yint == 0) return (x - x) / (x - x);
            if (yint == 1) sign_bias = $(SIGN_BIAS);
            ix &= 0x7fffffffffffffffull;
            topx &= 0x7ff;
        }
        if ((topy & 0x7ff) - 0x3be >= 0x43e - 0x3be) {
            if (ix == 0x3ff0000000000000ull) return 1.0;
            if ((topy & 0x7ff) < 0x3be) return ix > 0x3ff0000000000000ull ? 1.0 + y : 1.0 - y;
            return (ix > 0x3ff0000000000000ull) == (topy < 0x800) ? INFINITY : 0.0;
        }
        if (topx == 0) {
            ix = $Pasuint64(x * $(P52));
            ix &= 0x7fffffffffffffffull;
            ix -= 52ull << 52;
        }
    }
    double lo;
    double hi = $Plog_inline(ix, &lo);
    double yhi = $Pasdouble(iy & (~0ull << 27));
    double ylo = y - yhi;
    double lhi = $Pasdouble($Pasuint64(hi) & (~0ull << 27));
    double llo = hi - lhi + lo;
    double ehi = yhi * lhi;
    double elo = ylo * lhi + y * llo;
    return $Pexp_inline(ehi, elo, 1, sign_bias);
}
#endif
"#;

/// A double as a C literal of the same bits (the shortest decimal which parses to them; the
/// tables and coefficients are finite).
fn literal(x: f64) -> String {
    debug_assert!(x.is_finite());
    if x.is_sign_negative() {
        format!("({x:e})")
    } else {
        format!("{x:e}")
    }
}

/// The C of `exp`, `log` and `pow` of mathlib: the static functions `<prefix>exp(double)`,
/// `<prefix>log(double)` and `<prefix>pow(double, double)` (and helpers of the same prefix),
/// guarded by a macro of the prefix, so the C of several models may be one translation unit.
/// The source needs `INFINITY` of `<math.h>` and includes `<stdint.h>` and `<string.h>`.
pub fn c_source(prefix: &str) -> String {
    let mut tables = String::new();
    let mut table = |name: &str, ty: &str, values: Vec<String>| {
        let _ = write!(
            tables,
            "static const {ty} {prefix}{name}[{}] = {{",
            values.len()
        );
        for (k, v) in values.iter().enumerate() {
            tables.push_str(if k % 4 == 0 { "\n    " } else { " " });
            tables.push_str(v);
            tables.push(',');
        }
        tables.push_str("\n};\n");
    };
    table(
        "exp_tab",
        "uint64_t",
        EXP_TAB.iter().map(|b| format!("0x{b:016x}ull")).collect(),
    );
    table(
        "log_tab",
        "double",
        LOG_TAB
            .iter()
            .flat_map(|(a, b)| [literal(*a), literal(*b)])
            .collect(),
    );
    table(
        "log_tab2",
        "double",
        LOG_TAB2
            .iter()
            .flat_map(|(a, b)| [literal(*a), literal(*b)])
            .collect(),
    );
    table(
        "pow_log_tab",
        "double",
        POW_LOG_TAB
            .iter()
            .flat_map(|(a, b, c)| [literal(*a), literal(*b), literal(*c)])
            .collect(),
    );
    let mut values: Vec<(String, String)> = vec![
        ("P1009".into(), literal(super::P1009)),
        ("PM1022".into(), literal(super::PM1022)),
        ("P52".into(), literal(super::P52)),
        ("P27".into(), literal(134217728.0)),
        ("TOP12_P_54".into(), format!("{}u", super::TOP12_P_54)),
        ("TOP12_512".into(), format!("{}u", super::TOP12_512)),
        ("TOP12_1024".into(), format!("{}u", super::TOP12_1024)),
        ("SIGN_BIAS".into(), format!("{}ull", super::SIGN_BIAS)),
        ("EXP_INV_LN2_N".into(), literal(EXP_INV_LN2_N)),
        ("EXP_NEG_LN2_HI_N".into(), literal(EXP_NEG_LN2_HI_N)),
        ("EXP_NEG_LN2_LO_N".into(), literal(EXP_NEG_LN2_LO_N)),
        ("EXP_SHIFT".into(), literal(EXP_SHIFT)),
        (
            "LOG_LO".into(),
            format!("0x{:016x}ull", (1.0f64 - 0.0625).to_bits()),
        ),
        (
            "LOG_HI".into(),
            format!("0x{:016x}ull", (1.0f64 + 0.064697265625).to_bits()),
        ),
        ("LOG_LN2_HI".into(), literal(LOG_LN2_HI)),
        ("LOG_LN2_LO".into(), literal(LOG_LN2_LO)),
        ("POW_LN2_HI".into(), literal(POW_LN2_HI)),
        ("POW_LN2_LO".into(), literal(POW_LN2_LO)),
    ];
    let mut coefficients = |name: &str, c: &[f64]| {
        for (k, v) in c.iter().enumerate() {
            values.push((format!("{name}{k}"), literal(*v)));
        }
    };
    coefficients("EXP_POLY", &EXP_POLY);
    coefficients("LOG_POLY", &LOG_POLY);
    coefficients("POW_POLY", &POW_POLY);
    for (k, v) in LOG_POLY1.iter().enumerate() {
        values.push((format!("LOG_POLY1_{k}"), literal(*v)));
    }
    let guard = format!("{}MATHLIB", prefix.to_ascii_uppercase());
    let mut out = TEMPLATE
        .replace("$GUARD", &guard)
        .replace("$TABLES", &tables)
        .replace("$P", prefix);
    // the longest names first, so no name replaces the start of a longer one
    values.sort_by_key(|(name, _)| std::cmp::Reverse(name.len()));
    for (name, value) in values {
        out = out.replace(&format!("$({name})"), &value);
    }
    debug_assert!(
        !out.contains("$("),
        "a coefficient of the C of mathlib is not set"
    );
    out
}
