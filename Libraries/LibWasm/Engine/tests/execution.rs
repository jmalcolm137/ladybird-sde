/*
 * Copyright (c) 2026-present, the Ladybird developers.
 *
 * SPDX-License-Identifier: BSD-2-Clause
 */

#![cfg(any(target_arch = "x86_64", all(target_arch = "aarch64", not(windows))))]

use libwasm_engine::runtime::{ExternValue, InstanceAddress, MarkedValues, Store, Trap, Value};
use std::sync::Arc;

fn instantiate(store: &mut Store, name: &str) -> InstanceAddress {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    let bytes = std::fs::read(path).unwrap();
    let module = libwasm_engine::compile(&bytes).unwrap();
    store.instantiate(Arc::new(module), &[]).unwrap()
}

fn call(store: &mut Store, instance: InstanceAddress, name: &str, arguments: &[Value]) -> Result<MarkedValues, Trap> {
    let Some(ExternValue::Function(function)) = store.instance(instance).export(name) else {
        panic!("no function export {name}");
    };
    store.invoke(function, arguments)
}

#[test]
fn runs_control_flow_locals_calls_and_memory() {
    let mut store = Store::new();
    let instance = instantiate(&mut store, "basics.wasm");
    assert_eq!(
        call(&mut store, instance, "add", &[Value::I32(40), Value::I32(2)]),
        Ok(MarkedValues::without_references(&[Value::I32(42)]))
    );
    assert_eq!(
        call(&mut store, instance, "fib", &[Value::I64(20)]),
        Ok(MarkedValues::without_references(&[Value::I64(6765)]))
    );
    assert_eq!(
        call(&mut store, instance, "sum_to", &[Value::I32(100)]),
        Ok(MarkedValues::without_references(&[Value::I32(5050)]))
    );
    assert_eq!(
        call(
            &mut store,
            instance,
            "store_and_load",
            &[Value::I32(16), Value::I32(0x1234_5678)]
        ),
        Ok(MarkedValues::without_references(&[Value::I32(0x56)]))
    );
    for (input, output) in [(0, 100), (1, 200), (2, 300), (7, 300)] {
        assert_eq!(
            call(&mut store, instance, "classify", &[Value::I32(input)]),
            Ok(MarkedValues::without_references(&[Value::I32(output)]))
        );
    }
    assert_eq!(
        call(&mut store, instance, "bump", &[]),
        Ok(MarkedValues::without_references(&[Value::I32(15)]))
    );
    assert_eq!(
        call(&mut store, instance, "bump", &[]),
        Ok(MarkedValues::without_references(&[Value::I32(20)]))
    );
    assert_eq!(
        call(&mut store, instance, "multi", &[]),
        Ok(MarkedValues::without_references(&[
            Value::I32(1),
            Value::I64(2),
            Value::I32(3)
        ]))
    );
    assert_eq!(
        call(&mut store, instance, "select", &[Value::I32(1)]),
        Ok(MarkedValues::without_references(&[Value::I32(11)]))
    );
    assert_eq!(
        call(&mut store, instance, "select", &[Value::I32(0)]),
        Ok(MarkedValues::without_references(&[Value::I32(22)]))
    );
    assert_eq!(
        call(&mut store, instance, "drop_in_block", &[]),
        Ok(MarkedValues::without_references(&[Value::I32(3)]))
    );
}

#[test]
fn recurses_with_frames_larger_than_a_page() {
    let mut store = Store::new();
    let instance = instantiate(&mut store, "big_frames.wasm");
    // Each frame reaches more than a page below the previous one, which Windows only commits if the interpreter probes
    // the pages in between.
    assert_eq!(
        call(&mut store, instance, "deep", &[Value::I32(100)]),
        Ok(MarkedValues::without_references(&[Value::I32(101)]))
    );
    assert_eq!(
        call(&mut store, instance, "deep", &[Value::I32(1_000_000)]),
        Err(Trap::StackExhausted)
    );
    assert_eq!(
        call(&mut store, instance, "deep", &[Value::I32(10)]),
        Ok(MarkedValues::without_references(&[Value::I32(11)]))
    );
}

