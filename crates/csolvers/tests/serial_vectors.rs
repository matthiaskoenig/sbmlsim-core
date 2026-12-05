//! Fixed-size vector operations must retain the serial arithmetic and aliasing rules.

use std::ptr;

use sbmlsim_csolvers::ffi::*;

unsafe extern "C" {
    fn N_VLinearSum(a: f64, x: N_Vector, b: f64, y: N_Vector, z: N_Vector);
}

struct Context(SUNContext);

impl Context {
    fn new() -> Self {
        let mut context = ptr::null_mut();
        // SAFETY: context is an output pointer for an owned context without MPI.
        assert_eq!(unsafe { SUNContext_Create(SUN_COMM_NULL, &mut context) }, 0);
        Self(context)
    }
}

impl Drop for Context {
    fn drop(&mut self) {
        // SAFETY: vectors borrow this context and are destroyed before it.
        unsafe { SUNContext_Free(&mut self.0) };
    }
}

struct Vector<'a> {
    pointer: N_Vector,
    length: usize,
    array: Option<*mut N_Vector>,
    context: &'a Context,
}

impl<'a> Vector<'a> {
    fn new(context: &'a Context, length: usize, fixed: bool) -> Self {
        // SAFETY: the live context owns the vector, whose positive length fits int32.
        let pointer = unsafe {
            if fixed {
                SBMLSim_N_VNew_Serial(length as sunindextype, context.0)
            } else {
                N_VNew_Serial(length as sunindextype, context.0)
            }
        };
        assert!(!pointer.is_null());
        Self {
            pointer,
            length,
            array: None,
            context,
        }
    }

    fn clone_empty(&self) -> Self {
        // SAFETY: the source is live; SUNDIALS creates one independently owned vector.
        let array = unsafe { N_VCloneVectorArray(1, self.pointer) };
        assert!(!array.is_null());
        Self {
            // SAFETY: the array has the one requested element.
            pointer: unsafe { *array },
            length: self.length,
            array: Some(array),
            context: self.context,
        }
    }

    fn fill(&mut self, values: &[f64]) {
        assert_eq!(values.len(), self.length);
        // SAFETY: this vector owns length doubles; no other slice is retained.
        unsafe { std::slice::from_raw_parts_mut(N_VGetArrayPointer(self.pointer), self.length) }
            .copy_from_slice(values);
    }

    fn values(&self) -> &[f64] {
        // SAFETY: this borrow cannot outlive the vector and no operation runs concurrently.
        unsafe { std::slice::from_raw_parts(N_VGetArrayPointer(self.pointer), self.length) }
    }
}

impl Drop for Vector<'_> {
    fn drop(&mut self) {
        // SAFETY: exactly one of the individual vector and cloned array is owned here.
        unsafe {
            if let Some(array) = self.array {
                N_VDestroyVectorArray(array, 1);
            } else {
                N_VDestroy(self.pointer);
            }
        }
    }
}

fn same(actual: f64, expected: f64) {
    if expected.is_nan() {
        assert!(actual.is_nan());
    } else {
        assert_eq!(
            actual.to_bits(),
            expected.to_bits(),
            "{actual} vs {expected}"
        );
    }
}

#[test]
fn fixed_sums_preserve_in_place_and_out_of_place_arithmetic() {
    let context = Context::new();
    let inputs = [
        -0.0,
        0.0,
        1.25,
        -2.5,
        1e-160,
        -1e150,
        f64::INFINITY,
        f64::NAN,
    ];
    let coefficients = [-1.0, 0.0, -0.0, 1.0, 2.25, -0.125];
    for n in 1..=20 {
        for &a in &coefficients {
            for &b in &coefficients {
                for alias in 0..5 {
                    let mut results = Vec::new();
                    for fixed in [false, true] {
                        let mut x = Vector::new(&context, n, fixed);
                        let mut y = x.clone_empty();
                        let z = x.clone_empty();
                        x.fill(&(0..n).map(|i| inputs[i % inputs.len()]).collect::<Vec<_>>());
                        y.fill(
                            &(0..n)
                                .map(|i| inputs[(i + 3) % inputs.len()])
                                .collect::<Vec<_>>(),
                        );
                        let xp = x.pointer;
                        let yp = if alias >= 3 { xp } else { y.pointer };
                        let output = match alias {
                            1 | 4 => &x,
                            2 => &y,
                            _ => &z,
                        };
                        // SAFETY: all vectors have the same size, with supported exact aliasing.
                        unsafe { N_VLinearSum(a, xp, b, yp, output.pointer) };
                        results.push(output.values().to_vec());
                    }
                    for (&actual, &expected) in results[1].iter().zip(&results[0]) {
                        same(actual, expected);
                    }
                }
            }
        }
    }
}

#[test]
fn fixed_norms_and_clones_preserve_serial_reduction_order() {
    let context = Context::new();
    for n in 1..=40 {
        for offset in 0..8 {
            let mut norms = Vec::new();
            for fixed in [false, true] {
                let mut x = Vector::new(&context, n, fixed).clone_empty();
                let mut w = x.clone_empty();
                x.fill(
                    &(0..n)
                        .map(|i| ((i + offset) as f64 - 17.0) / 19.0)
                        .collect::<Vec<_>>(),
                );
                w.fill(
                    &(0..n)
                        .map(|i| 10.0_f64.powi((i % 7) as i32 - 3))
                        .collect::<Vec<_>>(),
                );
                // SAFETY: the two live serial vectors have the same length and no mutation races.
                norms.push(unsafe { N_VWrmsNorm(x.pointer, w.pointer) });
            }
            same(norms[1], norms[0]);
        }
    }
}

#[test]
fn fixed_norms_preserve_nonfinite_and_zero_values() {
    let context = Context::new();
    for n in 1..=20 {
        for value in [-0.0, 0.0, f64::INFINITY, f64::NEG_INFINITY, f64::NAN] {
            let mut norms = Vec::new();
            for fixed in [false, true] {
                let mut x = Vector::new(&context, n, fixed);
                let mut w = x.clone_empty();
                x.fill(&vec![value; n]);
                w.fill(&vec![1.0; n]);
                // SAFETY: the live vectors have the same size, with initialized values.
                norms.push(unsafe { N_VWrmsNorm(x.pointer, w.pointer) });
            }
            same(norms[1], norms[0]);
        }
    }
}
