// SPDX-License-Identifier: MIT

//! Carries a panic in a callback past the C loop that called it.
//!
//! The loop is C, and unwinding into it isn't possible: Rust aborts the process where a panic would
//! leave an `extern "C"` function. So the trampolines catch a panic and keep it until the loop has
//! returned to Rust, where it is resumed. To whoever runs the loop it is a panic like any other, in
//! the call that ran the callback.

use core::any::Any;
use core::cell::RefCell;
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};

std::thread_local! {
    static CAUGHT: RefCell<Option<Box<dyn Any + Send>>> = const { RefCell::new(None) };
}

/// Runs a callback on behalf of the C loop, and keeps its panic if it has one. Until that is
/// [resumed](resume), no other callback is run on this thread: what they share may be as the panic
/// left it. Returns `otherwise` for a callback that panicked or wasn't run.
pub(super) fn guard<R>(otherwise: R, callback: impl FnOnce() -> R) -> R {
    if CAUGHT.with_borrow(Option::is_some) {
        return otherwise;
    }

    match catch_unwind(AssertUnwindSafe(callback)) {
        Ok(res) => res,
        Err(panic) => {
            CAUGHT.set(Some(panic));
            otherwise
        }
    }
}

/// Resumes the panic of a callback run on this thread, if one was kept. Call this after each call
/// into the C loop that may run callbacks, once no C frame is left.
pub(super) fn resume() {
    if let Some(panic) = CAUGHT.take() {
        resume_unwind(panic);
    }
}
