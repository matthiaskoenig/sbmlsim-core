# References

The publications of the methods, standards and libraries the pages describe, grouped by topic. The pages cite them by author and year, linked to the entries below. [How to cite](index.md#how-to-cite) names what to cite when you use sbmlsim-core.

## Model formats and standards

The SBML of the models ([Compiling](compiling.md), [Semantics](semantics.md)), its package comp ([composed models](compiling.md#composed-models)) and the test suite of the engine ([Test suite](testsuite.md)).

- <a id="hucka2003"></a>Hucka M, Finney A, Sauro HM, et al. The systems biology markup language (SBML): a medium for representation and exchange of biochemical network models. *Bioinformatics* 19(4), 524-531 (2003). [doi:10.1093/bioinformatics/btg015](https://doi.org/10.1093/bioinformatics/btg015)
- <a id="hucka2019"></a>Hucka M, Bergmann FT, Chaouiya C, et al. The Systems Biology Markup Language (SBML): Language Specification for Level 3 Version 2 Core Release 2. *Journal of Integrative Bioinformatics* 16(2), 20190021 (2019). [doi:10.1515/jib-2019-0021](https://doi.org/10.1515/jib-2019-0021)
- <a id="keating2020"></a>Keating SM, Waltemath D, König M, et al. SBML Level 3: an extensible format for the exchange and reuse of biological models. *Molecular Systems Biology* 16(8), e9110 (2020). [doi:10.15252/msb.20199110](https://doi.org/10.15252/msb.20199110)
- <a id="smith2015"></a>Smith LP, Hucka M, Hoops S, et al. SBML Level 3 package: Hierarchical Model Composition, Version 1 Release 3. *Journal of Integrative Bioinformatics* 12(2), 603-659 (2015). [doi:10.1515/jib-2015-268](https://doi.org/10.1515/jib-2015-268)
- <a id="sbmltestsuite"></a>The SBML Test Suite (software). [github.com/sbmlteam/sbml-test-suite](https://github.com/sbmlteam/sbml-test-suite)

## Numerical integration and linear algebra

The integrators CVODES and IDA of SUNDIALS ([Simulating](simulating.md)), the sparse direct solver of `crates/sparse-lu` and its ordering, the Krylov solver, and the Rosenbrock method of the Rust integrator ([Rust](rust.md)).

- <a id="hindmarsh2005"></a>Hindmarsh AC, Brown PN, Grant KE, et al. SUNDIALS: Suite of nonlinear and differential/algebraic equation solvers. *ACM Transactions on Mathematical Software* 31(3), 363-396 (2005). [doi:10.1145/1089014.1089020](https://doi.org/10.1145/1089014.1089020)
- <a id="serban2005"></a>Serban R, Hindmarsh AC. CVODES: The Sensitivity-Enabled ODE Solver in SUNDIALS. In: *Proceedings of the ASME 2005 International Design Engineering Technical Conferences, Volume 6: 5th International Conference on Multibody Systems, Nonlinear Dynamics, and Control*. ASME, 257-269 (2005). [doi:10.1115/detc2005-85597](https://doi.org/10.1115/detc2005-85597)
- <a id="gardner2022"></a>Gardner DJ, Reynolds DR, Woodward CS, Balos CJ. Enabling New Flexibility in the SUNDIALS Suite of Nonlinear and Differential/Algebraic Equation Solvers. *ACM Transactions on Mathematical Software* 48(3), 1-24 (2022). [doi:10.1145/3539801](https://doi.org/10.1145/3539801)
- <a id="davis2010"></a>Davis TA, Palamadai Natarajan E. Algorithm 907: KLU, a direct sparse solver for circuit simulation problems. *ACM Transactions on Mathematical Software* 37(3), 1-17 (2010). [doi:10.1145/1824801.1824814](https://doi.org/10.1145/1824801.1824814)
- <a id="gilbert1988"></a>Gilbert JR, Peierls T. Sparse Partial Pivoting in Time Proportional to Arithmetic Operations. *SIAM Journal on Scientific and Statistical Computing* 9(5), 862-874 (1988). [doi:10.1137/0909058](https://doi.org/10.1137/0909058)
- <a id="duff1981"></a>Duff IS. On Algorithms for Obtaining a Maximum Transversal. *ACM Transactions on Mathematical Software* 7(3), 315-330 (1981). [doi:10.1145/355958.355963](https://doi.org/10.1145/355958.355963)
- <a id="tarjan1972"></a>Tarjan R. Depth-First Search and Linear Graph Algorithms. *SIAM Journal on Computing* 1(2), 146-160 (1972). [doi:10.1137/0201010](https://doi.org/10.1137/0201010)
- <a id="amestoy1996"></a>Amestoy PR, Davis TA, Duff IS. An Approximate Minimum Degree Ordering Algorithm. *SIAM Journal on Matrix Analysis and Applications* 17(4), 886-905 (1996). [doi:10.1137/s0895479894278952](https://doi.org/10.1137/s0895479894278952)
- <a id="amestoy2004"></a>Amestoy PR, Davis TA, Duff IS. Algorithm 837: AMD, an approximate minimum degree ordering algorithm. *ACM Transactions on Mathematical Software* 30(3), 381-388 (2004). [doi:10.1145/1024074.1024081](https://doi.org/10.1145/1024074.1024081)
- <a id="saad1986"></a>Saad Y, Schultz MH. GMRES: A Generalized Minimal Residual Algorithm for Solving Nonsymmetric Linear Systems. *SIAM Journal on Scientific and Statistical Computing* 7(3), 856-869 (1986). [doi:10.1137/0907058](https://doi.org/10.1137/0907058)
- <a id="sandu1997"></a>Sandu A, Verwer JG, Blom JG, Spee EJ, Carmichael GR, Potra FA. Benchmarking stiff ode solvers for atmospheric chemistry problems II: Rosenbrock solvers. *Atmospheric Environment* 31(20), 3459-3472 (1997). [doi:10.1016/s1352-2310(97)83212-8](https://doi.org/10.1016/s1352-2310(97)83212-8)
- <a id="hairer1996"></a>Hairer E, Wanner G. *Solving Ordinary Differential Equations II*. Springer Series in Computational Mathematics. Springer, Berlin, Heidelberg (1996). [doi:10.1007/978-3-642-05221-7](https://doi.org/10.1007/978-3-642-05221-7)

## Stochastic simulation

The stochastic simulation algorithm of the engine ([Stochastic simulation](stochastic.md)).

- <a id="gillespie1977"></a>Gillespie DT. Exact stochastic simulation of coupled chemical reactions. *The Journal of Physical Chemistry* 81(25), 2340-2361 (1977). [doi:10.1021/j100540a008](https://doi.org/10.1021/j100540a008)
- <a id="vankampen2007"></a>van Kampen NG. *Stochastic Processes in Physics and Chemistry*, 3rd edition. North-Holland Personal Library. Elsevier, Amsterdam (2007). Chapter X, the expansion of the master equation in the system size.

## Optimization

The optimizers of a fit ([Fitting](fitting.md#the-optimizer), [PEtab](petab.md#the-fit)): the trust region reflective of scipy and its subproblems, the differential evolution, and the optimizers of basin.

- <a id="coleman1994"></a>Coleman TF, Li Y. On the convergence of interior-reflective Newton methods for nonlinear minimization subject to bounds. *Mathematical Programming* 67(1-3), 189-224 (1994). [doi:10.1007/bf01582221](https://doi.org/10.1007/bf01582221)
- <a id="coleman1996"></a>Coleman TF, Li Y. An Interior Trust Region Approach for Nonlinear Minimization Subject to Bounds. *SIAM Journal on Optimization* 6(2), 418-445 (1996). [doi:10.1137/0806023](https://doi.org/10.1137/0806023)
- <a id="branch1999"></a>Branch MA, Coleman TF, Li Y. A Subspace, Interior, and Conjugate Gradient Method for Large-Scale Bound-Constrained Minimization Problems. *SIAM Journal on Scientific Computing* 21(1), 1-23 (1999). [doi:10.1137/s1064827595289108](https://doi.org/10.1137/s1064827595289108)
- <a id="byrd1988"></a>Byrd RH, Schnabel RB, Shultz GA. Approximate solution of the trust region problem by minimization over two-dimensional subspaces. *Mathematical Programming* 40(1-3), 247-263 (1988). [doi:10.1007/bf01580735](https://doi.org/10.1007/bf01580735)
- <a id="frohlich2022"></a>Fröhlich F, Sorger PK. Fides: Reliable trust-region optimization for parameter estimation of ordinary differential equation models. *PLOS Computational Biology* 18(7), e1010322 (2022). [doi:10.1371/journal.pcbi.1010322](https://doi.org/10.1371/journal.pcbi.1010322)
- <a id="levenberg1944"></a>Levenberg K. A method for the solution of certain non-linear problems in least squares. *Quarterly of Applied Mathematics* 2(2), 164-168 (1944). [doi:10.1090/qam/10666](https://doi.org/10.1090/qam/10666)
- <a id="marquardt1963"></a>Marquardt DW. An Algorithm for Least-Squares Estimation of Nonlinear Parameters. *Journal of the Society for Industrial and Applied Mathematics* 11(2), 431-441 (1963). [doi:10.1137/0111030](https://doi.org/10.1137/0111030)
- <a id="more1978"></a>Moré JJ. The Levenberg-Marquardt algorithm: Implementation and theory. In: *Numerical Analysis*. Lecture Notes in Mathematics. Springer, Berlin, Heidelberg, 105-116 (1978). [doi:10.1007/bfb0067700](https://doi.org/10.1007/bfb0067700)
- <a id="byrd1995"></a>Byrd RH, Lu P, Nocedal J, Zhu C. A Limited Memory Algorithm for Bound Constrained Optimization. *SIAM Journal on Scientific Computing* 16(5), 1190-1208 (1995). [doi:10.1137/0916069](https://doi.org/10.1137/0916069)
- <a id="zhu1997"></a>Zhu C, Byrd RH, Lu P, Nocedal J. Algorithm 778: L-BFGS-B: Fortran subroutines for large-scale bound-constrained optimization. *ACM Transactions on Mathematical Software* 23(4), 550-560 (1997). [doi:10.1145/279232.279236](https://doi.org/10.1145/279232.279236)
- <a id="nash1984"></a>Nash SG. Newton-Type Minimization via the Lanczos Method. *SIAM Journal on Numerical Analysis* 21(4), 770-788 (1984). [doi:10.1137/0721052](https://doi.org/10.1137/0721052)
- <a id="powell1994"></a>Powell MJD. A Direct Search Optimization Method That Models the Objective and Constraint Functions by Linear Interpolation. In: *Advances in Optimization and Numerical Analysis*. Springer, Dordrecht, 51-67 (1994). [doi:10.1007/978-94-015-8330-5_4](https://doi.org/10.1007/978-94-015-8330-5_4)
- <a id="nelder1965"></a>Nelder JA, Mead R. A Simplex Method for Function Minimization. *The Computer Journal* 7(4), 308-313 (1965). [doi:10.1093/comjnl/7.4.308](https://doi.org/10.1093/comjnl/7.4.308)
- <a id="gao2012"></a>Gao F, Han L. Implementing the Nelder-Mead simplex algorithm with adaptive parameters. *Computational Optimization and Applications* 51(1), 259-277 (2012). [doi:10.1007/s10589-010-9329-3](https://doi.org/10.1007/s10589-010-9329-3)
- <a id="audet2006"></a>Audet C, Dennis JE. Mesh Adaptive Direct Search Algorithms for Constrained Optimization. *SIAM Journal on Optimization* 17(1), 188-217 (2006). [doi:10.1137/040603371](https://doi.org/10.1137/040603371)
- <a id="abramson2009"></a>Abramson MA, Audet C, Dennis JE, Le Digabel S. OrthoMADS: A Deterministic MADS Instance with Orthogonal Directions. *SIAM Journal on Optimization* 20(2), 948-966 (2009). [doi:10.1137/080716980](https://doi.org/10.1137/080716980)
- <a id="hansen2001"></a>Hansen N, Ostermeier A. Completely Derandomized Self-Adaptation in Evolution Strategies. *Evolutionary Computation* 9(2), 159-195 (2001). [doi:10.1162/106365601750190398](https://doi.org/10.1162/106365601750190398)
- <a id="kennedy1995"></a>Kennedy J, Eberhart R. Particle swarm optimization. In: *Proceedings of ICNN'95 - International Conference on Neural Networks*, vol. 4. IEEE, 1942-1948 (1995). [doi:10.1109/icnn.1995.488968](https://doi.org/10.1109/icnn.1995.488968)
- <a id="jones1993"></a>Jones DR, Perttunen CD, Stuckman BE. Lipschitzian optimization without the Lipschitz constant. *Journal of Optimization Theory and Applications* 79(1), 157-181 (1993). [doi:10.1007/bf00941892](https://doi.org/10.1007/bf00941892)
- <a id="luersen2004"></a>Luersen MA, Le Riche R. Globalized Nelder-Mead method for engineering optimization. *Computers & Structures* 82(23-26), 2251-2260 (2004). [doi:10.1016/j.compstruc.2004.03.072](https://doi.org/10.1016/j.compstruc.2004.03.072)
- <a id="storn1997"></a>Storn R, Price K. Differential Evolution - A Simple and Efficient Heuristic for global Optimization over Continuous Spaces. *Journal of Global Optimization* 11(4), 341-359 (1997). [doi:10.1023/a:1008202821328](https://doi.org/10.1023/a:1008202821328)

## Parameter estimation and PEtab

The format of the problems ([PEtab](petab.md)) and the hierarchical optimization of offsets, scaling factors and noise parameters ([hierarchical optimization](petab.md#hierarchical-optimization)).

- <a id="schmiester2021"></a>Schmiester L, Schälte Y, Bergmann FT, et al. PEtab - Interoperable specification of parameter estimation problems in systems biology. *PLOS Computational Biology* 17(1), e1008646 (2021). [doi:10.1371/journal.pcbi.1008646](https://doi.org/10.1371/journal.pcbi.1008646)
- <a id="pathirana2026a"></a>Pathirana D, Fröhlich F, Persson S, et al. The parameter estimation tables (PEtab) format version 2. *Journal of Integrative Bioinformatics* 23(1), 20260004 (2026). [doi:10.1515/jib-2026-0004](https://doi.org/10.1515/jib-2026-0004)
- <a id="loos2018"></a>Loos C, Krause S, Hasenauer J. Hierarchical optimization for the efficient parametrization of ODE models. *Bioinformatics* 34(24), 4266-4273 (2018). [doi:10.1093/bioinformatics/bty514](https://doi.org/10.1093/bioinformatics/bty514)
- <a id="schmiester2020"></a>Schmiester L, Schälte Y, Fröhlich F, Hasenauer J, Weindl D. Efficient parameterization of large-scale dynamic models based on relative measurements. *Bioinformatics* 36(2), 594-602 (2020). [doi:10.1093/bioinformatics/btz581](https://doi.org/10.1093/bioinformatics/btz581)

## Uncertainty and identifiability

The profile likelihood ([Fitting](fitting.md#the-identifiability)), the correlations of the draws ([Statistics](stats.md), [Sampling](sampling.md)), the adaptive number of draws of a propagation ([Uncertainty](uncertainty.md)) and the metrics of a fit ([Statistics](stats.md#the-metrics-of-a-fit)).

- <a id="raue2009"></a>Raue A, Kreutz C, Maiwald T, et al. Structural and practical identifiability analysis of partially observed dynamical models by exploiting the profile likelihood. *Bioinformatics* 25(15), 1923-1929 (2009). [doi:10.1093/bioinformatics/btp358](https://doi.org/10.1093/bioinformatics/btp358)
- <a id="higham2002"></a>Higham NJ. Computing the nearest correlation matrix - a problem from finance. *IMA Journal of Numerical Analysis* 22(3), 329-343 (2002). [doi:10.1093/imanum/22.3.329](https://doi.org/10.1093/imanum/22.3.329)
- <a id="iman1982"></a>Iman RL, Conover WJ. A distribution-free approach to inducing rank correlation among input variables. *Communications in Statistics - Simulation and Computation* 11(3), 311-334 (1982). [doi:10.1080/03610918208812265](https://doi.org/10.1080/03610918208812265)
- <a id="jcgm2008"></a>Joint Committee for Guides in Metrology. JCGM 101:2008. Evaluation of measurement data - Supplement 1 to the "Guide to the expression of uncertainty in measurement" - Propagation of distributions using a Monte Carlo method. Bureau International des Poids et Mesures (2008). [doi:10.59161/JCGM101-2008](https://doi.org/10.59161/JCGM101-2008)
- <a id="bland1999"></a>Bland JM, Altman DG. Measuring agreement in method comparison studies. *Statistical Methods in Medical Research* 8(2), 135-160 (1999). [doi:10.1177/096228029900800204](https://doi.org/10.1177/096228029900800204)
- <a id="guest2011"></a>Guest EJ, Aarons L, Houston JB, Rostami-Hodjegan A, Galetin A. Critique of the Two-Fold Measure of Prediction Success for Ratios: Application for the Assessment of Drug-Drug Interactions. *Drug Metabolism and Disposition* 39(2), 170-173 (2011). [doi:10.1124/dmd.110.036103](https://doi.org/10.1124/dmd.110.036103)

## Sampling

The samplers and diagnostics of [Posterior sampling](mcmc.md).

- <a id="haario2001"></a>Haario H, Saksman E, Tamminen J. An Adaptive Metropolis Algorithm. *Bernoulli* 7(2), 223-242 (2001). [doi:10.2307/3318737](https://doi.org/10.2307/3318737)
- <a id="andrieu2008"></a>Andrieu C, Thoms J. A tutorial on adaptive MCMC. *Statistics and Computing* 18(4), 343-373 (2008). [doi:10.1007/s11222-008-9110-y](https://doi.org/10.1007/s11222-008-9110-y)
- <a id="vousden2016"></a>Vousden WD, Farr WM, Mandel I. Dynamic temperature selection for parallel tempering in Markov chain Monte Carlo simulations. *Monthly Notices of the Royal Astronomical Society* 455(2), 1919-1937 (2016). [doi:10.1093/mnras/stv2422](https://doi.org/10.1093/mnras/stv2422)
- <a id="xie2011"></a>Xie W, Lewis PO, Fan Y, Kuo L, Chen M-H. Improving Marginal Likelihood Estimation for Bayesian Phylogenetic Model Selection. *Systematic Biology* 60(2), 150-160 (2011). [doi:10.1093/sysbio/syq085](https://doi.org/10.1093/sysbio/syq085)
- <a id="goodman2010"></a>Goodman J, Weare J. Ensemble samplers with affine invariance. *Communications in Applied Mathematics and Computational Science* 5(1), 65-80 (2010). [doi:10.2140/camcos.2010.5.65](https://doi.org/10.2140/camcos.2010.5.65)
- <a id="foremanmackey2013"></a>Foreman-Mackey D, Hogg DW, Lang D, Goodman J. emcee: The MCMC Hammer. *Publications of the Astronomical Society of the Pacific* 125(925), 306-312 (2013). [doi:10.1086/670067](https://doi.org/10.1086/670067)
- <a id="ballnus2017"></a>Ballnus B, Hug S, Hatz K, Görlitz L, Hasenauer J, Theis FJ. Comprehensive benchmarking of Markov chain Monte Carlo methods for dynamical systems. *BMC Systems Biology* 11, 63 (2017). [doi:10.1186/s12918-017-0433-1](https://doi.org/10.1186/s12918-017-0433-1)
- <a id="geweke1992"></a>Geweke J. Evaluating the Accuracy of Sampling-Based Approaches to the Calculation of Posterior Moments. In: *Bayesian Statistics 4*. Oxford University Press, 169-193 (1992). [doi:10.1093/oso/9780198522669.003.0010](https://doi.org/10.1093/oso/9780198522669.003.0010)
- <a id="sokal1997"></a>Sokal A. Monte Carlo Methods in Statistical Mechanics: Foundations and New Algorithms. In: *Functional Integration*. NATO ASI Series. Springer, Boston, 131-192 (1997). [doi:10.1007/978-1-4899-0319-8_6](https://doi.org/10.1007/978-1-4899-0319-8_6)
- <a id="vehtari2021"></a>Vehtari A, Gelman A, Simpson D, Carpenter B, Bürkner PC. Rank-Normalization, Folding, and Localization: An Improved R-hat for Assessing Convergence of MCMC (with Discussion). *Bayesian Analysis* 16(2), 667-718 (2021). [doi:10.1214/20-BA1221](https://doi.org/10.1214/20-BA1221)
- <a id="hoffman2014"></a>Hoffman MD, Gelman A. The No-U-Turn Sampler: Adaptively Setting Path Lengths in Hamiltonian Monte Carlo. *Journal of Machine Learning Research* 15(47), 1593-1623 (2014). [jmlr.org/papers/v15/hoffman14a.html](https://jmlr.org/papers/v15/hoffman14a.html)
- <a id="betancourt2017"></a>Betancourt M. A Conceptual Introduction to Hamiltonian Monte Carlo. arXiv:1701.02434 (2017). [doi:10.48550/arXiv.1701.02434](https://doi.org/10.48550/arXiv.1701.02434)
- <a id="carpenter2017"></a>Carpenter B, Gelman A, Hoffman MD, et al. Stan: A Probabilistic Programming Language. *Journal of Statistical Software* 76(1), 1-32 (2017). [doi:10.18637/jss.v076.i01](https://doi.org/10.18637/jss.v076.i01)
- <a id="phan2019"></a>Phan D, Pradhan N, Jankowiak M. Composable Effects for Flexible and Accelerated Probabilistic Programming in NumPyro. arXiv:1912.11554 (2019). [doi:10.48550/arXiv.1912.11554](https://doi.org/10.48550/arXiv.1912.11554)
- <a id="brockwell2006"></a>Brockwell AE. Parallel Markov chain Monte Carlo Simulation by Pre-Fetching. *Journal of Computational and Graphical Statistics* 15(1), 246-261 (2006). [doi:10.1198/106186006x100579](https://doi.org/10.1198/106186006x100579)

## Sensitivity analysis

The designs and estimators of [Sensitivity analysis](sensitivity.md), its classification and the polynomial chaos expansion.

- <a id="sobol1967"></a>Sobol' IM. On the distribution of points in a cube and the approximate evaluation of integrals. *USSR Computational Mathematics and Mathematical Physics* 7(4), 86-112 (1967). [doi:10.1016/0041-5553(67)90144-9](https://doi.org/10.1016/0041-5553(67)90144-9)
- <a id="joe2008"></a>Joe S, Kuo FY. Constructing Sobol Sequences with Better Two-Dimensional Projections. *SIAM Journal on Scientific Computing* 30(5), 2635-2654 (2008). [doi:10.1137/070709359](https://doi.org/10.1137/070709359)
- <a id="sobol2001"></a>Sobol' IM. Global sensitivity indices for nonlinear mathematical models and their Monte Carlo estimates. *Mathematics and Computers in Simulation* 55(1-3), 271-280 (2001). [doi:10.1016/s0378-4754(00)00270-6](https://doi.org/10.1016/s0378-4754(00)00270-6)
- <a id="saltelli2002"></a>Saltelli A. Making best use of model evaluations to compute sensitivity indices. *Computer Physics Communications* 145(2), 280-297 (2002). [doi:10.1016/s0010-4655(02)00280-1](https://doi.org/10.1016/s0010-4655(02)00280-1)
- <a id="saltelli2010"></a>Saltelli A, Annoni P, Azzini I, Campolongo F, Ratto M, Tarantola S. Variance based sensitivity analysis of model output. Design and estimator for the total sensitivity index. *Computer Physics Communications* 181(2), 259-270 (2010). [doi:10.1016/j.cpc.2009.09.018](https://doi.org/10.1016/j.cpc.2009.09.018)
- <a id="saltelli1999"></a>Saltelli A, Tarantola S, Chan KPS. A Quantitative Model-Independent Method for Global Sensitivity Analysis of Model Output. *Technometrics* 41(1), 39-56 (1999). [doi:10.1080/00401706.1999.10485594](https://doi.org/10.1080/00401706.1999.10485594)
- <a id="morris1991"></a>Morris MD. Factorial Sampling Plans for Preliminary Computational Experiments. *Technometrics* 33(2), 161-174 (1991). [doi:10.1080/00401706.1991.10484804](https://doi.org/10.1080/00401706.1991.10484804)
- <a id="campolongo2007"></a>Campolongo F, Cariboni J, Saltelli A. An effective screening design for sensitivity analysis of large models. *Environmental Modelling & Software* 22(10), 1509-1518 (2007). [doi:10.1016/j.envsoft.2006.10.004](https://doi.org/10.1016/j.envsoft.2006.10.004)
- <a id="ipcs2010"></a>International Programme on Chemical Safety. Characterization and application of physiologically based pharmacokinetic models in risk assessment. IPCS Harmonization Project Document No. 9. World Health Organization, Geneva (2010). ISBN 978-92-4-150090-6. [iris.who.int/handle/10665/44495](https://iris.who.int/handle/10665/44495)
- <a id="sudret2008"></a>Sudret B. Global sensitivity analysis using polynomial chaos expansions. *Reliability Engineering & System Safety* 93(7), 964-979 (2008). [doi:10.1016/j.ress.2007.04.002](https://doi.org/10.1016/j.ress.2007.04.002)
- <a id="blatman2010"></a>Blatman G, Sudret B. An adaptive algorithm to build up sparse polynomial chaos expansions for stochastic finite element analysis. *Probabilistic Engineering Mechanics* 25(2), 183-197 (2010). [doi:10.1016/j.probengmech.2009.10.003](https://doi.org/10.1016/j.probengmech.2009.10.003)

## Model selection

The criteria and the searches of [Model selection](selection.md).

- <a id="akaike1974"></a>Akaike H. A new look at the statistical model identification. *IEEE Transactions on Automatic Control* 19(6), 716-723 (1974). [doi:10.1109/tac.1974.1100705](https://doi.org/10.1109/tac.1974.1100705)
- <a id="schwarz1978"></a>Schwarz G. Estimating the Dimension of a Model. *The Annals of Statistics* 6(2), 461-464 (1978). [doi:10.1214/aos/1176344136](https://doi.org/10.1214/aos/1176344136)
- <a id="hurvich1989"></a>Hurvich CM, Tsai CL. Regression and time series model selection in small samples. *Biometrika* 76(2), 297-307 (1989). [doi:10.1093/biomet/76.2.297](https://doi.org/10.1093/biomet/76.2.297)
- <a id="pathirana2026b"></a>Pathirana D, Bergmann FT, Doresic D, et al. PEtab Select: Specification standard and supporting software for automated model selection. *PLOS Computational Biology* 22(9), e1014774 (2026). [doi:10.1371/journal.pcbi.1014774](https://doi.org/10.1371/journal.pcbi.1014774)
- <a id="gabel2019"></a>Gabel M, Hohl T, Imle A, Fackler OT, Graw F. FAMoS: A Flexible and dynamic Algorithm for Model Selection to analyse complex systems dynamics. *PLOS Computational Biology* 15(8), e1007230 (2019). [doi:10.1371/journal.pcbi.1007230](https://doi.org/10.1371/journal.pcbi.1007230)

## Benchmark problems

The problems of the tests and the measurements of [PEtab](petab.md), [Fitting](fitting.md), [Posterior sampling](mcmc.md) and [Model selection](selection.md).

- <a id="hass2019"></a>Hass H, Loos C, Raimúndez-Álvarez E, Timmer J, Hasenauer J, Kreutz C. Benchmark problems for dynamic modeling of intracellular processes. *Bioinformatics* 35(17), 3073-3082 (2019). [doi:10.1093/bioinformatics/btz020](https://doi.org/10.1093/bioinformatics/btz020)
- <a id="boehm2014"></a>Boehm ME, Adlung L, Schilling M, Roth S, Klingmüller U, Lehmann WD. Identification of Isoform-Specific Dynamics in Phosphorylation-Dependent STAT5 Dimerization by Quantitative Mass Spectrometry and Mathematical Modeling. *Journal of Proteome Research* 13(12), 5685-5694 (2014). [doi:10.1021/pr5006923](https://doi.org/10.1021/pr5006923)
- <a id="fujita2010"></a>Fujita KA, Toyoshima Y, Uda S, Ozaki Y-i, Kubota H, Kuroda S. Decoupling of Receptor and Downstream Signals in the Akt Pathway by Its Low-Pass Filter Characteristics. *Science Signaling* 3(132), ra56 (2010). [doi:10.1126/scisignal.2000810](https://doi.org/10.1126/scisignal.2000810)
- <a id="blasi2016"></a>Blasi T, Feller C, Feigelman J, et al. Combinatorial Histone Acetylation Patterns Are Generated by Motif-Specific Reactions. *Cell Systems* 2(1), 49-58 (2016). [doi:10.1016/j.cels.2016.01.002](https://doi.org/10.1016/j.cels.2016.01.002)
- <a id="petabtestsuite"></a>The PEtab test suite (software). [github.com/PEtab-dev/petab_test_suite](https://github.com/PEtab-dev/petab_test_suite)

## Software

The libraries sbmlsim-core runs on, follows or is compared with.

- <a id="sbmlsim"></a>König M. sbmlsim: SBML simulation made easy (software). [github.com/matthiaskoenig/sbmlsim](https://github.com/matthiaskoenig/sbmlsim), [doi:10.5281/zenodo.3597770](https://doi.org/10.5281/zenodo.3597770)
- <a id="somogyi2015"></a>Somogyi ET, Bouteiller J-M, Glazier JA, et al. libRoadRunner: a high performance SBML simulation and analysis library. *Bioinformatics* 31(20), 3315-3321 (2015). [doi:10.1093/bioinformatics/btv363](https://doi.org/10.1093/bioinformatics/btv363)
- <a id="welsh2023"></a>Welsh C, Xu J, Smith L, König M, Choi K, Sauro HM. libRoadRunner 2.0: a high performance SBML simulation and analysis library. *Bioinformatics* 39(1), btac770 (2023). [doi:10.1093/bioinformatics/btac770](https://doi.org/10.1093/bioinformatics/btac770)
- <a id="virtanen2020"></a>Virtanen P, Gommers R, Oliphant TE, et al. SciPy 1.0: fundamental algorithms for scientific computing in Python. *Nature Methods* 17(3), 261-272 (2020). [doi:10.1038/s41592-019-0686-2](https://doi.org/10.1038/s41592-019-0686-2)
- <a id="larsson2026"></a>Larsson J. Basin: Efficient and extensible numerical optimization in Rust. arXiv:2608.11279 (2026). [doi:10.48550/arXiv.2608.11279](https://doi.org/10.48550/arXiv.2608.11279)
- <a id="basin"></a>Larsson J. basin: numerical optimization in Rust, version [4.2.1](https://github.com/jolars/basin/releases/tag/v4.2.1) (software, 2026). [github.com/jolars/basin](https://github.com/jolars/basin), all releases archived at [doi:10.5281/zenodo.20610944](https://doi.org/10.5281/zenodo.20610944)
- <a id="schalte2023"></a>Schälte Y, Fröhlich F, Jost PJ, et al. pyPESTO: a modular and scalable tool for parameter estimation for dynamic models. *Bioinformatics* 39(11), btad711 (2023). [doi:10.1093/bioinformatics/btad711](https://doi.org/10.1093/bioinformatics/btad711)
- <a id="frohlich2021"></a>Fröhlich F, Weindl D, Schälte Y, et al. AMICI: high-performance sensitivity analysis for large ordinary differential equation models. *Bioinformatics* 37(20), 3676-3677 (2021). [doi:10.1093/bioinformatics/btab227](https://doi.org/10.1093/bioinformatics/btab227)
- <a id="herman2017"></a>Herman J, Usher W. SALib: An open-source Python library for Sensitivity Analysis. *Journal of Open Source Software* 2(9), 97 (2017). [doi:10.21105/joss.00097](https://doi.org/10.21105/joss.00097)
- <a id="iwanaga2022"></a>Iwanaga T, Usher W, Herman J. Toward SALib 2.0: Advancing the accessibility and interpretability of global sensitivity analyses. *Socio-Environmental Systems Modelling* 4, 18155 (2022). [doi:10.18174/sesmo.18155](https://doi.org/10.18174/sesmo.18155)
- <a id="hoops2006"></a>Hoops S, Sahle S, Gauges R, et al. COPASI - a COmplex PAthway SImulator. *Bioinformatics* 22(24), 3067-3074 (2006). [doi:10.1093/bioinformatics/btl485](https://doi.org/10.1093/bioinformatics/btl485)
- <a id="bornstein2008"></a>Bornstein BJ, Keating SM, Jouraku A, Hucka M. LibSBML: an API Library for SBML. *Bioinformatics* 24(6), 880-881 (2008). [doi:10.1093/bioinformatics/btn051](https://doi.org/10.1093/bioinformatics/btn051)
- <a id="wasmtime"></a>Bytecode Alliance. Wasmtime, version 52.0.1 (software). [github.com/bytecodealliance/wasmtime](https://github.com/bytecodealliance/wasmtime)