#[test]
fn traps() {
    let mut store = Store::new();
    let instance = instantiate(&mut store, "basics.wasm");
    assert_eq!(call(&mut store, instance, "trap", &[]), Err(Trap::Unreachable));
    assert_eq!(
        call(&mut store, instance, "out_of_bounds", &[]),
        Err(Trap::MemoryOutOfBounds)
    );
    assert_eq!(
        call(&mut store, instance, "recurse", &[Value::I32(0)]),
        Err(Trap::StackExhausted)
    );
    // The store still works after a trap.
    assert_eq!(
        call(&mut store, instance, "add", &[Value::I32(1), Value::I32(2)]),
        Ok(MarkedValues::without_references(&[Value::I32(3)]))
    );
}

#[test]
fn checks_bounds_of_other_memories_and_memory64() {
    let mut store = Store::new();
    let instance = instantiate(&mut store, "checked_memories.wasm");
    assert_eq!(
        call(
            &mut store,
            instance,
            "store_other",
            &[Value::I32(100), Value::I32(0x1234)]
        ),
        Ok(MarkedValues::default())
    );
    assert_eq!(
        call(&mut store, instance, "load_other", &[Value::I32(100)]),
        Ok(MarkedValues::without_references(&[Value::I32(0x1234)]))
    );
    // The store went to the other memory, not to memory 0.
    assert_eq!(
        call(&mut store, instance, "load_small", &[Value::I32(100)]),
        Ok(MarkedValues::without_references(&[Value::I32(0)]))
    );
    assert_eq!(
        call(&mut store, instance, "load_other", &[Value::I32(65533)]),
        Err(Trap::MemoryOutOfBounds)
    );
    assert_eq!(
        call(&mut store, instance, "store_wide", &[Value::I64(16), Value::I64(-5)]),
        Ok(MarkedValues::default())
    );
    assert_eq!(
        call(&mut store, instance, "load_wide", &[Value::I64(16)]),
        Ok(MarkedValues::without_references(&[Value::I64(-5)]))
    );
    assert_eq!(
        call(&mut store, instance, "load_wide", &[Value::I64(1 << 40)]),
        Err(Trap::MemoryOutOfBounds)
    );
    // An address and offset that wrap around 2^64 are out of bounds too.
    assert_eq!(
        call(&mut store, instance, "load_wide", &[Value::I64(-4)]),
        Err(Trap::MemoryOutOfBounds)
    );
    assert_eq!(
        call(&mut store, instance, "splat_other", &[Value::I32(100)]),
        Ok(MarkedValues::without_references(&[Value::I32(0x1234)]))
    );
    assert_eq!(
        call(&mut store, instance, "splat_other", &[Value::I32(65535)]),
        Err(Trap::MemoryOutOfBounds)
    );
    assert_eq!(
        call(&mut store, instance, "lane_wide", &[Value::I64(24)]),
        Ok(MarkedValues::without_references(&[Value::I32(-5)]))
    );
    assert_eq!(
        call(&mut store, instance, "lane_wide", &[Value::I64(65533)]),
        Err(Trap::MemoryOutOfBounds)
    );
    assert_eq!(
        call(&mut store, instance, "grow_wide", &[Value::I64(1)]),
        Ok(MarkedValues::without_references(&[Value::I64(1)]))
    );
    assert_eq!(
        call(&mut store, instance, "grow_wide", &[Value::I64(1 << 40)]),
        Ok(MarkedValues::without_references(&[Value::I64(-1)]))
    );
}

