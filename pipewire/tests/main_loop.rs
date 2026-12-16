// SPDX-License-Identifier: MIT
// SPDX-FileCopyrightText: Copyright (c) 2025 Asymptotic Inc.
// SPDX-FileCopyrightText: Copyright (c) 2025 Sanchayan Maity

use pipewire_native::main_loop::{MainLoop, MainLoopEvents};
use pipewire_native::properties::Properties;
use pipewire_native::thread_loop::ThreadLoop;
use pipewire_native_spa::flags;

use core::time::Duration;
use serial_test::serial;
use std::collections::HashMap;
use std::io::{pipe, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::sync::{LazyLock, Mutex};

const IO_CB: &str = "IO";
const EVENT_CB: &str = "EVENT";
const TIMER_CB: &str = "TIMER";
const IDLE_CB: &str = "IDLE";
const LISTENER_CB: &str = "LISTENER";
const LOOP_TIMEOUT: Duration = Duration::from_secs(1);

static CALLBACKS: LazyLock<Mutex<HashMap<String, bool>>> = LazyLock::new(|| HashMap::new().into());

#[derive(Eq, PartialEq)]
enum MainLoopRun {
    Run,
    Iterate,
    Thread,
}

fn test_mainloop(exec: MainLoopRun) {
    pipewire_native::init();

    let props = Properties::new_vec(vec![("loop.name".to_string(), "pw-main-loop".to_string())]);
    let (thread_ml, ml) = if exec == MainLoopRun::Thread {
        let thread_ml = ThreadLoop::new(&props).unwrap();
        (Some(thread_ml.clone()), thread_ml.main_loop().clone())
    } else {
        (None, MainLoop::new(&props).unwrap())
    };

    let fd = ml.get_fd();
    assert!(fd != 0);

    let (reader, mut writer) = pipe().unwrap();
    let rx_fd = reader.as_raw_fd();

    let io_src = ml.add_io(rx_fd, flags::Io::IN, false, Box::new(io_callback));
    assert!(io_src.is_some());
    let mut io_src = io_src.unwrap();

    let res = ml.update_io(&mut io_src, flags::Io::IN);
    assert!(res.is_ok());

    writer.write_all("Hello".as_bytes()).unwrap();

    let event_src = ml.add_event(Box::new(event_callback));
    assert!(event_src.is_some());
    let mut event_src = event_src.unwrap();

    let res = ml.signal_event(&mut event_src);
    assert!(res.is_ok());

    let timer_src = ml.add_timer(Box::new(timer_callback));
    assert!(timer_src.is_some());
    let mut timer_src = timer_src.unwrap();

    let timeout = libc::timespec {
        tv_sec: 1,
        tv_nsec: 0,
    };
    let res = ml.update_timer(&mut timer_src, &timeout, None, true);
    assert!(res.is_ok());

    let idle_src = ml.add_idle(false, Box::new(idle_callback));
    assert!(idle_src.is_some());
    let mut idle_src = idle_src.unwrap();

    let res = ml.enable_idle(&mut idle_src, true);
    assert!(res.is_ok());

    ml.add_listener(MainLoopEvents {
        destroy: Some(Box::new(listener_callback)),
    });

    // Validate that our callbacks have not been called yet (should only happen on run())
    let cb = CALLBACKS.lock().unwrap();
    assert_eq!(cb.get(IO_CB), None);
    assert_eq!(cb.get(EVENT_CB), None);
    assert_eq!(cb.get(TIMER_CB), None);
    assert_eq!(cb.get(IDLE_CB), None);
    assert_eq!(cb.get(LISTENER_CB), None);
    drop(cb);

    match exec {
        MainLoopRun::Run => {
            let ml_ = ml.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(200));
                ml_.quit();
            });
            ml.run();
        }
        MainLoopRun::Iterate => {
            ml.enter();
            assert_eq!(ml.check().ok().unwrap(), 1);
            let methods_dispatched = ml.iterate(Some(LOOP_TIMEOUT));
            /*
             * Four methods should have been dispatched as per above
             * - IO
             * - Signal
             * - Timer
             * - Idle
             */
            assert_eq!(methods_dispatched.ok().unwrap(), 4);
            ml.leave();
        }
        MainLoopRun::Thread => {
            let thread_ml = thread_ml.unwrap();
            thread_ml.run();
            std::thread::sleep(Duration::from_millis(200));
            thread_ml.quit();
        }
    }

    // Validate that our callbacks were called
    let cb = CALLBACKS.lock().unwrap();
    assert_eq!(cb.get(IO_CB).unwrap(), &true);
    assert_eq!(cb.get(EVENT_CB).unwrap(), &true);
    assert_eq!(cb.get(TIMER_CB).unwrap(), &true);
    assert_eq!(cb.get(IDLE_CB).unwrap(), &true);
    assert_eq!(cb.get(LISTENER_CB), None);
    drop(cb);

    ml.destroy_source(io_src);
    ml.destroy_source(event_src);
    ml.destroy_source(timer_src);
    ml.destroy_source(idle_src);
    drop(ml);

    let mut cb = CALLBACKS.lock().unwrap();
    assert_eq!(cb.get(LISTENER_CB).unwrap(), &true);
    cb.clear();
}

