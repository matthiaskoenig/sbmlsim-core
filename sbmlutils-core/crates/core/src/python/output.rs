//! Construct Python values at the point where the decoder finishes each element.
//! No Python object escapes a failed projection through the returned model.
use super::{core, failure};
use core::decode::Projection;
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList};
use std::cell::RefCell;

pub(super) struct Output<'py> {
    py: Python<'py>,
    constructors: Option<Bound<'py, PyDict>>,
    exception: RefCell<Option<PyErr>>,
}

impl<'py> Output<'py> {
    pub(super) fn new(py: Python<'py>, constructors: Option<Bound<'py, PyDict>>) -> Self {
        Self {
            py,
            constructors,
            exception: RefCell::new(None),
        }
    }

    pub(super) fn finish(
        &self,
        result: core::Result<Bound<'py, PyAny>>,
    ) -> PyResult<Bound<'py, PyAny>> {
        result.map_err(|err| self.exception.take().unwrap_or_else(|| failure(err)))
    }

    // Keep exception types and tracebacks across the portable decoder boundary.
    fn capture(&self, err: PyErr) -> core::Error {
        self.exception.replace(Some(err));
        core::Error::Request("Python factory conversion failed".into())
    }

    fn constructor(&self, tag: &str) -> core::Result<Option<Bound<'py, PyAny>>> {
        match &self.constructors {
            Some(mapping) => mapping.get_item(tag).map_err(|e| self.capture(e)),
            None => Ok(None),
        }
    }
}

impl<'py> Projection for &Output<'py> {
    type Value = Bound<'py, PyAny>;

    fn scalar(&self, value: impl serde::Serialize) -> core::Result<Self::Value> {
        pythonize::pythonize(self.py, &value).map_err(|e| self.capture(e.into()))
    }

    fn object(&self, fields: Vec<(&str, Self::Value)>) -> core::Result<Self::Value> {
        let dict = PyDict::new(self.py);
        for (key, value) in fields {
            dict.set_item(key, value).map_err(|e| self.capture(e))?;
        }
        Ok(dict.into_any())
    }

    fn array(&self, items: Vec<Self::Value>) -> core::Result<Self::Value> {
        Ok(PyList::new(self.py, items)
            .map_err(|e| self.capture(e))?
            .into_any())
    }

    fn add_lists(&self, extensions: &mut Self::Value, lists: Self::Value) -> core::Result<()> {
        extensions
            .set_item("lists", lists)
            .map_err(|e| self.capture(e))
    }

    fn item(&self, tag: &str, value: Self::Value) -> core::Result<Self::Value> {
        match self.constructor(tag)? {
            Some(make) => make.call1((value,)).map_err(|e| self.capture(e)),
            None => Ok(value),
        }
    }

    fn formula(&self, mathml: &str, text: String) -> core::Result<Self::Value> {
        if let Some(make) = self.constructor("math")? {
            return make.call1((mathml, text)).map_err(|e| self.capture(e));
        }
        self.object(vec![
            ("mathml", self.scalar(mathml)?),
            ("formula", self.scalar(text)?),
        ])
    }
}