#[test]
fn catches_exceptions_from_webassembly_and_host_functions() {
    use libwasm_engine::types::{FuncType, ValType};
    let mut store = Store::new();
    let tag = store.allocate_tag(FuncType {
        params: vec![ValType::I32],
        results: vec![],
    });
    let thrower = store.allocate_host_function(
        FuncType {
            params: vec![ValType::I32],
            results: vec![],
        },
        std::rc::Rc::new(move |store: &mut Store, arguments: &[Value]| {
            let Value::I32(value) = arguments[0] else {
                unreachable!();
            };
            let exception = store.allocate_exception(tag, &[u64::from((value * 2) as u32)]);
            Err(Trap::UncaughtException(exception))
        }),
    );
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/exceptions.wasm");
    let module = libwasm_engine::compile(&std::fs::read(path).unwrap()).unwrap();
    let instance = store
        .instantiate(
            Arc::new(module),
            &[ExternValue::Tag(tag), ExternValue::Function(thrower)],
        )
        .unwrap();
    assert_eq!(
        call(&mut store, instance, "catch_own", &[Value::I32(7)]),
        Ok(MarkedValues::without_references(&[Value::I32(7)]))
    );
    assert_eq!(
        call(&mut store, instance, "catch_host", &[Value::I32(7)]),
        Ok(MarkedValues::without_references(&[Value::I32(14)]))
    );
    let Err(Trap::UncaughtException(exception)) = call(&mut store, instance, "uncaught", &[Value::I32(5)]) else {
        panic!("the exception should leave the interpreter");
    };
    assert_eq!(store.exception(exception).tag, tag);
    assert_eq!(store.exception(exception).payload, &[5]);
}

#[test]
fn checks_values_from_the_host_against_function_types() {
    use libwasm_engine::types::{FuncType, HeapType, RefType, ValType};
    let mut store = Store::new();
    let any = ValType::Ref(RefType {
        nullable: true,
        heap: HeapType::Any,
    });
    let reference = store.allocate_host_function(
        FuncType {
            params: vec![],
            results: vec![any],
        },
        std::rc::Rc::new(|_: &mut Store, _: &[Value]| Ok(MarkedValues::without_references(&[Value::I64(0x4141)]))),
    );
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/host_values.wasm");
    let module = libwasm_engine::compile(&std::fs::read(path).unwrap()).unwrap();
    let instance = store
        .instantiate(Arc::new(module), &[ExternValue::Function(reference)])
        .unwrap();
    let is_host_trap = |result: Result<MarkedValues, Trap>| matches!(result, Err(Trap::Host(_)));
    let traps =
        |store: &mut Store, name: &str, arguments: &[Value]| is_host_trap(call(store, instance, name, arguments));

    assert_eq!(
        call(&mut store, instance, "is_null", &[Value::Ref(0)]),
        Ok(MarkedValues::without_references(&[Value::I32(1)]))
    );
    assert!(traps(&mut store, "is_null", &[Value::I64(0x4141)]));
    assert!(traps(&mut store, "take_non_null", &[Value::Ref(0)]));
    assert!(traps(&mut store, "host_is_null", &[]));
    assert!(is_host_trap(store.invoke(reference, &[])));

    let takes_an_argument = store.allocate_host_function(
        FuncType {
            params: vec![ValType::I32],
            results: vec![],
        },
        std::rc::Rc::new(|_: &mut Store, arguments: &[Value]| {
            assert_eq!(arguments.len(), 1);
            Ok(MarkedValues::default())
        }),
    );
    assert!(is_host_trap(store.invoke(takes_an_argument, &[])));
    assert!(is_host_trap(store.invoke(takes_an_argument, &[Value::I64(1)])));
    assert_eq!(
        store.invoke(takes_an_argument, &[Value::I32(1)]),
        Ok(MarkedValues::default())
    );
}

