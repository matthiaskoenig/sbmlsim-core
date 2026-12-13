//! The one implementation of every math function of a model.
//!
//! Every `model.wasm` imports these functions under the module name `math`, so a result is bitwise identical on every wasm host. The functions are `exp`, `log` and `pow` of ARM optimized-routines (the ones of glibc and musl, ported without fused multiply add in [`arm`]) and the others of the `libm` crate, never the builtin math of a host or of the compiler (no fast math); the compiler folds constants with the same Rust functions ([`f`]), so native and wasm results are the same bits. The C target of a native model takes every one of them as C of the same operations and tables (`exp`, `log` and `pow` from [`arm::c_source`], the functions of libm from [`libm_c::c_source`]; the solvers take the `pow` of the first), so a native model gives the bits of wasm on every processor. The crate does no file system or OS access and `mathlib.wasm` imports nothing.

pub mod arm;
pub mod libm_c;
mod normal;

/// The math functions as plain Rust functions, for native use.
pub mod f {
    /// `e^x`.
    pub fn math_exp(x: f64) -> f64 {
        crate::arm::exp(x)
    }
    /// Natural logarithm.
    pub fn math_log(x: f64) -> f64 {
        crate::arm::log(x)
    }
    /// Base 10 logarithm.
    pub fn math_log10(x: f64) -> f64 {
        libm::log10(x)
    }
    /// `x^y`.
    pub fn math_pow(x: f64, y: f64) -> f64 {
        crate::arm::pow(x, y)
    }
    /// Square root.
    pub fn math_sqrt(x: f64) -> f64 {
        libm::sqrt(x)
    }
    /// Sine.
    pub fn math_sin(x: f64) -> f64 {
        libm::sin(x)
    }
    /// Cosine.
    pub fn math_cos(x: f64) -> f64 {
        libm::cos(x)
    }
    /// Tangent.
    pub fn math_tan(x: f64) -> f64 {
        libm::tan(x)
    }
    /// Arc sine.
    pub fn math_asin(x: f64) -> f64 {
        libm::asin(x)
    }
    /// Arc cosine.
    pub fn math_acos(x: f64) -> f64 {
        libm::acos(x)
    }
    /// Arc tangent.
    pub fn math_atan(x: f64) -> f64 {
        libm::atan(x)
    }
    /// Hyperbolic sine.
    pub fn math_sinh(x: f64) -> f64 {
        libm::sinh(x)
    }
    /// Hyperbolic cosine.
    pub fn math_cosh(x: f64) -> f64 {
        libm::cosh(x)
    }
    /// Hyperbolic tangent.
    pub fn math_tanh(x: f64) -> f64 {
        libm::tanh(x)
    }
    /// Inverse hyperbolic sine.
    pub fn math_asinh(x: f64) -> f64 {
        libm::asinh(x)
    }
    /// Inverse hyperbolic cosine.
    pub fn math_acosh(x: f64) -> f64 {
        libm::acosh(x)
    }
    /// Inverse hyperbolic tangent.
    pub fn math_atanh(x: f64) -> f64 {
        libm::atanh(x)
    }
    /// Largest integer not above `x`.
    pub fn math_floor(x: f64) -> f64 {
        libm::floor(x)
    }
    /// Smallest integer not below `x`.
    pub fn math_ceil(x: f64) -> f64 {
        libm::ceil(x)
    }
    /// Remainder of `x / y` with the sign of `x` (C `fmod`, Rust `%`).
    pub fn math_fmod(x: f64, y: f64) -> f64 {
        libm::fmod(x, y)
    }
    /// `ln(1 + x)`, exact for a small `x`.
    pub fn math_log1p(x: f64) -> f64 {
        libm::log1p(x)
    }
    /// `e^x - 1`, exact for a small `x`.
    pub fn math_expm1(x: f64) -> f64 {
        libm::expm1(x)
    }
    /// The distribution function of the standard normal distribution, `erf` around zero and
    /// `erfc` in the tails (the scheme of `ndtr` of scipy), so a tail keeps its relative
    /// precision.
    pub fn math_normal_cdf(x: f64) -> f64 {
        crate::normal::cdf(x)
    }
    /// The quantile of the standard normal distribution, the algorithm AS 241 of Wichura: minus
    /// and plus infinity at zero and one, not a number outside of `[0, 1]`.
    pub fn math_normal_ppf(p: f64) -> f64 {
        if p == 0.0 {
            f64::NEG_INFINITY
        } else if p == 1.0 {
            f64::INFINITY
        } else {
            crate::normal::quantile(p)
        }
    }
    /// `x!` as libroadrunner computes it (`rr_factoriald`): `1` for `x <= 0`, else `x * factorial(x - 1)`.
    ///
    /// The recursion is evaluated innermost first, so the order of the multiplications, and with it every bit, is the one of roadrunner; a non-integer `x` is a product over `x, x - 1, ...` while the term is positive, e.g. `2.5! = 2.5 * 1.5 * 0.5`. Guards where the recursion of roadrunner does not end: `x >= 171` is infinity (the product overflows, and for `x >= 2^53` the recursion would never end since `x - 1 == x`), and infinity gives `1` as roadrunner answers it. NaN gives NaN (roadrunner crashes).
    pub fn math_factorial(x: f64) -> f64 {
        if x.is_nan() {
            return f64::NAN;
        }
        if x <= 0.0 || x == f64::INFINITY {
            return 1.0;
        }
        if x >= 171.0 {
            return f64::INFINITY;
        }
        let mut terms = [0.0f64; 172];
        let mut n = 0;
        let mut a = x;
        while a > 0.0 {
            terms[n] = a;
            n += 1;
            a -= 1.0;
        }
        let mut r = 1.0;
        for t in terms[..n].iter().rev() {
            r *= t;
        }
        r
    }
}

macro_rules! exports {
    ($($name:ident($($arg:ident),+);)+) => {
        $(
            #[unsafe(no_mangle)]
            pub extern "C" fn $name($($arg: f64),+) -> f64 {
                f::$name($($arg),+)
            }
        )+
    };
}

exports! {
    math_exp(x); math_log(x); math_log10(x); math_pow(x, y); math_sqrt(x);
    math_sin(x); math_cos(x); math_tan(x); math_asin(x); math_acos(x); math_atan(x);
    math_sinh(x); math_cosh(x); math_tanh(x); math_asinh(x); math_acosh(x); math_atanh(x);
    math_floor(x); math_ceil(x); math_factorial(x); math_fmod(x, y);
    math_normal_ppf(x); math_normal_cdf(x); math_log1p(x); math_expm1(x);
}
