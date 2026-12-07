//! Deterministic math: `libm` wrappers.
//!
//! `+`, `-`, `*`, `/` and `sqrt` on `f32`/`f64` are IEEE-754 operations, and
//! Rust neither fuses multiply-add nor enables fast-math, so they agree on
//! `x86_64` and `aarch64`. The transcendental functions are different:
//! `f64::sin` and friends may call the platform's C library, whose results
//! differ between operating systems and CPUs.
//!
//! Sim code must therefore call the wrappers in this module instead of the
//! inherent methods (docs/architecture.md 6.2). `libm` is pure Rust, so its
//! results are identical on every platform; the tests pin bit patterns to
//! keep it that way.
//!
//! Functions whose name ends in `f` take and return `f32`.

/// Generates an `f64` wrapper and its `f32` sibling.
macro_rules! unary {
    ($($(#[$doc:meta])* $name:ident, $name_f32:ident => $f64_fn:path, $f32_fn:path;)*) => {
        $(
            $(#[$doc])*
            #[must_use]
            pub fn $name(x: f64) -> f64 {
                $f64_fn(x)
            }

            $(#[$doc])*
            #[must_use]
            pub fn $name_f32(x: f32) -> f32 {
                $f32_fn(x)
            }
        )*
    };
}

unary! {
    /// Sine of `x`, in radians.
    sin, sinf => libm::sin, libm::sinf;
    /// Cosine of `x`, in radians.
    cos, cosf => libm::cos, libm::cosf;
    /// Tangent of `x`, in radians.
    tan, tanf => libm::tan, libm::tanf;
    /// Arcsine of `x`, in radians.
    asin, asinf => libm::asin, libm::asinf;
    /// Arccosine of `x`, in radians.
    acos, acosf => libm::acos, libm::acosf;
    /// Arctangent of `x`, in radians.
    atan, atanf => libm::atan, libm::atanf;
    /// `e` raised to the power `x`.
    exp, expf => libm::exp, libm::expf;
    /// Natural logarithm of `x`.
    ln, lnf => libm::log, libm::logf;
    /// Base-2 logarithm of `x`.
    log2, log2f => libm::log2, libm::log2f;
    /// Base-10 logarithm of `x`.
    log10, log10f => libm::log10, libm::log10f;
    /// Hyperbolic sine of `x`.
    sinh, sinhf => libm::sinh, libm::sinhf;
    /// Hyperbolic cosine of `x`.
    cosh, coshf => libm::cosh, libm::coshf;
    /// Hyperbolic tangent of `x`.
    tanh, tanhf => libm::tanh, libm::tanhf;
}

/// Arctangent of `y / x`, using the signs of both arguments to choose the
/// quadrant.
#[must_use]
pub fn atan2(y: f64, x: f64) -> f64 {
    libm::atan2(y, x)
}

/// `f32` variant of [`atan2`].
#[must_use]
pub fn atan2f(y: f32, x: f32) -> f32 {
    libm::atan2f(y, x)
}

/// `x` raised to the power `y`.
#[must_use]
pub fn pow(x: f64, y: f64) -> f64 {
    libm::pow(x, y)
}

/// `f32` variant of [`pow`].
#[must_use]
pub fn powf(x: f32, y: f32) -> f32 {
    libm::powf(x, y)
}

/// Length of the hypotenuse of a right triangle with legs `x` and `y`,
/// computed without overflowing.
#[must_use]
pub fn hypot(x: f64, y: f64) -> f64 {
    libm::hypot(x, y)
}

/// `f32` variant of [`hypot`].
#[must_use]
pub fn hypotf(x: f32, y: f32) -> f32 {
    libm::hypotf(x, y)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_identities_hold() {
        assert_eq!(sin(0.0), 0.0);
        assert_eq!(cos(0.0), 1.0);
        assert_eq!(tan(0.0), 0.0);
        assert_eq!(exp(0.0), 1.0);
        assert_eq!(ln(1.0), 0.0);
        assert_eq!(log2(1.0), 0.0);
        assert_eq!(log10(1.0), 0.0);
        assert_eq!(pow(2.0, 10.0), 1024.0);
        assert_eq!(atan2(0.0, 1.0), 0.0);
        assert_eq!(hypot(3.0, 4.0), 5.0);
    }

    #[test]
    fn f32_variants_hold_the_same_identities() {
        assert_eq!(sinf(0.0), 0.0);
        assert_eq!(cosf(0.0), 1.0);
        assert_eq!(expf(0.0), 1.0);
        assert_eq!(lnf(1.0), 0.0);
        assert_eq!(powf(2.0, 10.0), 1024.0);
        assert_eq!(atan2f(0.0, 1.0), 0.0);
        assert_eq!(hypotf(3.0, 4.0), 5.0);
    }

    #[test]
    fn wrappers_agree_with_the_standard_library() {
        // The platform libm is allowed to differ from the pure-Rust one in
        // the last bits, so this checks agreement, not equality.
        let inputs = [0.1, 0.5, 1.0, 1.5, 2.0, std::f64::consts::PI, 10.0];
        for x in inputs {
            assert!((sin(x) - x.sin()).abs() < 1e-12, "sin({x})");
            assert!((cos(x) - x.cos()).abs() < 1e-12, "cos({x})");
            assert!((exp(x) - x.exp()).abs() < 1e-9, "exp({x})");
            assert!((ln(x) - x.ln()).abs() < 1e-12, "ln({x})");
            assert!(
                (atan2(x, 2.0) - x.atan2(2.0)).abs() < 1e-12,
                "atan2({x}, 2)"
            );
            assert!((pow(x, 1.5) - x.powf(1.5)).abs() < 1e-9, "pow({x}, 1.5)");
            assert!(
                (hypot(x, 2.0) - x.hypot(2.0)).abs() < 1e-12,
                "hypot({x}, 2)"
            );
        }
    }

    #[test]
    fn bit_patterns_are_pinned() {
        // Outputs of libm 0.2.16. Because libm is pure Rust, these must be
        // identical on every platform: a change here means either a libm
        // upgrade altered results, or a platform diverged. Either way the
        // deterministic sim needs to know, and CI runs this on macOS,
        // Windows and Linux.
        assert_eq!(sin(1.0).to_bits(), 0x3fea_ed54_8f09_0cee);
        assert_eq!(cos(1.0).to_bits(), 0x3fe1_4a28_0fb5_068c);
        assert_eq!(tan(1.0).to_bits(), 0x3ff8_eb24_5cbe_e3a6);
        assert_eq!(exp(1.0).to_bits(), 0x4005_bf0a_8b14_576a);
        assert_eq!(ln(2.0).to_bits(), 0x3fe6_2e42_fefa_39ef);
        assert_eq!(log2(8.0).to_bits(), 0x4008_0000_0000_0000);
        assert_eq!(log10(1000.0).to_bits(), 0x4008_0000_0000_0000);
        assert_eq!(atan2(1.0, 2.0).to_bits(), 0x3fdd_ac67_0561_bb4f);
        assert_eq!(pow(2.0, 0.5).to_bits(), 0x3ff6_a09e_667f_3bcd);
        assert_eq!(hypot(3.0, 4.0).to_bits(), 0x4014_0000_0000_0000);
        assert_eq!(sinf(1.0).to_bits(), 0x3f57_6aa4);
        assert_eq!(expf(1.0).to_bits(), 0x402d_f854);
        assert_eq!(atan2f(1.0, 2.0).to_bits(), 0x3eed_6338);
    }
}
