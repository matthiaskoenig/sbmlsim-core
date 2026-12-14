# PEtab in the browser

The [PEtab dashboard](https://matthiaskoenig.github.io/petab/) opens a [PEtab](https://petab.readthedocs.io) v2 problem in the page, links its tables to each other, fits it with the engine of sbmlsim-core and analyses the identifiability and the sensitivity of its parameters. Everything runs in the browser; your own problem never leaves the machine.

<iframe src="https://matthiaskoenig.github.io/petab/" title="PEtab dashboard" loading="lazy" style="width: 100%; height: 48rem; border: 1px solid var(--brand-rule);"></iframe>

[Open the dashboard on a page of its own](https://matthiaskoenig.github.io/petab/){ target="_blank" }

The dashboard is an app of its own, developed in [matthiaskoenig/petab](https://github.com/matthiaskoenig/petab), whose README describes what it does and how it is built. It runs a release of the [JavaScript host](javascript.md), the npm package `sbmlsim-core`: `compiler.wasm` compiles the models and plans the problem, `engine.wasm` simulates on a pool of workers, a fit is `PetabProblem.fit`, the analyses are [the analyses at a point](petab.md#analyses-at-a-point), and every figure is a [fit plot](fitplots.md) drawn by `plot.wasm`.

It opens the examples of its repository, your own problem, and the problems of the [PEtab benchmark collection](petab.md#the-petab-benchmark-collection) with their outcome in the tests of `crates/petab`.
