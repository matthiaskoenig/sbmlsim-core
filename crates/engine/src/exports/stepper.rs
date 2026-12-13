//! The exports of the steppers of `engine.wasm` ([`Stepper`]): instances of the loaded model which
//! are advanced from a given state one interval at a time, at most [`MAX_STEPPERS`] at once.
//!
//! - `engine_stepper_new(ptr, len) -> i32`: a stepper of the loaded model from the JSON
//!   `{"settings": {...}, "changes": [[id, value], ...]}` (both optional: the settings are the
//!   ones of `simulation/1`, every field left out at its default, the changes the
//!   pre-initialization values of a request); 0 with the header `{"stepper": id, "time": t}` and
//!   the state, 1 with an error.
//! - `engine_stepper_advance(id, ptr, n, t0, t1) -> i32`: advances from the `n` values at `ptr`
//!   (aligned little-endian `f64`, one per state) at `t0` to `t1`; 0 with the header
//!   `{"steps": s, "rejected": r, "time": t1}` and the state after it, 1 with an error.
//! - `engine_stepper_set_state(id, ptr, n, t) -> i32`: sets the state and its time; 0 with the
//!   header `{"time": t}`, 1 with an error.
//! - `engine_stepper_state(id) -> i32`: 0 with the header `{"time": t}` and the state.
//! - `engine_stepper_parameters(id) -> i32`: 0 with the header `{"time": t}` and the parameters.
//! - `engine_stepper_set_parameters(id, ptr, n) -> i32`: sets `n` parameters from `n` pairs of
//!   `f64` at `ptr`, the index of a parameter (an integer) and its value; 0 with the header
//!   `{"time": t}`, 1 with an error.
//! - `engine_stepper_set_values(id, ptr, len) -> i32`: sets values by selection from the JSON
//!   `[[id, value], ...]`, one after the other ([`Stepper::set_values`]); 0 with the header
//!   `{"time": t}` and the state, 1 with an error.
//! - `engine_stepper_readout(id, ptr, len) -> i32`: resolves the JSON array of the ids of
//!   selections, which the stepper keeps for `engine_stepper_values`; 0 with the header
//!   `{"n": k}`, 1 with an error.
//! - `engine_stepper_values(id) -> i32`: 0 with the header `{"n": k, "time": t}` and the values of
//!   the kept readout at the state of the stepper, 1 with an error.
//! - `engine_stepper_copy(id) -> i32`: a copy of the stepper by its state; 0 with the header
//!   `{"stepper": id, "time": t}` and the state, 1 with an error.
//! - `engine_stepper_release(id)`: releases a stepper; a repeated release is harmless, and the
//!   ids are never reused within an instance. Loading a model releases every stepper.
//!
//! The output is the one of [`super`]: the header, then the values as `f64`. The errors are the
//! ones of a simulation, an id which is no stepper and every input the engine refuses of the
//! kind `request`. A stepper which failed (`integration`, or a failure of the model) refuses
//! every call after it but `engine_stepper_release`.
//!
//! A new stepper and a copy reserve the memory a stepper of the model needs with room to spare
//! before anything of it is allocated: the memory its creation allocates ([`creation`]), which
//! is given back right before the stepper is made, so its allocations take it, and the memory
//! of its integrator ([`headroom`]), which the stepper holds until its first advance, where the
//! integrator allocates its vectors into it. A memory of the instance which cannot hold both is
//! the error `request`, and the steppers made before keep their memory. (An instance whose memory runs out
//! later, e.g. in a readout or in an advance of a larger estimate, traps, as a simulation which
//! runs out of it does.)

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::Arc;

use sbmlsim_abi::{IntegratorSettings, MAX_STEPPERS, ModelDescription};
use serde::{Deserialize, Serialize};

use super::{
    ImportedModel, OutputBuffer, STATE, address, engine_error_output, input, install_panic_hook,
    set_output,
};
use crate::{EngineError, Readout, Stepper};