#[test]
#[serial]
fn test_main_loop_iterate() {
    test_mainloop(MainLoopRun::Iterate);
}

#[test]
#[serial]
fn test_main_loop_run() {
    test_mainloop(MainLoopRun::Run);
}

#[test]
#[serial]
fn test_thread_loop() {
    test_mainloop(MainLoopRun::Thread);
}

fn listener_callback() {
    CALLBACKS
        .lock()
        .unwrap()
        .insert(LISTENER_CB.to_string(), true);
}

fn io_callback(_fd: RawFd, mask: u32) {
    assert_eq!(mask, flags::Io::IN.bits());
    CALLBACKS.lock().unwrap().insert(IO_CB.to_string(), true);
}

fn idle_callback() {
    CALLBACKS.lock().unwrap().insert(IDLE_CB.to_string(), true);
}

fn event_callback(count: u64) {
    assert_eq!(count, 1);
    CALLBACKS.lock().unwrap().insert(EVENT_CB.to_string(), true);
}

fn timer_callback(expirations: u64) {
    assert_eq!(expirations, 1);
    CALLBACKS.lock().unwrap().insert(TIMER_CB.to_string(), true);
}

/// A callback runs under the C loop, which a panic can't unwind through. It comes out of the call
/// that ran the loop instead, with its own payload, and the loop can be run again.
#[test]
#[serial]
fn test_callback_panic_reaches_the_caller() {
    pipewire_native::init();

    let ml = MainLoop::new(&Properties::new()).unwrap();
    let mut panics = ml
        .add_event(Box::new(|_| panic!("from a callback")))
        .unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let mut sends = ml
        .add_event(Box::new(move |_| tx.send(()).unwrap()))
        .unwrap();

    ml.enter();

    for _ in 0..2 {
        ml.signal_event(&mut panics).unwrap();
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            ml.iterate(Some(LOOP_TIMEOUT))
        }));
        let payload = caught.expect_err("the callback's panic should come out of iterate");
        assert_eq!(payload.downcast_ref::<&str>(), Some(&"from a callback"));
    }

    assert!(rx.try_recv().is_err());
    ml.signal_event(&mut sends).unwrap();
    ml.iterate(Some(LOOP_TIMEOUT)).unwrap();
    rx.try_recv().expect("a later callback should run");

    ml.leave();
}

/// The same for an I/O callback, through which every message from the server comes, and for the
/// loop run by [MainLoop::run].
#[test]
#[serial]
fn test_io_callback_panic_ends_run() {
    pipewire_native::init();

    let ml = MainLoop::new(&Properties::new()).unwrap();
    let (reader, mut writer) = pipe().unwrap();
    let _io = ml
        .add_io(
            reader.as_raw_fd(),
            flags::Io::IN,
            false,
            Box::new(|_, _| panic!("from an I/O callback")),
        )
        .unwrap();
    writer.write_all(b"Hello").unwrap();

    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| ml.run()));
    let payload = caught.expect_err("the callback's panic should come out of run");
    assert_eq!(
        payload.downcast_ref::<&str>(),
        Some(&"from an I/O callback")
    );
}
