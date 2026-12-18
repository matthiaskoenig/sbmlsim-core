//! Autonomous neural ODEs. The batch shares one time grid. All RK4 stages
//! stay on the selected device, including the graph for reverse-mode training.
use super::{Error, Network, Tensor, gradients, prepared, read};

/// Mean squared error and its gradients in the original input layouts.
#[derive(Debug)]
pub struct OdeLoss {
    pub loss: f64,
    pub initial: Vec<f64>,
    pub weights: Vec<f64>,
}

impl Network {
    /// Solve dx/dt = NN(x) by classical RK4. Output is [time, batch, state],
    /// including the initial batch at times[0].
    pub fn integrate(
        &self,
        initial: &[f64],
        times: &[f64],
        weights: &[f64],
        substeps: usize,
    ) -> Result<Vec<f64>, Error> {
        let batch = self.ode_batch(initial, times, weights, substeps)?;
        let x = self.tensor(initial, batch);
        read(self.trajectory(x, times, &self.parameters(weights), substeps))
    }

    /// Differentiate the discrete RK4 solution's MSE against targets in
    /// [time, batch, state] order. The reverse-mode tape grows with step count.
    pub fn ode_loss_and_grad(
        &self,
        initial: &[f64],
        times: &[f64],
        targets: &[f64],
        weights: &[f64],
        substeps: usize,
    ) -> Result<OdeLoss, Error> {
        let batch = self.ode_batch(initial, times, weights, substeps)?;
        let expected = times.len() * initial.len();
        if targets.len() != expected {
            return Err(Error::Length {
                field: "target",
                expected,
                actual: targets.len(),
            });
        }
        let x = self.tensor(initial, batch).autodiff().require_grad();
        let params: Vec<_> = self
            .parameters(weights)
            .into_iter()
            .map(|p| p.autodiff().require_grad())
            .collect();
        let predicted = self.trajectory(x.clone(), times, &params, substeps);
        let target = self.tensor(targets, times.len() * batch).autodiff();
        let loss = (predicted - target).square().mean();
        let value = read(loss.clone().inner())?[0];
        let (initial, weights) = gradients(loss, x, params, self.count)?;
        Ok(OdeLoss {
            loss: value,
            initial,
            weights,
        })
    }

    fn ode_batch(
        &self,
        initial: &[f64],
        times: &[f64],
        weights: &[f64],
        substeps: usize,
    ) -> Result<usize, Error> {
        if self.layers.last().unwrap().output_size != self.width {
            return Err(Error::StateWidth);
        }
        if times.len() < 2
            || substeps == 0
            || times.windows(2).any(|t| {
                let h = (t[1] - t[0]) / substeps as f64;
                !h.is_finite() || h <= 0.
            })
        {
            return Err(Error::TimeGrid);
        }
        initial
            .len()
            .checked_mul(times.len())
            .ok_or(Error::Dimensions)?;
        self.validate(initial, weights)
    }

    fn trajectory(
        &self,
        mut x: Tensor<2>,
        times: &[f64],
        params: &[Tensor<2>],
        substeps: usize,
    ) -> Tensor<2> {
        let prepared = prepared(params);
        let rhs = |state| self.evaluate(state, &prepared);
        let mut samples = Vec::with_capacity(times.len());
        samples.push(x.clone());
        for t in times.windows(2) {
            let h = (t[1] - t[0]) / substeps as f64;
            for _ in 0..substeps {
                let k1 = rhs(x.clone());
                let k2 = rhs(x.clone() + k1.clone() * (h / 2.));
                let k3 = rhs(x.clone() + k2.clone() * (h / 2.));
                let k4 = rhs(x.clone() + k3.clone() * h);
                x = x + (k1 + (k2 + k3) * 2. + k4) * (h / 6.);
            }
            samples.push(x.clone());
        }
        Tensor::cat(samples, 0)
    }
}
