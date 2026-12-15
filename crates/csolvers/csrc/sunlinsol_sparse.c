/*
 * The sparse direct linear solver of SUNDIALS of sbmlsim-core: a `SUNLinearSolver` of the type
 * `SUNLINEARSOLVER_DIRECT` over the CSC sparse matrix, whose factorization is the Rust crate
 * `sbmlsim-sparse-lu`, driven by `src/sparse.rs` of this crate through three callbacks.
 *
 * The object, its table of operations and the reading of the matrix and the vectors are here,
 * against the headers of SUNDIALS, so the layout of its structs never has to be mirrored in
 * Rust; the callbacks are passed in as values at the creation, so the static library refers to
 * no symbol of the Rust code.
 *
 * The operations behave as the ones of `SUNLinSol_KLU` of SUNDIALS: `initialize` makes the next
 * setup the first factorization (CVODE and IDA initialize their linear solver at every
 * reinitialization), `setup` factorizes and stays at the first factorization until one
 * succeeds, `solve` copies the right hand side into the solution and solves in place. A setup
 * whose first factorization fails returns `SUN_ERR_EXT_FAIL`, which stops the integrator, a
 * refactorization with a zero pivot `SUNLS_PACKAGE_FAIL_REC`, after which the integrator tries
 * again with a smaller step, as with KLU. A matrix with a value which is not finite is
 * `SUNLS_PACKAGE_FAIL_REC` as well, in any setup (see `src/sparse.rs`).
 */

#include <stdlib.h>

#include <sundials/sundials_linearsolver.h>
#include <sundials/sundials_nvector.h>
#include <sunmatrix/sunmatrix_sparse.h>

/* The answers of the callbacks of a setup and a solve. */
#define SBMLSIM_SPARSE_OK 0
#define SBMLSIM_SPARSE_RECOVERABLE 1
#define SBMLSIM_SPARSE_UNRECOVERABLE 2

/* Factorizes the matrix of the `n + 1` column pointers, the row indices and the values; `first`
 * is 1 for the first factorization after an initialization. */
typedef int (*sbmlsim_SparseSetupFn)(void* state, sunindextype n, const sunindextype* colptrs,
                                     const sunindextype* rowvals, const sunrealtype* data,
                                     int first);
/* Solves in place with the factors of the last setup. */
typedef int (*sbmlsim_SparseSolveFn)(void* state, sunrealtype* x);
/* Frees the state. */
typedef void (*sbmlsim_SparseFreeFn)(void* state);

typedef struct
{
  void* state;
  sbmlsim_SparseSetupFn setup;
  sbmlsim_SparseSolveFn solve;
  sbmlsim_SparseFreeFn free;
  int first_factorize;
  int last_flag;
} SparseContent;

SUNLinearSolver sbmlsim_SUNLinSol_Sparse(N_Vector y, SUNMatrix A, SUNContext sunctx,
                                         void* state, sbmlsim_SparseSetupFn setup,
                                         sbmlsim_SparseSolveFn solve,
                                         sbmlsim_SparseFreeFn free_state);
void* sbmlsim_SUNLinSol_SparseState(SUNLinearSolver S);

static SUNLinearSolver_Type gettype_sparse(SUNLinearSolver S)
{
  (void)S;
  return SUNLINEARSOLVER_DIRECT;
}

static SUNLinearSolver_ID getid_sparse(SUNLinearSolver S)
{
  (void)S;
  return SUNLINEARSOLVER_CUSTOM;
}

static SUNErrCode initialize_sparse(SUNLinearSolver S)
{
  SparseContent* c   = (SparseContent*)S->content;
  c->first_factorize = 1;
  c->last_flag       = SUN_SUCCESS;
  return SUN_SUCCESS;
}

/* The code of SUNDIALS of an answer of a callback. */
static int flag_of(int answer)
{
  switch (answer)
  {
  case SBMLSIM_SPARSE_OK: return SUN_SUCCESS;
  case SBMLSIM_SPARSE_RECOVERABLE: return SUNLS_PACKAGE_FAIL_REC;
  default: return SUN_ERR_EXT_FAIL;
  }
}