/// The longest JSON input of a stepper, its settings and changes or a readout.
const MAX_INPUT_BYTES: usize = 16 * 1024 * 1024;

/// A stepper, the readout it keeps and the memory it holds until its first advance.
struct Slot {
    stepper: Stepper,
    readout: Option<Readout>,
    reserved: Vec<u8>,
}

/// The steppers of the instance and the description they share.
struct Steppers {
    /// The description of the loaded model, shared by its steppers, made at the first one.
    description: Option<Arc<ModelDescription>>,
    slots: BTreeMap<u32, Slot>,
    next: u32,
}

thread_local! {
    static STEPPERS: RefCell<Steppers> = const {
        RefCell::new(Steppers { description: None, slots: BTreeMap::new(), next: 1 })
    };
}

/// Releases every stepper: the model they are of was replaced.
pub(super) fn release_all() {
    STEPPERS.with_borrow_mut(|steppers| {
        steppers.description = None;
        steppers.slots.clear();
    });
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewInput {
    #[serde(default)]
    settings: serde_json::Map<String, serde_json::Value>,
    #[serde(default)]
    changes: Vec<(String, f64)>,
    /// The seed of the stepper, see [`Stepper::new`]; none when it is absent.
    #[serde(default)]
    seed: Option<u64>,
}

#[derive(Serialize)]
struct CreatedHeader {
    stepper: u32,
    time: f64,
}

#[derive(Serialize)]
struct AdvanceHeader {
    steps: u64,
    rejected: u64,
    time: f64,
}

#[derive(Serialize)]
struct TimeHeader {
    time: f64,
}

#[derive(Serialize)]
struct ValuesHeader {
    n: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    time: Option<f64>,
}

/// The output of a header and the values behind it: the length of the header, the header and
/// zero bytes up to a multiple of 8, then the values.
fn values_output(header: &impl Serialize, values: &[f64]) -> OutputBuffer {
    let header = serde_json::to_vec(header).unwrap_or_default();
    let start = (4 + header.len()).next_multiple_of(8);
    let mut bytes = Vec::new();
    if bytes.try_reserve_exact(start + 8 * values.len()).is_err() {
        return OutputBuffer::no_memory();
    }
    bytes.extend_from_slice(&(header.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&header);
    bytes.resize(start, 0);
    for value in values {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    OutputBuffer::of_bytes(&bytes)
}

/// Sets the output of a result: 0 with the output of `Ok`, 1 with the error.
fn answer(result: Result<OutputBuffer, EngineError>) -> i32 {
    match result {
        Ok(out) => {
            set_output(out);
            0
        }
        Err(error) => {
            set_output(engine_error_output(&error));
            1
        }
    }
}

fn request(message: impl Into<String>) -> EngineError {
    EngineError::Request(message.into())
}

/// Runs `call` on the slot of the stepper `id`, which is taken out of the table while it runs, so
/// no borrow is held while the model runs.
fn with_slot(
    id: i32,
    call: impl FnOnce(&mut Slot) -> Result<OutputBuffer, EngineError>,
) -> Result<OutputBuffer, EngineError> {
    let key = id as u32;
    let Some(mut slot) = STEPPERS.with_borrow_mut(|steppers| steppers.slots.remove(&key)) else {
        return Err(request(format!("{id} is no stepper of this instance")));
    };
    let result = call(&mut slot);
    STEPPERS.with_borrow_mut(|steppers| steppers.slots.insert(key, slot));
    result
}

/// Adds a stepper to the table and gives its id; `held` steppers are out of the table while the
/// call runs ([`with_slot`]) and count towards the limit.
fn insert(stepper: Stepper, reserved: Vec<u8>, held: usize) -> Result<u32, EngineError> {
    STEPPERS.with_borrow_mut(|steppers| {
        if steppers.slots.len() + held >= MAX_STEPPERS {
            return Err(request(format!(
                "the limit of {MAX_STEPPERS} steppers of an instance is reached"
            )));
        }
        let id = steppers.next;
        let Some(next) = id.checked_add(1).filter(|&next| next <= i32::MAX as u32) else {
            return Err(request("the identifiers of steppers are exhausted"));
        };
        steppers.next = next;
        steppers.slots.insert(
            id,
            Slot {
                stepper,
                readout: None,
                reserved,
            },
        );
        Ok(id)
    })
}

/// The `n` values at `ptr`, aligned `f64` of the memory of the instance.
///
/// # Safety
///
/// `ptr` points to `n` readable aligned `f64` which nothing writes during the call.
unsafe fn doubles<'a>(ptr: i32, n: i32) -> Result<&'a [f64], EngineError> {
    if !(0..=i32::MAX / 8).contains(&n) || (n > 0 && (ptr == 0 || !address(ptr).is_multiple_of(8)))
    {
        return Err(request("an invalid buffer of values"));
    }
    if n == 0 {
        return Ok(&[]);
    }
    Ok(unsafe { std::slice::from_raw_parts(address(ptr) as *const f64, n as usize) })
}

/// The JSON input at `ptr`, at most [`MAX_INPUT_BYTES`].
///
/// # Safety
///
/// As [`input`].
unsafe fn json_input<'a, T: Deserialize<'a>>(
    ptr: i32,
    len: i32,
    what: &str,
) -> Result<T, EngineError> {
    if len < 0 || len as usize > MAX_INPUT_BYTES {
        return Err(request(format!("{what} exceeds {MAX_INPUT_BYTES} bytes")));
    }
    serde_json::from_slice(unsafe { input(ptr, len) })
        .map_err(|error| request(format!("{what} is invalid: {error}")))
}

/// The integrator settings of a stepper: the given fields over the defaults.
fn settings_of(
    given: serde_json::Map<String, serde_json::Value>,
) -> Result<IntegratorSettings, EngineError> {
    let mut settings = match serde_json::to_value(IntegratorSettings::default()) {
        Ok(serde_json::Value::Object(settings)) => settings,
        _ => {
            return Err(EngineError::Internal(
                "the default settings do not serialize".into(),
            ));
        }
    };
    settings.extend(given);
    serde_json::from_value(serde_json::Value::Object(settings))
        .map_err(|error| request(format!("the settings of a stepper are invalid: {error}")))
}

/// The bytes a stepper of a model needs, with room to spare: its vectors and the objects of
/// SUNDIALS (about 20 vectors of the states, each with a table of operations of 640 bytes), its
/// Jacobian twice (dense up to [`crate::SPARSE_THRESHOLD`] states, sparse above with its factors) and
/// the stepper itself, and half of that again. For the cell model of the tests (7 states) it is
/// 35 kB, against the 19 kB of an advanced stepper.
fn headroom(description: &ModelDescription) -> usize {
    let n = description.states.len() + 1;
    let entries = description.jacobian.pattern().row_idx.len() + n;
    let matrix = if n <= crate::SPARSE_THRESHOLD {
        n * n
    } else {
        8 * entries
    };
    let bytes = 20 * (8 * n + 640) + 2 * 8 * matrix + 8 * 1024;
    bytes + bytes / 2
}

/// The bytes the creation of a stepper of a model allocates, with room to spare: the lookup of
/// its entities by id (an entry with the id per parameter and state), its parameters, constants
/// and state, the settings and the changes it keeps (`changes` of them), the state of its events
/// and its slot, and that again.
fn creation(description: &ModelDescription, changes: usize) -> usize {
    let entities = description.parameters.len() + description.states.len();
    let ids: usize = description
        .parameters
        .iter()
        .chain(&description.states)
        .map(|entity| entity.id.len())
        .sum();
    let values = entities + description.n_constants as usize;
    let bytes = 16 * 1024
        + ids
        + 160 * entities
        + 8 * (4 * values + 2 * description.states.len())
        + 96 * changes
        + 64 * description.events.len();
    2 * bytes
}

/// The memory a new stepper holds until its first advance: `bytes` of the memory of the instance,
/// which grows the memory, or the error `request` where it cannot grow by them.
fn reserve(bytes: usize) -> Result<Vec<u8>, EngineError> {
    let mut reserved: Vec<u8> = Vec::new();
    reserved.try_reserve_exact(bytes).map_err(|_| {
        request(format!(
            "the memory of the instance does not hold another stepper ({bytes} bytes)"
        ))
    })?;
    Ok(reserved)
}

/// Creates a stepper of the loaded model.
///
/// # Safety
///
/// As [`input`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn engine_stepper_new(ptr: i32, len: i32) -> i32 {
    install_panic_hook();
    let created = (|| {
        let given: NewInput = unsafe { json_input(ptr, len, "the input of a stepper") }?;
        let settings = settings_of(given.settings)?;
        let description = STEPPERS.with_borrow_mut(|steppers| {
            if let Some(description) = &steppers.description {
                return Some(Arc::clone(description));
            }
            let description = STATE.with_borrow(|state| {
                state
                    .engine
                    .as_ref()
                    .map(|engine| Arc::new(engine.description().clone()))
            })?;
            steppers.description = Some(Arc::clone(&description));
            Some(description)
        });
        let Some(description) = description else {
            return Err(request("no model is loaded"));
        };
        let model = ImportedModel {
            events: description.events.len(),
        };
        let creating = reserve(creation(&description, given.changes.len()))?;
        let reserved = reserve(headroom(&description))?;
        // the allocations of the creation take the memory reserved for them
        drop(creating);
        let stepper = Stepper::new(
            Box::new(model),
            description,
            settings,
            &given.changes,
            given.seed,
        )?;
        let (time, state) = (stepper.time(), stepper.state().to_vec());
        let id = insert(stepper, reserved, 0)?;
        Ok(values_output(&CreatedHeader { stepper: id, time }, &state))
    })();
    answer(created)
}

/// Advances a stepper.
///
/// # Safety
///
/// As [`doubles`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn engine_stepper_advance(
    id: i32,
    ptr: i32,
    n: i32,
    t0: f64,
    t1: f64,
) -> i32 {
    install_panic_hook();
    let result = unsafe { doubles(ptr, n) }.and_then(|y| {
        with_slot(id, |slot| {
            // the integrator allocates its vectors at the first advance, into the memory the
            // stepper held for them
            slot.reserved = Vec::new();
            let stats = slot.stepper.advance(y, t0, t1)?;
            let header = AdvanceHeader {
                steps: stats.steps,
                rejected: stats.rejected,
                time: slot.stepper.time(),
            };
            Ok(values_output(&header, slot.stepper.state()))
        })
    });
    answer(result)
}

/// Sets the state of a stepper.
///
/// # Safety
///
/// As [`doubles`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn engine_stepper_set_state(id: i32, ptr: i32, n: i32, t: f64) -> i32 {
    install_panic_hook();
    let result = unsafe { doubles(ptr, n) }.and_then(|y| {
        with_slot(id, |slot| {
            slot.stepper.set_state(y, t)?;
            Ok(values_output(&TimeHeader { time: t }, &[]))
        })
    });
    answer(result)
}

