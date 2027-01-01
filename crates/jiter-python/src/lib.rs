use std::sync::OnceLock;

mod bytes_buffer;
mod dumps;

pub fn get_jiter_version() -> &'static str {
    static JITER_VERSION: OnceLock<String> = OnceLock::new();

    JITER_VERSION.get_or_init(|| {
        let version = env!("CARGO_PKG_VERSION");
        // cargo uses "1.0-alpha1" etc. while python uses "1.0.0a1", this is not full compatibility,
        // but it's good enough for now
        // see https://docs.rs/semver/1.0.9/semver/struct.Version.html#method.parse for rust spec
        // see https://peps.python.org/pep-0440/ for python spec
        // it seems the dot after "alpha/beta" e.g. "-alpha.1" is not necessary, hence why this works
        version.replace("-alpha", "a").replace("-beta", "b")
    })
}

#[pyo3::pymodule(gil_used = false)]
#[pyo3(name = "jiter")]
mod jiter_python {
    use pyo3::prelude::*;
    use pyo3::types::PyBytes;

    use jiter::{FloatMode, LosslessFloat, PartialMode, PythonParse, StringCacheMode, map_json_error};

    use super::get_jiter_version;

    #[allow(clippy::fn_params_excessive_bools, clippy::too_many_arguments)]
    #[pyfunction(
        signature = (
            json_data,
            /,
            *,
            allow_inf_nan=true,
            cache_mode=StringCacheMode::All,
            partial_mode=PartialMode::Off,
            catch_duplicate_keys=false,
            float_mode=FloatMode::Float,
            allow_comments=false,
        )
    )]
    pub fn from_json<'py>(
        py: Python<'py>,
        json_data: &[u8],
        allow_inf_nan: bool,
        cache_mode: StringCacheMode,
        partial_mode: PartialMode,
        catch_duplicate_keys: bool,
        float_mode: FloatMode,
        allow_comments: bool,
    ) -> Result<Bound<'py, PyAny>, PyErr> {
        let parse_builder = PythonParse {
            allow_inf_nan,
            allow_comments,
            cache_mode,
            partial_mode,
            catch_duplicate_keys,
            float_mode,
        };
        parse_builder
            .python_parse(py, json_data)
            .map_err(|e| map_json_error(json_data, &e))
    }

    #[pyfunction(signature = (value, /, *, indent=None, allow_inf_nan=true, fallback=None))]
    pub fn to_json<'py>(
        py: Python<'py>,
        value: &Bound<'py, PyAny>,
        indent: Option<usize>,
        allow_inf_nan: bool,
        fallback: Option<&Bound<'py, PyAny>>,
    ) -> Result<Bound<'py, PyBytes>, PyErr> {
        crate::dumps::to_json(py, value, indent, allow_inf_nan, fallback)
    }

    #[pyfunction]
    pub fn cache_clear() {
        jiter::cache_clear();
    }

    #[pyfunction]
    pub fn cache_usage() -> usize {
        jiter::cache_usage()
    }

    #[pymodule_init]
    fn init_jiter_python(m: &Bound<'_, PyModule>) -> Result<(), PyErr> {
        m.add("__version__", get_jiter_version())?;
        m.add_class::<LosslessFloat>()?;
        m.add("loads", m.getattr("from_json")?)?;
        m.add("dumps", m.getattr("to_json")?)?;
        Ok(())
    }
}
