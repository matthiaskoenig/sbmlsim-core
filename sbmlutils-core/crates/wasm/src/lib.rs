//! Single-call, instance-local buffers. The host never supplies a pointer to Rust.
use sbmlutils_core::{MAX_INPUT, MAX_RESPONSE};
use std::cell::RefCell;

#[derive(Default)]
enum Buffer {
    #[default]
    Empty,
    Input(Vec<u8>),
    Output(Vec<u8>),
}

thread_local! {
    static BUFFER: RefCell<Buffer> = const { RefCell::new(Buffer::Empty) };
}

#[unsafe(no_mangle)]
pub extern "C" fn sbml_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
pub extern "C" fn sbml_request_limit() -> usize {
    MAX_INPUT
}

/// Discard any previous input or output. Zero indicates allocation failure.
#[unsafe(no_mangle)]
pub extern "C" fn sbml_alloc(len: usize) -> *mut u8 {
    sbml_release();
    let mut input = Vec::new();
    if len == 0 || len > MAX_INPUT || input.try_reserve_exact(len).is_err() {
        return std::ptr::null_mut();
    }
    input.resize(len, 0);
    let ptr = input.as_mut_ptr();
    BUFFER.set(Buffer::Input(input));
    ptr
}

/// Consume the request once. Returns the response length, or zero on ABI failure.
#[unsafe(no_mangle)]
pub extern "C" fn sbml_run() -> usize {
    let Buffer::Input(input) = BUFFER.take() else {
        return 0;
    };
    let output = sbmlutils_core::run(&input);
    let len = output.len();
    if len > MAX_RESPONSE {
        return 0;
    }
    BUFFER.set(Buffer::Output(output));
    len
}

/// Valid only until the next allocation, run, or release.
#[unsafe(no_mangle)]
pub extern "C" fn sbml_output() -> *const u8 {
    BUFFER.with_borrow(|buffer| match buffer {
        Buffer::Output(output) => output.as_ptr(),
        _ => std::ptr::null(),
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn sbml_release() {
    BUFFER.set(Buffer::Empty);
}