/// The state of a stepper.
#[unsafe(no_mangle)]
pub extern "C" fn engine_stepper_state(id: i32) -> i32 {
    install_panic_hook();
    answer(with_slot(id, |slot| {
        let header = TimeHeader {
            time: slot.stepper.time(),
        };
        Ok(values_output(&header, slot.stepper.state()))
    }))
}

/// The parameters of a stepper.
#[unsafe(no_mangle)]
pub extern "C" fn engine_stepper_parameters(id: i32) -> i32 {
    install_panic_hook();
    answer(with_slot(id, |slot| {
        let header = TimeHeader {
            time: slot.stepper.time(),
        };
        Ok(values_output(&header, slot.stepper.parameters()))
    }))
}

/// Sets parameters of a stepper from pairs of their index and their value.
///
/// # Safety
///
/// As [`doubles`] of `2 n` values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn engine_stepper_set_parameters(id: i32, ptr: i32, n: i32) -> i32 {
    install_panic_hook();
    let result = n
        .checked_mul(2)
        .ok_or_else(|| request("an invalid buffer of parameters"))
        .and_then(|values| unsafe { doubles(ptr, values) })
        .and_then(|pairs| {
            let values = pairs
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| {
                    let index = pair[0];
                    if index.fract() != 0.0 || !(0.0..=f64::from(u32::MAX)).contains(&index) {
                        return Err(request(format!("{index} is no index of a parameter")));
                    }
                    Ok((index as u32, pair[1]))
                })
                .collect::<Result<Vec<_>, _>>()?;
            with_slot(id, |slot| {
                slot.stepper.set_parameters(&values)?;
                let header = TimeHeader {
                    time: slot.stepper.time(),
                };
                Ok(values_output(&header, &[]))
            })
        });
    answer(result)
}