#[test]
fn waits_on_shared_memory() {
    let mut store = Store::new();
    let instance = instantiate(&mut store, "shared_waits.wasm");
    // The location holds 0, not 1.
    assert_eq!(
        call(
            &mut store,
            instance,
            "wait",
            &[Value::I32(0), Value::I32(1), Value::I64(-1)]
        ),
        Ok(MarkedValues::without_references(&[Value::I32(1)]))
    );
    // Nobody notifies, so the wait times out after a millisecond.
    assert_eq!(
        call(
            &mut store,
            instance,
            "wait",
            &[Value::I32(0), Value::I32(0), Value::I64(1_000_000)]
        ),
        Ok(MarkedValues::without_references(&[Value::I32(2)]))
    );
    assert_eq!(
        call(&mut store, instance, "notify", &[Value::I32(0)]),
        Ok(MarkedValues::without_references(&[Value::I32(0)]))
    );
    assert_eq!(
        call(&mut store, instance, "or", &[Value::I32(8), Value::I32(6)]),
        Ok(MarkedValues::without_references(&[Value::I32(0)]))
    );
    assert_eq!(
        call(&mut store, instance, "or", &[Value::I32(8), Value::I32(9)]),
        Ok(MarkedValues::without_references(&[Value::I32(6)]))
    );
}

#[test]
fn wait_traps_in_an_agent_that_cannot_block() {
    let mut store = Store::new();
    store.can_block = false;
    let instance = instantiate(&mut store, "shared_waits.wasm");
    // Even where the value differs and nothing would block.
    for expected in [0, 1] {
        assert!(matches!(
            call(
                &mut store,
                instance,
                "wait",
                &[Value::I32(0), Value::I32(expected), Value::I64(0)]
            ),
            Err(Trap::Host(_))
        ));
    }
    assert_eq!(
        call(&mut store, instance, "notify", &[Value::I32(0)]),
        Ok(MarkedValues::without_references(&[Value::I32(0)]))
    );
}

#[test]
fn active_element_segments_point_nowhere_after_instantiation() {
    let mut store = Store::new();
    let instance = instantiate(&mut store, "element_segments.wasm");
    // The active segment's values went into the table and the segment was dropped: nothing points at its storage.
    let segments = &store.instance(instance).element_segments;
    assert!(segments[0].contents.is_null());
    assert_eq!(segments[0].length, 0);
    assert!(!segments[1].contents.is_null());
    assert_eq!(segments[1].length, 2);
    assert_eq!(
        call(&mut store, instance, "call", &[Value::I32(1)]),
        Ok(MarkedValues::without_references(&[Value::I32(7)]))
    );
    assert_eq!(
        call(&mut store, instance, "init", &[Value::I32(2)]),
        Ok(MarkedValues::default())
    );
    assert_eq!(
        call(&mut store, instance, "call", &[Value::I32(3)]),
        Ok(MarkedValues::without_references(&[Value::I32(7)]))
    );
}

#[test]
fn constant_arrays_too_large_for_memory_trap() {
    for name in ["huge_constant_arrays.wasm", "huge_constant_arrays_new.wasm"] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name);
        let module = libwasm_engine::compile(&std::fs::read(path).unwrap()).unwrap();
        let mut store = Store::new();
        // The length is 2^32 - 1: building the elements first aborted the process.
        assert!(store.instantiate(Arc::new(module), &[]).is_err(), "{name}");
    }
}

