# Posterior sampling

This page covers the sampling of the posterior of a [PEtab](petab.md) problem by Markov chain Monte Carlo (`sample/1`): the adaptive Metropolis algorithm, parallel tempering, the affine-invariant ensemble sampler and the No-U-Turn sampler on the gradient of the forward sensitivities of the engine, their diagnostics, and how a page runs them on a pool of workers; and the sampling of [the posterior of a document](#the-posterior-of-a-document) of a fit of sbmlsim.

| Rust crate | Python | JavaScript |
|---|---|---|
| `sbmlsim-mcmc` (the samplers), `sbmlsim-petab` (`Executor::sample`), `sbmlsim-fitproblem` (`analyses::posterior_sample`) | `petab.Problem.sample`, `fitproblem.sample` | `problem.sample` of `sbmlsim-core/petab`, `sample` of `sbmlsim-core/fit` |

The samplers are the ones of [pyPESTO](https://pypesto.readthedocs.io) ([Schälte et al. 2023](references.md#schalte2023); `AdaptiveMetropolisSampler`, `ParallelTemperingSampler`, `AdaptiveParallelTemperingSampler`) and of [emcee](https://emcee.readthedocs.io) ([Foreman-Mackey et al. 2013](references.md#foremanmackey2013); `EnsembleSampler` with the stretch move), and the No-U-Turn sampler of Stan ([Hoffman and Gelman 2014](references.md#hoffman2014)), written in Rust and driven ask/tell: a sampler asks for the log densities of a batch of points (the No-U-Turn sampler for their gradients as well) and is told them. Every batch is one batch of the engine, so the simulations of a batch run next to each other on every thread, natively and on the workers of a page.

```python
from sbmlsim_core import petab

problem = petab.Problem.from_yaml("problem.yaml")
fit = problem.fit()
answer = problem.sample(
    fit["x"], method="parallel_tempering", samples=5000, seed=1, proposal={"cov0": 1e-3}
)
answer["x"].shape  # (4, 5001, d): chains, samples, parameters (log10 scale)
answer["values"][0]  # the samples of the posterior chain in the units of the model
answer["diagnostics"]["burn_in"]  # the burn-in of the Geweke test
answer["diagnostics"]["ess"]  # the effective sample size of every parameter
```

## What is sampled

**The space.** The chains sample the space of [the fit](petab.md#the-fit): the `log10` of a parameter of positive finite bounds (or the scale of the [extension](petab.md#the-extension-of-sbmlsim)), between its bounds within the support of its prior. A proposal outside of the bounds is rejected without being simulated. A chain's samples are its `x` in this space; `values` are the same samples in the units of the model.

**The target.** The unnormalized log posterior of PEtab, the log-likelihood plus the log priors (`Evaluation::unnorm_log_posterior`). As in pyPESTO, the density of a prior is read at the value of its parameter in the units of the model, without the Jacobian of the transformation into the space of the sampling, and a parameter without a prior is uniform in the space of the sampling: `log10`-uniform for a parameter of that scale. A point whose simulations fail is rejected.

**The starts.** The chains start at a point, usually the best fit, or at several: one chain per start of the adaptive Metropolis sampler, all chains of a parallel tempering or of the No-U-Turn sampler at one start or each at its own, and the starts are the first walkers of an ensemble, whose other walkers start uniformly in a small box around them in turn (`ball`, a thousandth of the width of the bounds by default), clipped to the bounds. A start must have a finite log posterior (and, for the No-U-Turn sampler, a finite gradient; the error names the simulation which failed); a walker drawn at a point without one is drawn again from the stream of the seed (so one seed draws the same walkers), and a sampling whose walker finds no finite log posterior in 100 draws is refused, naming the walker and its start.

## The samplers

| `method` | what it runs | one batch is |
|---|---|---|
| `adaptive_metropolis` (default) | the adaptive Metropolis algorithm, one chain per start | the proposals of all chains of an iteration |
| `parallel_tempering` | adaptive Metropolis chains of decreasing inverse temperatures `beta` that swap their points | the proposals of all chains of an iteration |
| `adaptive_parallel_tempering` | the same with temperatures that adapt to the rates of the swaps | the proposals of all chains of an iteration |
| `ensemble` | the affine-invariant ensemble sampler with the stretch move | the proposals of a half of the walkers |
| `nuts` | the No-U-Turn sampler on the gradient of the log posterior, out of the forward sensitivities of the engine | the next leapfrog step of every chain, simulated with its sensitivities |

**Adaptive Metropolis** ([Haario et al. 2001](references.md#haario2001), with the decay of [Andrieu and Thoms 2008](references.md#andrieu2008), as pyPESTO). A chain proposes a normal step of the covariance of its proposal. After every step the weighted mean and covariance of the chain take its point with the weight `n^-decay_constant`, the scale of the proposal moves towards the `target_acceptance_rate`, and a covariance which is not positive definite is regularized by its smallest eigenvalue plus `reg_factor`. The settings are the block `proposal`:

| setting | default | what it is |
|---|---|---|
| `decay_constant` | 0.51 | how fast the adaptation decays, in `[0, 1]`; 0 is no adaptation |
| `threshold_sample` | 1 | the samples before the adaptation decays |
| `reg_factor` | 1e-6 | what regularizes a covariance which is not positive definite |
| `cov0` | the identity | the covariance of the first proposal, a number times the identity or a matrix, in the space of the sampling |
| `target_acceptance_rate` | 0.234 | the rate the scale of the proposal adapts to |

The identity of pyPESTO is a step of a decade for a parameter of the `log10` scale, which a chain near a sharp optimum rejects for many iterations. A `cov0` of the size of the posterior (`1e-3`, or the covariance of the [Fisher information](petab.md#analyses-at-a-point)) starts the adaptation where it ends.

**Parallel tempering** ([Vousden et al. 2016](references.md#vousden2016), as pyPESTO). Every chain tempers the likelihood with its `beta` (the posterior with `temper_log_posterior`), the first chain is the posterior (`beta = 1`). After the steps of all chains, neighbours swap their points from the hottest pair down with the probability `exp((beta_1 - beta_2) (E_2 - E_1))` of their energies, the log-likelihoods. The adaptive tempering moves the temperatures of all chains but the last so that the swap rates of the pairs even out. The settings are the block `tempering`:

| setting | default | what it is |
|---|---|---|
| `chains` | 4 | the number of chains, one per inverse temperature |
| `betas` | | the inverse temperatures, from 1 down, none increasing; without, `chains` of them spaced by `beta_init` |
| `beta_init` | `beta_decay` (`exponential_decay` of the adaptive tempering) | `beta_decay`: `(1 - k / (n - 1))^(1 / alpha)` of [Xie et al. 2011](references.md#xie2011) down to 0; `exponential_decay`: the temperatures `linspace(1, max_temp^(1 / exponent), n)^exponent` |
| `alpha` | 0.3 | the skew of `beta_decay` |
| `max_temp`, `exponent` | 5e4, 4 | the highest temperature of `exponential_decay` and its exponent |
| `eta`, `nu` | 100, 1000 | the scale and the decay of the adaptation of the temperatures (adaptive tempering) |
| `temper_log_posterior` | false | whether the posterior is tempered instead of the likelihood |

The answer echoes the inverse temperatures as `betas`. The proposals of every temperature adapt with the block `proposal`.

**The ensemble** ([Goodman and Weare 2010](references.md#goodman2010), as emcee). Every iteration splits the walkers at random into two halves; a walker of a half proposes a point on the line through a walker of the other half, stretched by `z` of the density `1 / sqrt(z)` on `[1 / a, a]`, and accepts it with the probability `z^(d - 1) p(new) / p(old)`. The first half moves before the second proposes. The settings are the block `ensemble`: `walkers` (`2 d + 2`, at least `2 d`), `stretch` (the scale `a`, 2) and `ball` (1e-3).

**The No-U-Turn sampler** is [the one of the posterior of a document](#the-no-u-turn-sampler), with its settings, the block `nuts` (`chains`, `tune`, `max_depth`, `target_accept`, `mass_matrix`), its adaptation and its map of the bounds to an unbounded space, on the gradient of the log posterior of PEtab:

- **The gradient.** The simulations of a point integrate the forward sensitivities of its estimated parameters, whose results carry the derivatives of the simulated value `y` and of the scale of the noise `sigma` of every measurement. The log-likelihood is the sum of the log densities of the noise of the measurements, so its gradient is the sum of `d ln p / dy * dy/dtheta + d ln p / dsigma * dsigma/dtheta` over them: with the residual `r = (m - y) / sigma` of a measurement `m` (of the logarithms for a logarithmic distribution), `r / sigma` and `(r^2 - 1) / sigma` of a normal noise and `sign(r) / sigma` and `(abs(r) - 1) / sigma` of a Laplace one, the first over `y` for a logarithmic distribution. An estimated noise parameter, and a noise formula which reads the simulation, enter through `dsigma/dtheta` as every other parameter does. The gradient of the log prior is the derivative of the density of every prior at the value of its parameter (zero for a parameter without one, and its truncation at the bounds a constant), and the sum is multiplied by the derivative of the value of a parameter in the space of the sampling, `ln(10)` times the value on `log10`. The log posterior of a point is the evaluation of the same simulations, so the gradient is the one of the density the sampler is told, to the tolerances of the integration; `Executor::log_posterior_gradient` gives both at a point, and the tests compare it with central differences of the log posterior for an estimated noise parameter and for every kind of prior.
- **It starts at the Laplace approximation.** The mass matrix of every chain starts at the covariance of the Laplace approximation of the posterior at the first start: the inverse of the Fisher information of the measurements there, `1 / sigma^2` of `dy/dtheta` and `2 / sigma^2` of `dsigma/dtheta` for a normal noise (`1 / sigma^2` both for a Laplace one), plus the curvature of the log priors, out of the sensitivities of the start the sampler asks for anyway (`Executor::laplace_covariance`). A posterior with a direction neither the data nor the priors hold, or hold no closer than the bounds of its parameter, starts at the unit matrix.
- **One batch per step.** A batch is the next leapfrog step of every chain, one simulation with sensitivities per experiment and chain, which run next to each other; a point whose simulations or sensitivities fail is a divergence. A sensitivity which fails to integrate is not replaced by differences, so the chains of a page and of the batch stay the same.
- **The cost.** A gradient is the simulation of every experiment with the sensitivities of every estimated parameter. A problem opened with the analytic parameter Jacobian (`parameter_jacobian=True` in python, `parameterJacobian` in JavaScript, `Options::parameter_jacobian` in Rust, `--parameter-jacobian` on the command line) integrates them with the analytic `df/dp` instead of a difference quotient of the right hand side.
- **What is refused.** A problem with a value of a first period whose formula has no derivative in an estimated parameter (kind `unsupported`, naming the value), and a start without a finite log posterior and gradient, naming the simulation and the error of the engine, which is also how a problem ends whose simulations the engine integrates no sensitivities of.

**Settings of every sampler.** `samples` is the number of iterations (1000); every chain has `samples + 1` samples, its start first, those of the No-U-Turn sampler after the `tune` iterations of its adaptation, which are no samples. `seed` (0) seeds the streams: chain `c` of a Metropolis sampler and of the No-U-Turn sampler draws from the stream of `child_seed(seed, c + 1)`, the swaps of a tempering and the whole ensemble from the one of `child_seed(seed, 0)` (the xoshiro256++ streams of sbmlsim-core), so a seed gives the same chains on every target and on any number of threads. `max_seconds` stops the sampling after the batch which passes them, and `zscore` (2) is the threshold of the burn-in. A block of the settings of another method is refused.

## The answer

| field | what it is |
|---|---|
| `chains` | every chain: `x` (a row per sample), `log_posterior`, `log_prior`, `beta` and `acceptance`; the chains of a tempering from the posterior up, the walkers of an ensemble, the chains of the starts |
| `values` | the samples of every chain in the units of the model |
| `parameters`, `scales`, `lower`, `upper` | the columns of a sample, their scales and the bounds of the space |
| `swap_rates` | the rate of the accepted swaps of every pair of neighbouring temperatures |
| `iterations`, `evaluations`, `stopped` | the iterations completed, the points evaluated, and whether the sampling was stopped before its end |
| `diagnostics` | `burn_in`, `burn_ins`, `converged`, `autocorrelation`, `ess` and `rhat` of the chains of the posterior |
| `nuts` | of the method `nuts` alone: the iterations `tuned`, and per chain the `divergences`, the `step_size` at its end and the `gradients` it evaluated |
| `settings`, `seconds` | the settings with the defaults of the method, and the time |

A stopped sampling answers the samples of the iterations it completed, the same as the first iterations of the sampling which was not stopped.

The samples of the posterior after the burn-in are an ensemble whose [prediction bands](petab.md#prediction-bands-of-an-ensemble) show the uncertainty of the predictions: `petab.ensemble_from_sample(answer, burn_in=, thin=)` in python and `ensembleFromSample(answer, { burnIn, thin })` in JavaScript give its members, the `values` of the chains of the posterior.

**Diagnostics.** The chains of the posterior are every chain but those of a temperature above 1. The burn-in of a chain is the sequential Geweke test ([Geweke 1992](references.md#geweke1992)) of pyPESTO (`burn_in_by_sequential_geweke`, [Ballnus et al. 2017](references.md#ballnus2017)): the chain without its first `i n / 20` samples is tested for equal means of its first tenth and its last half, the p-values of the parameters combined by Bonferroni, and the burn-in is the first start Holm's procedure of the level `2 (1 - Phi(zscore))` does not reject. The `burn_in` is the largest of the chains; a chain which passes no start is not `converged`. After the burn-in, `autocorrelation` is the integrated autocorrelation time of every parameter with the automatic window of Sokal ([Sokal 1997](references.md#sokal1997)) as emcee estimates it (`c = 5`, of the mean autocorrelation function of the chains), and `ess` the samples of all chains after the burn-in divided by it. `rhat` is the rank-normalized split R-hat of every parameter ([Vehtari et al. 2021](references.md#vehtari2021)): every chain after the burn-in is split into its halves, the values of all halves are replaced by the normal scores of their ranks, and R-hat compares the variance between the halves with the variance within them, for the values and for their absolute deviations from the median, of which it is the larger. Chains which sample one distribution have an R-hat near 1 (below 1.01), also the halves of a single chain; a parameter no chain moves has none (`NaN`).

## The posterior of a document

The analysis `sample` of a [document `fitproblem/1`](fitproblem.md#the-analyses-of-a-document) samples the posterior of a fit of sbmlsim with the same samplers, in the space its optimizer searches (the values of the parameters on their scales, between their bounds), and answers `posteriorsample/1`:

```python
from sbmlsim_core import fitproblem

sample = fitproblem.sample(
    document, {"model": sbml}, {"k": 0.2}, method="ensemble", samples=2000, seed=1
)
sample["chains"][0]["x"]  # the samples of a chain, a row per sample, on the scales
sample["diagnostics"]["rhat"]  # near 1 for chains of one distribution
```

In a page `sample` of `sbmlsim-core/fit` samples the same chains ask/tell, the samplers in `compiler.wasm` and every batch of their points one call of the `simulate` of the host, which a pool simulates next to each other:

```js
import { sample } from "sbmlsim-core/fit";

const answer = await sample(document, { model: sbml }, { k: 0.2 }, {
  compiler,
  simulate,
  settings: { method: "nuts", samples: 1000, seed: 1 },
  onProgress: ({ iterations, evaluations, seconds }) => {},
  signal, // stops the sampling at its next batch, with the samples so far
});
```

`settings` are the settings of `sample/1` as python gives them, `starts` the starts. A page has no clock in `compiler.wasm`: `max_seconds` is watched on the clock of the page, which stops the sampling as `signal` does, and the `seconds` of the answer are the ones the page measured. The sampling goes on from the batch it asked for, so its cost is the one of its simulations (it is the one analysis of a page which does not [replay](fitproblem.md#analyses-in-a-page)), and it keeps no evaluation of a batch it is done with. A host which is told the same tables samples the chains of the native engine to the bit, of every method, which the tests of `sbmlsim-fitproblem` check.

**The target** is `exp(-cost / sigma2)` of the cost the fit minimizes, which the [Laplace approximation](fitproblem.md#the-analyses-of-a-document) expands at the parameter set, so the two describe one posterior:

| objective | the density | `sigma2` |
|---|---|---|
| `posterior` | the likelihood of the noise models times the priors | 1 |
| `likelihood` | the likelihood, a parameter uniform between its bounds on its scale | 1 |
| `least_squares` | the normal likelihood of the weighted residuals | `2 cost / (n - k)` at the parameter set, the variance of the Fisher information, held while the chains move |

The chains start at `starts` or at the parameter set. A point whose simulations fail is rejected, and a parameter of equal bounds is refused. Every batch of a sampler is one batch of the engine, so the answer is the same on any number of threads. A sampling of `max_seconds` or one the host stops (an interrupt of python) ends after its batch with the samples of the iterations it completed (`stopped`).

### The No-U-Turn sampler

`method="nuts"` samples with the No-U-Turn sampler ([Hoffman and Gelman 2014](references.md#hoffman2014)) of `sbmlsim-mcmc`: Hamiltonian Monte Carlo whose trajectories end where they turn back, with the multinomial sampling and the termination criterion of [Betancourt 2017](references.md#betancourt2017) and the adaptation of Stan ([Carpenter et al. 2017](references.md#carpenter2017)) in the first `tune` iterations of every chain, the step size by dual averaging and the mass matrix from the draws of windows of doubling length. It reads the gradient of the log density, `-J'r / sigma2` of the jacobian of the forward sensitivities of the residuals of the data plus the gradient of the log prior, so it follows a posterior of many or correlated parameters where a random walk does not, at the price of the sensitivities of every point. The settings are the block `nuts`:

| setting | default | what it is |
|---|---|---|
| `chains` | 4 | the chains, each adapted on its own, started at one start or each at its own |
| `tune` | 500 | the iterations of the adaptation before the samples of a chain, which are no samples; fewer than 20 adapt the step size alone |
| `max_depth` | 8 | the depth of the tree of an iteration, which takes fewer than `2^max_depth` gradients |
| `target_accept` | 0.8 | the acceptance rate the step size adapts to |
| `mass_matrix` | `dense` | `dense`, the covariance of the draws, which follows the correlations of the parameters of a model, or `diagonal`, the variance of every parameter, for a posterior of very many parameters |

The sampler samples an unbounded space, so a parameter of two finite bounds is sampled by the logit of its place between them (one finite bound: the logarithm of its distance from it) with the derivative of that map in the density; the samples are the ones of the density in the box. The answer has `nuts`: the iterations `tuned`, and per chain the `divergences` (samples whose trajectory diverged; more than a few say the sampler does not follow the posterior there, raise `target_accept`), the `step_size` and the `gradients` evaluated. The `acceptance` of a chain is the mean acceptance rate of the leapfrog steps of its samples.

**It starts at the Laplace approximation.** The mass matrix of every chain starts at the covariance of the [Laplace approximation](fitproblem.md#the-analyses-of-a-document) of the parameter set, so the first step sizes are already the ones of the scales and the correlations of the posterior and the adaptation refines them with the draws; a parameter set which has no such approximation (a direction neither the data nor the priors constrain) starts at the unit matrix. On a posterior of two parameters of a correlation of -0.98 this is a quarter of the gradients of an iteration and three times the effective samples.

**One batch per step.** The tree of an iteration is built a leapfrog step at a time ([Phan et al. 2019](references.md#phan2019)), so a batch of the sampler is the next step of every chain: the residuals of its points are one batch of the engine and their sensitivities another, and the chains are simulated next to each other on its threads. The chains advance independently, so one whose trajectories are shorter completes earlier, and a sampling which is stopped has the samples of the iterations all chains completed.

**The same chains everywhere.** The draws are the streams of sbmlsim-core and every function is the one of libm, as for the other samplers, so a seed gives the same chains on any number of threads, and for a log density of the same bits on every target (the tests hold the hashes of chains natively and under wasmtime).

**It needs the sensitivities.** The sampler is refused (kind `unsupported`) for a problem whose curves or conditions carry no forward sensitivities (a value the host derives, an observable of the host, an interpolation over another column than the time on the steps of the integrator), naming why; the other samplers sample such a problem. A host which simulates the conditions itself (a page) is asked for the simulations with their sensitivities. A point whose simulations or sensitivities fail to integrate is a divergence.

## In Rust

`Executor::sample(&starts, &settings)` of `sbmlsim-petab` samples a problem natively, every batch one `Executor::evaluate_many` (of the method `nuts` one run of the simulations with sensitivities of its points); `SampleRequest` and `SampleAnswer` are the request and the answer of `sample/1`. The samplers themselves know nothing of PEtab: a `Sampler` of `sbmlsim-mcmc` samples any log density inside a box, asking for batches of points and told their `LogDensity` (the log posterior and its log prior, of which the tempering tempers the difference; a density which is not finite rejects its point):

```rust
use sbmlsim_mcmc::{Ask, LogDensity, Method, SampleSettings, Sampler};

let settings = SampleSettings { method: Method::Ensemble, samples: 2000, seed: 1, ..Default::default() };
let mut sampler = Sampler::new(&settings, &[-5.0, -5.0], &[5.0, 5.0], &[vec![0.0, 0.0]])?;
while let Ask::Evaluate(points) = sampler.ask() {
    let densities: Vec<LogDensity> = points
        .iter()
        .map(|x| LogDensity::of(-0.5 * (x[0] * x[0] + x[1] * x[1])))
        .collect();
    sampler.tell(&densities)?;
}
let chains = sampler.chains(); // the samples, the acceptance and the diagnostics
```

A host which has the gradient of its log density samples with the No-U-Turn sampler the same way: `NutsSampler` of `sbmlsim_mcmc::nuts` asks for a batch of points and is told `Some(Gradient { density, gradient })` of every one, `None` where there is none. `Sampling` of `sbmlsim_petab::sample` drives either for a plan: `ask` gives the points, `requests` the requests of their simulations (with the sensitivities of a gradient sampler) and `tell_results` takes their results, which `Executor::sample` and `SampleAsking`, the sampling of a page, share.

The sampling of a document is `analyses::posterior_sample` of `sbmlsim-fitproblem` on a source which answers every evaluation (`native::Engines`), and `analyses::Sampling` for a host which tells its evaluations: `Sampling::advance` runs to the next evaluation the source misses and goes on from there at its next call, which `AnalysisAsking` drives for a page.

`sampler.stop()` ends a sampling at its next ask with the samples so far, and `sbmlsim_mcmc::diagnostics` has the Geweke test, the autocorrelation times and the effective sample sizes for chains of any origin.

## In a page

`problem.sample(x, options)` of `petab.mjs` runs the sampler in `compiler.wasm` and simulates every batch on the engine of the problem, on a pool next to each other. Its options are the settings in camel case (`method: "parallelTempering"`, `proposal: { cov0: 1e-3 }`, `tempering: { betaInit: "exponentialDecay" }`, `nuts: { chains: 4, massMatrix: "dense" }`, `maxSeconds`), with `onProgress`, called after every batch, and `signal`, which stops the sampling at its next batch with the samples so far. See [JavaScript](javascript.md#the-sampling-of-the-posterior).

**Using the pool.** A batch is what a pool spreads over its workers, and a sampler asks for as many points as it moves at once: the adaptive Metropolis sampler one point per chain, a parallel tempering one per temperature, the No-U-Turn sampler one per chain which is not complete, and the ensemble the walkers of one half. A single Metropolis chain runs one simulation at a time whatever the pool, so on a pool sample several chains in one call: several starts (`x` an array of points) for the adaptive Metropolis sampler, several temperatures (`tempering: { chains }`) for a tempering, whose batches are then as many points as chains. The ensemble fills a pool of `n` workers with at least `2 n` walkers (`ensemble: { walkers }`), since every batch is half of them; its default of `2 d + 2` walkers is too few for a large pool and a problem of few parameters. Workers beyond the points of a batch wait for the next one.

**Why a chain is not run ahead.** A pool could run a single chain ahead of its batches by evaluating the proposals of its next steps speculatively, as the prefetching of [Brockwell (2006)](references.md#brockwell2006) does for a Metropolis chain of a fixed proposal: a rejection leaves the point where it was, so the proposals along the path of rejections are known before the densities of the points rejected, and one batch of them takes the chain several steps at once. An adaptive chain cannot be run ahead without changing its samples. After every step, accepted or not, the scale of the proposal moves by `exp((alpha - target_acceptance_rate) / n^decay_constant)` of the probability `alpha = min(1, exp(beta Δ))` with which the step accepts, so the next proposal depends on the density of the point the step proposed, continuously, and is not known before that density is. Only a step of an `alpha` of 0 (a density which is not finite) or of 1 (a density no lower than the one of the chain, which is accepted) determines the proposal after it in advance, and a proposal outside of the bounds, of an `alpha` of 0 as well, is taken without a simulation already. A chain of the problem of Boehm et al. (below) evaluated 1281 steps in 2000 iterations, 216 of them of an `alpha` of 1 and none of a density which was not finite: evaluating the proposals after those steps speculatively would save at most 17% of the batches of a single chain, for a speculative point evaluated in vain about five times out of six. A parallel tempering gains nothing: its swaps make the next point of every chain depend on the densities of all of them, so a step is known in advance only when every chain's is. The samplers therefore keep to one batch per step, and a sampling which ought to fill a pool samples several chains.

The samplers, the likelihood and the gradient of the No-U-Turn sampler are the same Rust natively and in `compiler.wasm`, with every logarithm and exponential of `libm`, so a sampling told the same simulations (with the same sensitivities, of the method `nuts`) samples the same chains to the bit, which the tests of `sbmlsim-petab` and `sbmlsim-wasm` check. The simulations of a page run on `engine.wasm`, and those of `Executor::sample` (and of python) on the native engine, whose doubles may differ in their last bits; an adaptive proposal carries such a difference on, so a native chain and the chain of a page part after some iterations, as samples of the same posterior. `sbmlsim-core petab problem.yaml --sample request.json --browser` samples with the simulations on `engine.wasm`, one after the other, and gives the chains of a page to the bit, which the tests of the JavaScript host compare with a page on the loader and on a pool. `request.json` is a request of `sample/1`:

```json
{"contract": "sample/1", "starts": [[0.5, 0.3]],
 "settings": {"method": "ensemble", "samples": 2000, "seed": 1}}
```

## Benchmark

The problem of [Boehm et al. 2014](references.md#boehm2014) (9 parameters, one experiment of 48 measurements, `testdata/petab/Boehm_JProteomeRes2014`), sampled from its best fit with 400 iterations of `seed` 11, `cov0` 1e-3 for the Metropolis chains and 20 walkers for the ensemble. Native is `sbmlsim-core petab --fit --sample` on the native engine on 20 threads, the page `problem.sample` of `petab.mjs` in Node 24 on the loader and on a pool of 4 workers, the best of three runs on one machine of 20 cores whose cores other jobs kept busy (a load of about 40):

| method | samples | evaluations | native | page, loader | page, pool of 4 |
|---|---|---|---|---|---|
| `adaptive_metropolis` | 400 | 228 | 0.09 s, 4494 samples/s | 0.28 s, 1437 samples/s | 0.54 s, 746 samples/s |
| `parallel_tempering` | 1600 | 860 | 0.20 s, 8040 samples/s | 0.96 s, 1671 samples/s | 1.20 s, 1330 samples/s |
| `adaptive_parallel_tempering` | 1600 | 640 | 0.15 s, 10526 samples/s | 0.65 s, 2464 samples/s | 0.96 s, 1663 samples/s |
| `ensemble` | 8000 | 6545 | 0.82 s, 9816 samples/s | 6.83 s, 1172 samples/s | 6.03 s, 1327 samples/s |

A proposal outside of the bounds is not simulated, so the evaluations are fewer than the samples. A page yields to its host after every batch, by `scheduler.yield` where a browser has it and else by a macrotask which no timer clamps (`setImmediate` in Node, a message to a `MessageChannel` of its own elsewhere). It yielded by a timeout of 0 before, which waits at least 1 ms in Node and 4 ms in a browser once timeouts nest, longer than the simulations of a batch of this problem: the page took 0.77 s on the loader for the adaptive Metropolis sampler, 2.28 s for the parallel tempering and 9.01 s for the ensemble. A batch of the Metropolis samplers is a point per chain, one to four simulations here, which a pool cannot spread much, and on a machine whose cores are all busy handing a batch to the workers costs more than it saves; the ten walkers of a half of the ensemble run next to each other. The chains of the page are the ones of `--browser` (which took 7.2 s for the ensemble, one simulation after the other on `engine.wasm` in wasmtime) to the bit, and those of the native engine part from them in the last bits, with the same burn-in and effective sample sizes to six digits.

The No-U-Turn sampler on the same problem from the same fit, `{"method": "nuts", "samples": 400, "seed": 11}` (4 chains, 500 iterations of adaptation each, the dense mass matrix), next to the ensemble of the table, natively on 20 threads in one run each on the same machine; the effective sample sizes and R-hat are the smallest and the largest of the 9 parameters:

| sampling | samples | evaluations | seconds | burn-in | ESS, smallest | R-hat, largest |
|---|---|---|---|---|---|---|
| `ensemble`, 20 walkers | 8000 | 6489 densities | 3.6 s | 401 (not converged) | 168 | 1.66 |
| `nuts`, 4 chains | 1600 | 97840 gradients | 130 s | 0 | 623 | 1.009 |
| `nuts`, 4 chains, `--parameter-jacobian` | 1600 | 103816 gradients | 46 s | 0 | 669 | 1.008 |

A chain takes 27 gradients per iteration, the adaptation included (trees of a depth near 5), and had one divergence in the 1600 samples, none with the analytic parameter Jacobian. The fit of this problem ends with two parameters at their bounds, which the data hold no closer than the bounds, so the Laplace approximation has no covariance there and the mass matrix starts at the unit matrix; the adaptation finds it from the draws. The 400 iterations of the ensemble are too few for it to pass its burn-in on this posterior, while the four chains of the No-U-Turn sampler agree (R-hat below 1.01) with an effective sample for every 2.6 samples, at 15 times the simulations, each with the sensitivities of 9 parameters. With the analytic `df/dp` the same sampling takes a third of the time; its chains are others in their last bits, since the sensitivities are integrated differently.

A single chain and four temperatures of 2000 iterations from the nominal values of the problem (the best fit of the benchmark collection), natively on 1 and 20 threads and in the page on the loader and on a pool of 8 workers, the best of three runs on the same machine, with the times of the page which yielded by a timeout in parentheses:

| sampling | evaluations, native and page | native, 1 thread | native, 20 threads | page, loader | page, pool of 8 |
|---|---|---|---|---|---|
| `adaptive_metropolis`, 1 chain | 1260, 1282 | 0.89 s | 0.86 s | 1.94 s (4.91 s) | 3.03 s (6.26 s) |
| `parallel_tempering`, 4 chains | 4451, 4458 | 2.83 s | 3.41 s | 6.61 s (12.17 s) | 6.15 s (9.82 s) |

The native engine and `engine.wasm` differ in the last bits of their simulations, so the chains of the native engine and of the page part and evaluate a few different points. These are the samplings of the [reasoning above](#in-a-page) why a chain is not run ahead: the single chain asks for one point at a time, which no thread and no worker beyond the first can take, and the tempering for four per iteration, which on this machine, its cores busy, neither 20 threads nor 8 workers ran faster than one after the other.

## Against pyPESTO

`scripts/mcmc_pypesto.py` samples the conversion problem of the live demo, without priors and with a normal prior on `k1` and a log-normal one on `k2`, with every method and with the samplers of pyPESTO 0.8.0 on the same posterior (their objective the negative log posterior of the same evaluation), and compares both with the mean and the standard deviation of the posterior by quadrature on a grid. `z` is the distance of the mean of the samples after the burn-in from the one of the posterior in Monte Carlo standard errors (the standard deviation over the square root of the effective sample size), the ratio the one of the standard deviations; 20000 iterations of the adaptive Metropolis chains, 10000 of the temperings with 4 chains and 3000 of the ensembles of 6 walkers:

| sampler | without priors: `z` of `k1`, `k2` | standard deviation / posterior | with priors: `z` of `k1`, `k2` | standard deviation / posterior |
|---|---|---|---|---|
| `adaptive_metropolis` | -0.97, -0.88 | 1.023, 1.013 | -0.46, -0.24 | 0.984, 0.987 |
| `parallel_tempering` | -0.52, 0.03 | 1.016, 1.011 | -1.21, -1.15 | 1.060, 1.042 |
| `adaptive_parallel_tempering` | -0.33, -0.40 | 1.026, 1.039 | 0.80, 0.35 | 1.034, 1.018 |
| `ensemble` | 1.07, 1.23 | 1.037, 1.029 | 1.67, 1.59 | 1.026, 1.004 |
| pyPESTO `AdaptiveMetropolisSampler` | 0.58, 0.24 | 0.994, 0.993 | -0.98, 0.47 | 1.000, 0.994 |
| pyPESTO `ParallelTemperingSampler` | -1.24, -1.01 | 1.024, 1.022 | -1.10, -1.96 | 0.994, 1.005 |
| pyPESTO `AdaptiveParallelTemperingSampler` | -1.05, -1.09 | 1.026, 1.038 | -0.43, -0.24 | 1.042, 1.062 |
| pyPESTO `EmceeSampler` | -0.66, -0.63 | 0.972, 0.995 | -0.52, 0.24 | 1.025, 1.009 |

Both sample the posterior to their Monte Carlo error; the chains of sbmlsim-core are the ones of their seed, those of pyPESTO, which draws from the global random state of numpy, differ from run to run. The log prior of an evaluation is the one of pyPESTO's `NegLogParameterPriors` on `log10` to 1e-13, the density of a prior at the value of its parameter without the Jacobian. The script is not part of CI, since pyPESTO and emcee are no dependencies of the repository.