static int setup_sparse(SUNLinearSolver S, SUNMatrix A)
{
  SparseContent* c = (SparseContent*)S->content;
  if (SUNMatGetID(A) != SUNMATRIX_SPARSE || SUNSparseMatrix_SparseType(A) != SUN_CSC_MAT)
  {
    c->last_flag = SUN_ERR_ARG_INCOMPATIBLE;
    return c->last_flag;
  }
  c->last_flag = flag_of(c->setup(c->state, SUNSparseMatrix_NP(A),
                                  SUNSparseMatrix_IndexPointers(A),
                                  SUNSparseMatrix_IndexValues(A), SUNSparseMatrix_Data(A),
                                  c->first_factorize));
  if (c->last_flag == SUN_SUCCESS) { c->first_factorize = 0; }
  return c->last_flag;
}

static int solve_sparse(SUNLinearSolver S, SUNMatrix A, N_Vector x, N_Vector b, sunrealtype tol)
{
  SparseContent* c = (SparseContent*)S->content;
  sunrealtype* data;
  (void)tol;
  if (A == NULL || x == NULL || b == NULL) { return SUN_ERR_ARG_CORRUPT; }
  N_VScale(SUN_RCONST(1.0), b, x);
  data = N_VGetArrayPointer(x);
  if (data == NULL)
  {
    c->last_flag = SUN_ERR_MEM_FAIL;
    return c->last_flag;
  }
  c->last_flag = flag_of(c->solve(c->state, data));
  return c->last_flag;
}

static sunindextype lastflag_sparse(SUNLinearSolver S)
{
  return ((SparseContent*)S->content)->last_flag;
}

/* The factors live in Rust and are not counted, as `SUNLinSol_KLU` counts none of KLU. */
static SUNErrCode space_sparse(SUNLinearSolver S, long int* lenrwLS, long int* leniwLS)
{
  (void)S;
  *lenrwLS = 0;
  *leniwLS = 2;
  return SUN_SUCCESS;
}

static SUNErrCode free_sparse(SUNLinearSolver S)
{
  if (S == NULL) { return SUN_SUCCESS; }
  if (S->content != NULL)
  {
    SparseContent* c = (SparseContent*)S->content;
    if (c->state != NULL) { c->free(c->state); }
    free(c);
    S->content = NULL;
  }
  SUNLinSolFreeEmpty(S);
  return SUN_SUCCESS;
}

/* A sparse direct solver for the matrix `A` (a CSC sparse matrix) and vectors like `y`, which
 * owns `state` and frees it with `free_state`; NULL (with `state` freed) when the memory is not
 * there or `A` is no CSC sparse matrix. */
SUNLinearSolver sbmlsim_SUNLinSol_Sparse(N_Vector y, SUNMatrix A, SUNContext sunctx,
                                         void* state, sbmlsim_SparseSetupFn setup,
                                         sbmlsim_SparseSolveFn solve,
                                         sbmlsim_SparseFreeFn free_state)
{
  SUNLinearSolver S;
  SparseContent* c;
  if (y == NULL || A == NULL || SUNMatGetID(A) != SUNMATRIX_SPARSE ||
      SUNSparseMatrix_SparseType(A) != SUN_CSC_MAT ||
      SUNSparseMatrix_Rows(A) != SUNSparseMatrix_Columns(A))
  {
    free_state(state);
    return NULL;
  }
  S = SUNLinSolNewEmpty(sunctx);
  c = (SparseContent*)calloc(1, sizeof *c);
  if (S == NULL || c == NULL)
  {
    if (S != NULL) { SUNLinSolFreeEmpty(S); }
    free(c);
    free_state(state);
    return NULL;
  }
  c->state           = state;
  c->setup           = setup;
  c->solve           = solve;
  c->free            = free_state;
  c->first_factorize = 1;
  c->last_flag       = SUN_SUCCESS;
  S->content         = c;
  S->ops->gettype    = gettype_sparse;
  S->ops->getid      = getid_sparse;
  S->ops->initialize = initialize_sparse;
  S->ops->setup      = setup_sparse;
  S->ops->solve      = solve_sparse;
  S->ops->lastflag   = lastflag_sparse;
  S->ops->space      = space_sparse;
  S->ops->free       = free_sparse;
  return S;
}

/* The state of a solver of `sbmlsim_SUNLinSol_Sparse`, NULL for any other solver. */
void* sbmlsim_SUNLinSol_SparseState(SUNLinearSolver S)
{
  if (S == NULL || S->ops == NULL || S->ops->setup != setup_sparse || S->content == NULL)
  {
    return NULL;
  }
  return ((SparseContent*)S->content)->state;
}
