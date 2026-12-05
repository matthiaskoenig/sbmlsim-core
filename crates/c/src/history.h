/* A delay-enabled model receives this call-scoped view from its instance. No
 * native pointer is stored in either the SBML parameters or the history table. */
#include <stddef.h>
#include <string.h>
typedef struct {
    uint8_t *bytes;
    size_t len;
    double *frames;
    size_t frame_len;
    uint32_t invalid;
} History;
static inline int hist_span(History *h, uint64_t at, size_t n) {
    if (at <= h->len && n <= h->len - at)
        return 1;
    h->invalid = 1;
    return 0;
}
/* The serialized engine history is little-endian. Scratch frames contain native
 * doubles. Known little-endian targets copy bytes directly; the portable path
 * assembles the IEEE bits as integers before transferring them to doubles. */
#if defined(__BYTE_ORDER__) && defined(__ORDER_LITTLE_ENDIAN__) &&                                 \
    __BYTE_ORDER__ == __ORDER_LITTLE_ENDIAN__
#define HIST_LE 1
#else
#define HIST_LE 0
#endif
static inline uint32_t hist_word(History *h, uint64_t at) {
    uint32_t value = 0;
    if (!hist_span(h, at, sizeof value))
        return 0;
#if HIST_LE
    memcpy(&value, h->bytes + at, sizeof value);
#else
    for (size_t j = 0; j < sizeof value; ++j)
        value |= (uint32_t)h->bytes[at + j] << (8 * j);
#endif
    return value;
}
static inline double hist_num(History *h, uint64_t at) {
    if (!hist_span(h, at, sizeof(double)))
        return NAN;
    double value;
#if HIST_LE
    memcpy(&value, h->bytes + at, sizeof value);
#else
    uint64_t bits = 0;
    for (size_t j = 0; j < sizeof bits; ++j)
        bits |= (uint64_t)h->bytes[at + j] << (8 * j);
    memcpy(&value, &bits, sizeof value);
#endif
    return value;
}
static inline void hist_setw(History *h, uint64_t at, uint32_t value) {
    if (!hist_span(h, at, sizeof value))
        return;
#if HIST_LE
    memcpy(h->bytes + at, &value, sizeof value);
#else
    for (size_t j = 0; j < sizeof value; ++j)
        h->bytes[at + j] = (uint8_t)(value >> (8 * j));
#endif
}
static inline void hist_setn(History *h, uint64_t at, double value) {
    if (!hist_span(h, at, sizeof value))
        return;
#if HIST_LE
    memcpy(h->bytes + at, &value, sizeof value);
#else
    uint64_t bits;
    memcpy(&bits, &value, sizeof bits);
    for (size_t j = 0; j < sizeof bits; ++j)
        h->bytes[at + j] = (uint8_t)(bits >> (8 * j));
#endif
}
static inline void hist_copy(History *h, double *out, uint64_t at, size_t n) {
    /* The caller checks the full serialized range. memmove also permits
     * malformed overlapping scratch addresses without out-of-bounds access. */
    memmove(out, h->bytes + at, n * sizeof(double));
#if !HIST_LE
    for (size_t i = 0; i < n; ++i) {
        const unsigned char *src = (const unsigned char *)(out + i);
        uint64_t bits = 0;
        for (size_t j = 0; j < sizeof bits; ++j)
            bits |= (uint64_t)src[j] << (8 * j);
        memcpy(out + i, &bits, sizeof bits);
    }
#endif
}
static inline void hist_fail(History *h, uint32_t reason) {
    if (reason != MISSING_RECORD || !hist_word(h, STATUS))
        hist_setw(h, STATUS, reason);
}
static inline double hist_clock(History *h, double t, double lag) {
    return lag >= 0.0 && isfinite(lag) ? (t - lag) + hist_num(h, ACTIVE_SHIFT) : NAN;
}
static inline void hist_roots(History *h, uint32_t index, double query, double *out) {
    uint64_t targets = hist_word(h, TARGETS) + (uint64_t)index * ROOTS_PER_QUERY * sizeof(double);
    hist_setn(h, hist_word(h, QUERIES) + (uint64_t)index * sizeof(double), query);
    for (uint32_t j = 0; j < ROOTS_PER_QUERY; ++j) {
        double target = hist_num(h, targets + j * sizeof(double));
        out[j] = isfinite(target) && isfinite(query) ? query - target : (j ? -1.0 : 1.0);
    }
}
static inline uint64_t hist_locate(History *h, double t) {
    uint64_t table = hist_word(h, RECORDS);
    uint32_t n = hist_word(h, N_RECORDS), lo = 0, hi = n;
    if (t > hist_num(h, COMMITTED))
        hist_setn(h, MAX_QUERY, fmax(t, hist_num(h, MAX_QUERY)));
    if (!hist_span(h, table, (uint64_t)n * RECORD_BYTES))
        return 0;
    /* Last exact match uses the post-jump state of simultaneous records. */
    while (lo < hi) {
        uint32_t mid = lo + (hi - lo) / 2;
        if (hist_num(h, table + (uint64_t)mid * RECORD_BYTES + END) <= t)
            lo = mid + 1;
        else
            hi = mid;
    }
    if (lo && hist_num(h, table + (uint64_t)(lo - 1) * RECORD_BYTES + END) == t)
        --lo;
    /* The final polynomial predicts an overlapping step. The Rust engine
       validates it before accepting the interval. */
    if (lo == n) {
        hist_fail(h, MISSING_RECORD);
        if (!lo)
            return 0;
        --lo;
    }
    return table + (uint64_t)lo * RECORD_BYTES;
}
typedef struct {
    double t, shift;
    double *y, *p;
    const uint8_t *fixed;
    uint32_t depth;
} HistFrame;
static inline int hist_enter(History *h, double t, double lag, HistFrame *f, const uint32_t *states,
                             size_t count, const uint32_t *parameters, size_t n_parameters) {
    if (!(lag >= 0.0 && isfinite(lag))) {
        hist_fail(h, INVALID_LAG);
        return 0;
    }
    hist_setn(h, MIN_LAG, fmin(lag, hist_num(h, MIN_LAG)));
    f->depth = hist_word(h, DEPTH);
    if (f->depth >= hist_word(h, CAPACITY) || f->depth >= MAX_FRAMES) {
        hist_fail(h, DEPTH_EXCEEDED);
        return 0;
    }
    size_t width = HIST_NY + HIST_NP + 1;
    if (f->depth >= h->frame_len / width) {
        h->invalid = 1;
        return 0;
    }
    f->y = h->frames + f->depth * width;
    f->p = f->y + HIST_NY;
    f->shift = hist_num(h, ACTIVE_SHIFT);
    f->t = (t - lag) + f->shift;
    uint64_t fixed = hist_word(h, FIXED);
    if (!hist_span(h, fixed, HIST_NP + HIST_NY))
        return 0;
    f->fixed = h->bytes + fixed;
    if (f->t < hist_num(h, HISTORY_START)) {
        uint64_t y = hist_word(h, DEFAULT_Y), p = hist_word(h, DEFAULT_P);
        if (!hist_span(h, y, HIST_NY * sizeof(double)) ||
            !hist_span(h, p, HIST_NP * sizeof(double)))
            return 0;
        hist_copy(h, f->y, y, HIST_NY);
        hist_copy(h, f->p, p, HIST_NP);
        hist_setn(h, ACTIVE_SHIFT, 0.0);
        hist_setw(h, DEPTH, f->depth + 1);
        return 1;
    }
    uint64_t r = hist_locate(h, f->t);
    if (!r)
        return 0;
    uint64_t coeff = hist_word(h, r + COEFF), p = hist_word(h, r + PARAMS);
    uint32_t order = hist_word(h, r + ORDER);
    if (order > 12 || !hist_span(h, coeff, ((uint64_t)order + 1) * HIST_NY * sizeof(double)) ||
        !hist_span(h, p, HIST_NP * sizeof(double))) {
        h->invalid = 1;
        return 0;
    }
    /* A point record has order zero and needs no normalization by H. */
    double x = order ? (f->t - hist_num(h, r + END)) / hist_num(h, r + H) : 0.0;
    for (size_t k = 0; k < count; ++k) {
        size_t i = states[k];
        double v = hist_num(h, coeff + ((uint64_t)order * HIST_NY + i) * sizeof(double));
        for (uint32_t j = order; j > 0; --j)
            v = v * x + hist_num(h, coeff + ((uint64_t)(j - 1) * HIST_NY + i) * sizeof(double));
        f->y[i] = v;
    }
    for (size_t k = 0; k < n_parameters; ++k) {
        size_t i = parameters[k];
        f->p[i] = hist_num(h, p + i * sizeof(double));
    }
    double shift = hist_num(h, r + TIME_SHIFT);
    hist_setn(h, ACTIVE_SHIFT, shift);
    f->t -= shift;
    hist_setw(h, DEPTH, f->depth + 1);
    return 2;
}
static inline void hist_leave(History *h, const HistFrame *f) {
    hist_setw(h, DEPTH, f->depth);
    hist_setn(h, ACTIVE_SHIFT, f->shift);
}
#include <float.h>
#include <stdlib.h>
typedef void (*HistoryResidual)(History *, double, double *, double *, const uint8_t *, double *);
static void hist_project(History *h, double t, double *y, double *p, const uint8_t *fixed,
                         const uint32_t *indices, size_t n, HistoryResidual residual) {
    if (!n || n > MAX_BYTES / sizeof(double) / (n + 4)) {
        hist_fail(h, PROJECTION_FAILED);
        return;
    }
    /* Most prehistory constraints involve one or two unknowns. Larger systems
       keep the quadratic workspace off the C stack. Every workspace entry is
       assigned before it is read. */
    double local[32];
    size_t words = n * n + 4 * n;
    double *matrix = words <= sizeof local / sizeof *local ? local : malloc(words * sizeof *matrix);
    if (!matrix) {
        hist_fail(h, PROJECTION_FAILED);
        return;
    }
    double *rhs = matrix + n * n, *trial = rhs + n, *scales = trial + n, *x = scales + n;
    for (unsigned iter = 0; iter <= 32; ++iter) {
        residual(h, t, y, p, fixed, rhs);
        for (size_t j = 0; j < n; ++j)
            x[j] = y[indices[j]];
        for (size_t j = 0; j < n; ++j) {
            double perturbed = x[j] + fmax(fabs(x[j]), 1.) * sqrt(DBL_EPSILON);
            y[indices[j]] = perturbed;
            residual(h, t, y, p, fixed, trial);
            for (size_t k = 0; k < n; ++k)
                matrix[k * n + j] = (trial[k] - rhs[k]) / (perturbed - x[j]);
            y[indices[j]] = x[j];
        }
        double norm = 0.;
        for (size_t k = 0; k < n; ++k) {
            double scale = DBL_MIN;
            for (size_t j = 0; j < n; ++j)
                scale = fmax(scale, fabs(matrix[k * n + j]) * fmax(fabs(x[j]), 1.));
            if (!isfinite(scale))
                goto failed;
            scales[k] = scale;
            for (size_t j = 0; j < n; ++j)
                matrix[k * n + j] /= scale;
            rhs[k] = -rhs[k] / scale;
            if (!isfinite(rhs[k]))
                goto failed;
            norm = fmax(norm, fabs(rhs[k]));
        }
        if (norm <= 1e-11) {
            if (matrix != local)
                free(matrix);
            return;
        }
        if (iter == 32)
            goto failed;
        for (size_t j = 0; j < n; ++j) {
            size_t pivot = j;
            for (size_t k = j + 1; k < n; ++k)
                if (fabs(matrix[k * n + j]) > fabs(matrix[pivot * n + j]))
                    pivot = k;
            if (pivot != j) {
                for (size_t l = j; l < n; ++l) {
                    double v = matrix[j * n + l];
                    matrix[j * n + l] = matrix[pivot * n + l];
                    matrix[pivot * n + l] = v;
                }
                double v = rhs[j];
                rhs[j] = rhs[pivot];
                rhs[pivot] = v;
            }
            if (!isfinite(matrix[j * n + j]) || !matrix[j * n + j])
                goto failed;
            for (size_t k = j + 1; k < n; ++k) {
                double fac = matrix[k * n + j] / matrix[j * n + j];
                for (size_t l = j + 1; l < n; ++l)
                    matrix[k * n + l] -= fac * matrix[j * n + l];
                rhs[k] -= fac * rhs[j];
            }
        }
        for (size_t k = n; k-- > 0;) {
            for (size_t j = k + 1; j < n; ++j)
                rhs[k] -= matrix[k * n + j] * rhs[j];
            rhs[k] /= matrix[k * n + k];
        }
        double step = 1.;
        for (;;) {
            for (size_t j = 0; j < n; ++j)
                y[indices[j]] = x[j] + step * rhs[j];
            residual(h, t, y, p, fixed, trial);
            double candidate = 0.;
            for (size_t j = 0; j < n; ++j) {
                if (!isfinite(trial[j])) {
                    candidate = INFINITY;
                    break;
                }
                candidate = fmax(candidate, fabs(trial[j] / scales[j]));
            }
            if (isfinite(candidate) && candidate < norm)
                break;
            step *= .5;
            if (step < 1. / 4096.)
                goto failed;
        }
    }
failed:
    hist_fail(h, PROJECTION_FAILED);
    if (matrix != local)
        free(matrix);
}