/// memory.atomic.wait waits where Atomics.wait does, on the waiter lists of the process, so that a notify of the address
/// from outside WebAssembly, as Atomics.notify does it, ends it.
#[test]
fn waits_end_with_wakes_from_outside_webassembly() {
    let (sender, receiver) = std::sync::mpsc::channel();
    let waiter = std::thread::spawn(move || {
        let mut store = Store::new();
        let instance = instantiate(&mut store, "shared_memory_export.wasm");
        let Some(ExternValue::Memory(memory)) = store.instance(instance).export("memory") else {
            panic!("no memory export");
        };
        sender.send(store.memory(memory).bytes().as_ptr() as usize).unwrap();
        // Ten seconds, which only a wake cuts short.
        call(
            &mut store,
            instance,
            "wait",
            &[Value::I32(8), Value::I32(0), Value::I64(10_000_000_000)],
        )
        .map(MarkedValues::into_vec)
    });
    let address = receiver.recv().unwrap() + 8;
    let start = std::time::Instant::now();
    loop {
        // Until the wait has started: a wake before it wakes nobody.
        // SAFETY: The word is in the memory of the store, which lives until the wait is over.
        let woken = ak::waiter_list::atomic_notify(unsafe { &*(address as *const std::sync::atomic::AtomicU32) }, 1);
        if woken == 1 {
            break;
        }
        assert!(
            start.elapsed() < std::time::Duration::from_secs(5),
            "the wait never started"
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert_eq!(waiter.join().unwrap(), Ok(vec![Value::I32(0)]));
}

#[test]
fn traps_on_ranges_that_wrap_around() {
    let mut store = Store::new();
    let instance = instantiate(&mut store, "wrapping_ranges.wasm");
    let wrapping_start = Value::I64(-256);
    assert_eq!(
        call(&mut store, instance, "fill", &[wrapping_start, Value::I64(512)]),
        Err(Trap::MemoryOutOfBounds)
    );
    assert_eq!(
        call(
            &mut store,
            instance,
            "copy",
            &[wrapping_start, Value::I64(0), Value::I64(512)]
        ),
        Err(Trap::MemoryOutOfBounds)
    );
    assert_eq!(
        call(
            &mut store,
            instance,
            "copy",
            &[Value::I64(0), wrapping_start, Value::I64(512)]
        ),
        Err(Trap::MemoryOutOfBounds)
    );
    assert_eq!(
        call(&mut store, instance, "table_fill", &[Value::I64(-2), Value::I64(4)]),
        Err(Trap::TableOutOfBounds)
    );
    assert_eq!(
        call(&mut store, instance, "fill", &[Value::I64(16), Value::I64(16)]),
        Ok(MarkedValues::default())
    );
}

#[test]
fn calls_between_the_tiers_with_many_values() {
    let run = |interpreted: bool| {
        let mut store = Store::new();
        if interpreted {
            store.disable_jit();
        }
        let instance = instantiate(&mut store, "wide_calls.wasm");
        call(&mut store, instance, "run", &[]).unwrap()
    };
    assert_eq!(run(false), run(true));
}

/// (func (export "spin") (loop (br 0)))
const LOOP_FOREVER: &[u8] = &[
    0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, 0x01, 0x04, 0x01, 0x60, 0x00, 0x00, 0x03, 0x02, 0x01, 0x00, 0x07,
    0x08, 0x01, 0x04, 0x73, 0x70, 0x69, 0x6e, 0x00, 0x00, 0x0a, 0x09, 0x01, 0x07, 0x00, 0x03, 0x40, 0x0c, 0x00, 0x0b,
    0x0b,
];

/// Runs LOOP_FOREVER in `store` while another thread interrupts the store.
fn interrupt_a_loop(mut store: Store, delay: std::time::Duration) {
    let module = libwasm_engine::compile(LOOP_FOREVER).unwrap();
    let instance = store.instantiate(Arc::new(module), &[]).unwrap();
    let word = store.stack_limit_word() as usize;
    let interrupter = std::thread::spawn(move || {
        std::thread::sleep(delay);
        // SAFETY: The store outlives this thread.
        let word = unsafe { &*(word as *const std::sync::atomic::AtomicU64) };
        word.store(
            libwasm_engine::abi::STACK_LIMIT_INTERRUPTED,
            std::sync::atomic::Ordering::Relaxed,
        );
    });
    assert_eq!(call(&mut store, instance, "spin", &[]), Err(Trap::StackExhausted));
    interrupter.join().unwrap();

    // NB: It stays that way.
    assert_eq!(call(&mut store, instance, "spin", &[]), Err(Trap::StackExhausted));
}

#[test]
fn another_thread_interrupts_an_interpreted_loop() {
    let mut store = Store::new();
    store.disable_jit();
    interrupt_a_loop(store, std::time::Duration::from_millis(50));
}

#[test]
fn another_thread_interrupts_a_compiled_loop() {
    // NB: The loop tiers up on the way there, wherever the JIT runs.
    interrupt_a_loop(Store::new(), std::time::Duration::from_millis(500));
}

/// Starts a memory.atomic.wait on a thread of its own, which `interrupt` can end, and returns the address of its word.
fn start_wait(
    timeout: i64,
    interrupt: Arc<ak::waiter_list::AgentWaiter>,
    disable_jit: bool,
) -> (usize, std::thread::JoinHandle<Result<Vec<Value>, Trap>>) {
    let (sender, receiver) = std::sync::mpsc::channel();
    let waiter = std::thread::spawn(move || {
        let mut store = Store::new();
        if disable_jit {
            store.disable_jit();
        }
        store.agent_waiter = Some(interrupt);
        let instance = instantiate(&mut store, "shared_memory_export.wasm");
        let Some(ExternValue::Memory(memory)) = store.instance(instance).export("memory") else {
            panic!("no memory export");
        };
        sender.send(store.memory(memory).bytes().as_ptr() as usize).unwrap();
        call(
            &mut store,
            instance,
            "wait",
            &[Value::I32(8), Value::I32(0), Value::I64(timeout)],
        )
        .map(MarkedValues::into_vec)
    });
    (receiver.recv().unwrap() + 8, waiter)
}

#[test]
fn another_thread_interrupts_a_wait() {
    for disable_jit in [false, true] {
        // No timeout, and ten minutes.
        for timeout in [-1, 600_000_000_000] {
            let interrupt = ak::waiter_list::AgentWaiter::new();
            let (_, waiter) = start_wait(timeout, interrupt.clone(), disable_jit);
            std::thread::sleep(std::time::Duration::from_millis(50));
            interrupt.interrupt();
            assert_eq!(waiter.join().unwrap(), Err(Trap::StackExhausted));
        }
    }
}

/// Only a wake ends a wait: it does not look at the word again.
#[test]
fn a_change_of_the_word_does_not_end_a_wait() {
    let interrupt = ak::waiter_list::AgentWaiter::new();
    let (address, waiter) = start_wait(300_000_000, interrupt, false);
    std::thread::sleep(std::time::Duration::from_millis(100));
    // SAFETY: The word is in the memory of the store, which lives until the wait is over.
    unsafe { &*(address as *const std::sync::atomic::AtomicU32) }.store(1, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(waiter.join().unwrap(), Ok(vec![Value::I32(2)]));
}

#[test]
fn knows_the_types_of_its_own_identities() {
    use libwasm_engine::types::{FuncType, HeapType, RefType, ValType};
    let mut store = Store::new();
    let reference_to = |identity| {
        ValType::Ref(RefType {
            nullable: true,
            heap: HeapType::Concrete(identity),
        })
    };
    assert!(store.knows_type(ValType::I32));
    assert!(!store.knows_type(reference_to(0)));

    store.allocate_host_function(
        FuncType {
            params: vec![],
            results: vec![],
        },
        std::rc::Rc::new(|_: &mut Store, _: &[Value]| Ok(MarkedValues::default())),
    );
    assert!(store.knows_type(reference_to(0)));
    assert!(!store.knows_type(reference_to(1)));
}

fn leb128_u32(mut value: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    loop {
        let mut byte = (value & 0x7f) as u8;
        value >>= 7;
        if value != 0 {
            byte |= 0x80;
        }
        bytes.push(byte);
        if value == 0 {
            return bytes;
        }
    }
}

fn wasm_section(id: u8, contents: &[u8]) -> Vec<u8> {
    let mut section = vec![id];
    section.extend(leb128_u32(contents.len() as u32));
    section.extend_from_slice(contents);
    section
}

// A module exporting pop32(i32) -> i32 and pop64(i64) -> i64, each a single
// popcnt instruction. The interpreter executes these with either the hardware
// POPCNT or the software fallback depending on the build.
fn popcount_module() -> Vec<u8> {
    let mut module = vec![0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00];
    let types = [0x02, 0x60, 0x01, 0x7f, 0x01, 0x7f, 0x60, 0x01, 0x7e, 0x01, 0x7e];
    module.extend(wasm_section(1, &types));
    module.extend(wasm_section(3, &[0x02, 0x00, 0x01]));

    let mut exports = vec![0x02];
    for (name, index) in [("pop32", 0u8), ("pop64", 1u8)] {
        exports.push(name.len() as u8);
        exports.extend_from_slice(name.as_bytes());
        exports.push(0x00);
        exports.push(index);
    }
    module.extend(wasm_section(7, &exports));

    let body32 = [0x00, 0x20, 0x00, 0x69, 0x0b];
    let body64 = [0x00, 0x20, 0x00, 0x7b, 0x0b];
    let mut code = vec![0x02];
    code.extend(leb128_u32(body32.len() as u32));
    code.extend_from_slice(&body32);
    code.extend(leb128_u32(body64.len() as u32));
    code.extend_from_slice(&body64);
    module.extend(wasm_section(10, &code));
    module
}

// A module exporting gt(i64, i64) -> i64, returning the first i64x2 lane of
// i64x2.gt_s, which is -1 when the first argument is greater and 0 otherwise.
fn i64x2_gt_module() -> Vec<u8> {
    vec![
        0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, 0x01, 0x07, 0x01, 0x60, 0x02, 0x7e, 0x7e, 0x01, 0x7e, 0x03,
        0x02, 0x01, 0x00, 0x07, 0x06, 0x01, 0x02, 0x67, 0x74, 0x00, 0x00, 0x0a, 0x12, 0x01, 0x10, 0x00, 0x20, 0x00,
        0xfd, 0x12, 0x20, 0x01, 0xfd, 0x12, 0xfd, 0xd9, 0x01, 0xfd, 0x1d, 0x00, 0x0b,
    ]
}

#[test]
fn executes_signed_i64_vector_comparisons() {
    let module = libwasm_engine::compile(&i64x2_gt_module()).unwrap();
    let mut store = Store::new();
    let instance = store.instantiate(Arc::new(module), &[]).unwrap();

    for (lhs, rhs, expected) in [
        (1i64, 0i64, -1i64),
        (0, 1, 0),
        (-1, 0, 0),
        (0, -1, -1),
        (i64::MAX, -1, -1),
        (i64::MIN, 0, 0),
        (i64::MIN, i64::MAX, 0),
        (0x1_0000_0000, 0xffff_ffff, -1),
        (0xffff_ffff, 0x1_0000_0000, 0),
        (-0x1_0000_0000, -0xffff_ffff, 0),
        (-0xffff_ffff, -0x1_0000_0000, -1),
    ] {
        assert_eq!(
            call(&mut store, instance, "gt", &[Value::I64(lhs), Value::I64(rhs)]),
            Ok(MarkedValues::without_references(&[Value::I64(expected)]))
        );
    }
}

#[test]
fn executes_population_counts() {
    let module = libwasm_engine::compile(&popcount_module()).unwrap();
    let mut store = Store::new();
    let instance = store.instantiate(Arc::new(module), &[]).unwrap();

    for (input, expected) in [
        (0u32, 0u32),
        (1, 1),
        (2, 1),
        (3, 2),
        (0x5555_5555, 16),
        (0xaaaa_aaaa, 16),
        (0x1234_5678, 13),
        (u32::MAX, 32),
    ] {
        assert_eq!(
            call(&mut store, instance, "pop32", &[Value::I32(input as i32)]),
            Ok(MarkedValues::without_references(&[Value::I32(expected as i32)]))
        );
    }

    for (input, expected) in [
        (0u64, 0u64),
        (1, 1),
        (0x5555_5555_5555_5555, 32),
        (0xaaaa_aaaa_aaaa_aaaa, 32),
        (0x0123_4567_89ab_cdef, 32),
        (0x8000_0000_0000_0001, 2),
        (u64::MAX, 64),
    ] {
        assert_eq!(
            call(&mut store, instance, "pop64", &[Value::I64(input as i64)]),
            Ok(MarkedValues::without_references(&[Value::I64(expected as i64)]))
        );
    }
}
