"""The polynomial chaos expansion: its basis, its surrogate and its fit (since 0.46.0).

The Rust of the crate `sbmlsim-chaos`, which `sbmlsim.sensitivity.chaos` runs on:

- `expansion`: the multi-indices of a truncated basis, ordered by their total degree and then
  by the inputs they read, the hyperbolic truncation `q` and the cap `max_interaction`;
- `design_matrix` and `predict`: the values of the terms of a basis, and of an expansion, at
  points of the unit cube, whose basis is the orthonormal shifted Legendre family;
- `supported`: whether a number of points supports a basis of a number of terms,
  `POINTS_PER_TERM` points per term and a degree of freedom for the correction of the
  leave-one-out error;
- `fit`: the least squares fit of every element of an output at once, the candidate degrees
  `1..degree` decomposed once, the degree of every element the one of the smallest corrected
  leave-one-out error, and the indices of Sobol of its coefficients (`first_order`,
  `total_order`, `second_order`), its `mean` and its `variance`.

The decomposition of `fit` is a QR of Householder of the crate, not the QR of LAPACK numpy
calls: the coefficients and the indices agree with those of sbmlsim 0.56 to the rounding of the
decomposition, and they are the same bits on every platform and in JavaScript
(`sbmlsim-core/chaos`), whatever the threads.
"""

from sbmlsim_core._core import CHAOS_MAX_TERMS as MAX_TERMS
from sbmlsim_core._core import CHAOS_POINTS_PER_TERM as POINTS_PER_TERM
from sbmlsim_core._core import CHAOS_RANK_TOLERANCE as RANK_TOLERANCE
from sbmlsim_core._core import chaos_design_matrix as design_matrix
from sbmlsim_core._core import chaos_expansion as expansion
from sbmlsim_core._core import chaos_fit as fit
from sbmlsim_core._core import chaos_predict as predict
from sbmlsim_core._core import chaos_supported as supported

__all__ = [
    "MAX_TERMS",
    "POINTS_PER_TERM",
    "RANK_TOLERANCE",
    "design_matrix",
    "expansion",
    "fit",
    "predict",
    "supported",
]