/// Sets values of a stepper by selection.
///
/// # Safety
///
/// As [`input`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn engine_stepper_set_values(id: i32, ptr: i32, len: i32) -> i32 {
    install_panic_hook();
    let result = unsafe { json_input::<Vec<(String, f64)>>(ptr, len, "the values of a stepper") }
        .and_then(|values| {
            with_slot(id, |slot| {
                slot.stepper.set_values(&values)?;
                let header = TimeHeader {
                    time: slot.stepper.time(),
                };
                Ok(values_output(&header, slot.stepper.state()))
            })
        });
    answer(result)
}

/// Resolves the selections a stepper reads.
///
/// # Safety
///
/// As [`input`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn engine_stepper_readout(id: i32, ptr: i32, len: i32) -> i32 {
    install_panic_hook();
    let result = unsafe { json_input::<Vec<String>>(ptr, len, "the selections of a readout") }
        .and_then(|selections| {
            with_slot(id, |slot| {
                let readout = slot.stepper.readout(&selections)?;
                let header = ValuesHeader {
                    n: readout.len(),
                    time: None,
                };
                slot.readout = Some(readout);
                Ok(values_output(&header, &[]))
            })
        });
    answer(result)
}

/// The values of the readout of a stepper at its state.
#[unsafe(no_mangle)]
pub extern "C" fn engine_stepper_values(id: i32) -> i32 {
    install_panic_hook();
    answer(with_slot(id, |slot| {
        let Some(readout) = &slot.readout else {
            return Err(request("the stepper has no readout"));
        };
        let values = slot.stepper.values(readout)?;
        let header = ValuesHeader {
            n: values.len(),
            time: Some(slot.stepper.time()),
        };
        Ok(values_output(&header, &values))
    }))
}

/// Copies a stepper by its state.
#[unsafe(no_mangle)]
pub extern "C" fn engine_stepper_copy(id: i32) -> i32 {
    install_panic_hook();
    let result = with_slot(id, |slot| {
        let model = ImportedModel {
            events: slot.stepper.description().events.len(),
        };
        let description = slot.stepper.description();
        // a copy is made with the changes of its source, of at most the parameters and states
        let changes = description.parameters.len() + description.states.len();
        let creating = reserve(creation(description, changes))?;
        let reserved = reserve(headroom(description))?;
        drop(creating);
        let copy = slot.stepper.copy(Box::new(model))?;
        let (time, state) = (copy.time(), copy.state().to_vec());
        let id = insert(copy, reserved, 1)?;
        Ok(values_output(&CreatedHeader { stepper: id, time }, &state))
    });
    answer(result)
}

/// Releases a stepper; a repeated release is harmless.
#[unsafe(no_mangle)]
pub extern "C" fn engine_stepper_release(id: i32) {
    STEPPERS.with_borrow_mut(|steppers| {
        steppers.slots.remove(&(id as u32));
    });
}
