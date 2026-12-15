# Flap compiler baseline CPU support (`flapc-work`)

Status: implemented (2026-12-15); see section 9
Last updated: 2026-12-15

## Summary

`flapc` compiles Ladybird's WebAssembly interpreter
(`Libraries/LibWasm/Interpreter/interpreter.flap`) to machine code. The x86-64
output requires SSSE3 and SSE4.1, and uses SSE4.2, POPCNT, LZCNT and BMI1 only
when the build targets them, with baseline lowerings otherwise.
`Libraries/LibWasm/Engine` enforces that assumption at runtime with
`interpreter::check_cpu_features()`, called from `Store::create()`.

The rest of the browser can now be built for the oldest x86-64 baseline with
`LADYBIRD_MINIMAL_CPU_TARGET` (no SSE4.2, POPCNT or AVX). That is what makes it
run on a 2009 Core 2 Duo Penryn (SSSE3 and SSE4.1, but no SSE4.2/POPCNT/AVX).

This document defines what `flapc` must provide so the interpreter can be compiled
for that baseline, while normal and native builds keep the single-instruction
POPCNT path.

## 1. Scope

In scope:

- `flapc` x86-64 lowering for the `popcnt32` and `popcnt64` intrinsics.
- A `has_popcnt` compile option, its CLI flag, and the plumbing from
  `LibWasm/Engine/build.rs`.
- The runtime feature check in `LibWasm/Engine` and its interaction with the
  JIT gate.
- An audit of other SSE4.2-only instructions in the generated interpreter.

Out of scope:

- Enabling the Wasm JIT on pre-SSE4.2 CPUs. It stays disabled by
  `cpu_supports_jit()`.
- CPUs older than SSSE3/SSE4.1 (for example the 65 nm Merom Core 2).
- Changes to the default/native build's performance or code generation.
- The JavaScript JIT's CPU requirements.

## 2. Current implementation

| Concern | Location |
| --- | --- |
| Flap compile options | `Libraries/LibJS/Flap/src/lib.rs`, `CompileOptions` |
| `flapc` command line | `Libraries/LibJS/Flap/src/main.rs` |
| x86-64 instruction forms | `Libraries/LibJS/Flap/src/target/x86_64.rs` |
| x86-64 lowering and feature fallbacks | `Libraries/LibJS/Flap/src/target/x86_64/finalize.rs` |
| Emission state (`has_lzcnt`, `has_bmi1`, ...) | `Libraries/LibJS/Flap/src/target/finalize_support.rs` |
| Wasm intrinsic declarations | `Libraries/LibJS/Flap/src/intrinsic.rs` |
| Wasm engine build glue | `Libraries/LibWasm/Engine/build.rs` |
| Runtime CPU check | `Libraries/LibWasm/Engine/src/runtime/interpreter.rs` |
| Store creation | `Libraries/LibWasm/Engine/src/runtime/mod.rs` |
| JIT gate | `Libraries/LibWasm/Engine/src/runtime/jit.rs` |

### 2.1 What happens on a Penryn today

1. `Agent::the()` creates a `Store` on the first Wasm operation.
2. `Store::create()` calls `interpreter::check_cpu_features()`.
3. `missing_interpreter_cpu_features()` requires `ssse3`, `sse4.1`, `sse4.2`
   and `popcnt` on x86-64.
4. The Penryn has SSSE3 and SSE4.1 but not SSE4.2 or POPCNT, so the `assert!`
   in `check_cpu_features()` fires and the WebAssembly engine refuses to start.

The failure is deliberate: if the check were removed without changing the
generated code, the interpreter would execute a `popcnt` instruction and fault.

### 2.2 What already works for a missing feature

`finalize.rs` already has the pattern this change should follow:

- `CountLeadingZeros32/64` uses `lzcnt` when `emit.has_lzcnt`, otherwise
  `bsr` plus a zero guard and an xor. The zero guard is needed because `bsr`
  leaves its destination undefined for zero.
- `CountTrailingZeros32/64` uses `tzcnt` when `emit.has_bmi1`, otherwise
  `bsf` plus a zero guard.
- `PopulationCount32/64` originally had no such branch and always emitted
  `popcnt`. See section 9 for the completed fallback.

`LibWasm/Engine/build.rs` already derives `has_lzcnt` and `has_bmi1` from
`CARGO_CFG_TARGET_FEATURE`, so `-Ctarget-cpu=x86-64` produces the bit-scan
fallbacks and a native build produces the single instructions.

## 3. Requirements

The words MUST, SHOULD and MAY are used in the usual requirements sense.

### R1 — Add a `has_popcnt` compile option

`flapc::CompileOptions` MUST gain `pub has_popcnt: bool`.

- The value MUST default to `false` for an unconfigured compiler, consistent
  with `has_lzcnt` and `has_bmi1`.
- `flapc` MUST accept `--has-popcnt` on the command line.
- Every `CompileOptions` literal in the tree MUST be updated, including the
  test/default constructors in `lib.rs`, `target/finalize.rs` and
  `target/aarch64.rs` (the latter always `false`).

### R2 — Emit a software population count when POPCNT is unavailable

When `has_popcnt` is `false`, `NumericOperation::PopulationCount32` and
`PopulationCount64` MUST lower to a sequence that:

- contains no `popcnt`, no SSE4.2-only instruction and no AVX instruction;
- returns the mathematical population count for every input, including zero and
  all-ones, for both 32-bit and 64-bit widths;
- does not clobber registers that remain live after the operation;
- zero-extends a 32-bit result to 32 bits.

The sequence SHOULD use only instructions already exposed by the x86-64
lowering (`AluImmediate`, `AluRegister`, `ShiftImmediate`, `Move32Immediate`,
`Move64Immediate`, `Multiply*`).

### R3 — Keep the single instruction when POPCNT is available

When `has_popcnt` is `true`, `PopulationCount32/64` MUST keep the current
single `Opcode::PopulationCount` (`popcnt`) form.

Native, x86-64-v2, x86-64-v3 and x86-64-v4 builds MUST be unchanged in code
generation, size and performance.

### R4 — Derive the option from the Rust target features

`Libraries/LibWasm/Engine/build.rs` MUST set `has_popcnt` from
`CARGO_CFG_TARGET_FEATURE`, exactly as it does for `has_lzcnt` and `has_bmi1`:

```rust
let has_popcnt = architecture == flapc::Architecture::X86_64 && has_target_feature("popcnt");
```

Consequences that MUST hold:

- `-Ctarget-cpu=x86-64` (and `LADYBIRD_MINIMAL_CPU_TARGET`) produce
  `has_popcnt = false` and the software sequence.
- The default/native build produces `has_popcnt = true` and the `popcnt`
  instruction.
- Non-x86 architectures get `has_popcnt = false`; AArch64 uses its own
  population-count lowering.

### R5 — Make the runtime check match the generated code

`interpreter::check_cpu_features()` MUST NOT assert on a CPU that the generated
interpreter can run on.

- SSSE3 and SSE4.1 remain unconditionally required on x86-64 for now.
- `popcnt` MUST be required only when the interpreter was generated with
  `has_popcnt` (equivalently, when `cfg!(target_feature = "popcnt")` is true for
  the Wasm engine crate), using the same conditional pattern already used for
  `lzcnt` and `bmi1`.
- `sse4.2` MUST be required only if the audit in R8 finds an instruction that
  actually needs it; otherwise it is removed from
  `missing_interpreter_cpu_features()` and the comment is updated.
- The existing `lzcnt` and `bmi1` checks stay conditional.

The error message for a genuinely unsupported CPU MUST still name the missing
features and stay actionable.

### R6 — Do not change the JIT gate

`cpu_supports_jit()` MAY keep requiring SSE4.2 and POPCNT. On a Penryn it
returns `false`, and `jit.rs` already disables the JIT
(`options.enabled &= cpu_supports_jit()`). The interpreter remains the fallback.

### R7 — No regression in default builds

The change MUST NOT:

- add instructions or scratch registers to the `has_popcnt = true` path;
- change the ABI, result types or register conventions of `popcnt32`/`popcnt64`;
- change the generated code for `JavaScript` profile builds;
- change the default `flapc` CLI behaviour for existing callers.

### R8 — Audit other SSE4.2-only instructions

The x86-64 lowering MUST be audited for instructions that require SSE4.2
(for example `pcmpistri`, `pcmpestri`, `crc32`, or an implicit `-msse4.2`
code path).

- Any such instruction that the Wasm interpreter can execute MUST get a
  baseline fallback, or be removed from the interpreter.
- If no such instruction remains, SSE4.2 MUST be dropped from the runtime
  requirement and this document updated to say the old requirement was
  conservative.
- The audit SHOULD be recorded in the commit message or in this document.

## 4. Acceptance criteria

### 4.1 Static

- Compiling the interpreter with `has_popcnt = false` produces an object whose
  `wasm_interpreter` body contains no `popcnt` (and no SSE4.2-only mnemonic
  identified by R8).
- Compiling with `has_popcnt = true` still produces `popcnt`.
- `flapc` tests cover both modes.

### 4.2 Functional

- `i32.popcnt` and `i64.popcnt` return the correct result for at least:
  `0`, `1`, `2`, `3`, `0x5555...`, `0xAAAA...`, all-ones, and a spread of
  random values. The 32-bit result is checked as a 32-bit value.
- A Wasm module that executes `i32.popcnt`/`i64.popcnt` compiles, instantiates
  and runs; results match the spec.
- `Store::create()` succeeds on a baseline build; no assertion fires.

### 4.3 Platform

- Under `qemu-x86_64 -cpu Penryn-v1` (Penryn: SSSE3 + SSE4.1, no
  SSE4.2/POPCNT/AVX), the engine starts and runs a Wasm module.
- Under a native build (and under `-cpu` models with POPCNT), the `popcnt` path
  is still selected.
- `Tests/LibWasm` and the Wasm WPT tests pass on a native build and on the
  minimal build.
- A Flatpak and an APK built with `LADYBIRD_MINIMAL_CPU_TARGET=ON` can execute a
  Wasm module on Penryn.

Note for testers: QEMU's `core2duo`/`core2duo-v1` model is the 65 nm Merom and
does **not** have SSE4.1. Use `Penryn-v1` for the 2009 MacBook Pro.

### 4.4 Regression

- Default `flapc` output is byte-for-byte comparable for the instructions
  touched by this change (modulo addresses/labels).
- The native Wasm test suite has no new failures.

## 5. Implementation notes

These are suggestions, not requirements.

### 5.1 Option plumbing

1. `Libraries/LibJS/Flap/src/lib.rs`: add `pub has_popcnt: bool` to
   `CompileOptions`.
2. `Libraries/LibJS/Flap/src/main.rs`: add `--has-popcnt`, a local `has_popcnt`,
   and pass it into the `CompileOptions`.
3. `Libraries/LibJS/Flap/src/target/finalize_support.rs`: add
   `pub(crate) has_popcnt: bool` to `Emit` (next to `has_lzcnt`/`has_bmi1`).
4. `Libraries/LibJS/Flap/src/target/finalize.rs` and `target/aarch64.rs`: fill
   the field wherever `CompileOptions` becomes `Emit`.
5. `Libraries/LibWasm/Engine/build.rs`: detect `popcnt` and pass it.

### 5.2 Software population count

The `PopulationCount32 | PopulationCount64` arm in
`target/x86_64/finalize.rs` should mirror the `CountLeadingZeros`/
`CountTrailingZeros` arms:

```rust
PopulationCount32 | PopulationCount64 => {
    let [destination, source] = operands.physical_registers();
    if emit.has_popcnt {
        emit!(emit.output, X86_64; Opcode::PopulationCount(width) => [register destination, register source];);
    } else {
        // software sequence here
    }
}
```

A multiply-free 32-bit sequence, using the destination as the accumulator and a
scratch for the masks/shifted copies:

```text
x = x - ((x >> 1) & 0x55555555)
x = (x & 0x33333333) + ((x >> 2) & 0x33333333)
x = (x + (x >> 4)) & 0x0F0F0F0F
x = (x + (x >> 8) + (x >> 16)) & 0x3F
```

The 64-bit sequence uses 64-bit constants and:

```text
x = x - ((x >> 1) & 0x5555555555555555)
x = (x & 0x3333333333333333) + ((x >> 2) & 0x3333333333333333)
x = (x + (x >> 4)) & 0x0F0F0F0F0F0F0F0F
x = (x + (x >> 8) + (x >> 16) + (x >> 32)) & 0x7F
```

The multiply variant (`x * 0x01010101 >> 24`, or the 64-bit equivalent) is
also acceptable if a scratch register is available; `push_multiply` and the
`Multiply*` opcodes already exist. Prefer whichever needs the fewest live
temporaries and the least register pressure.

`AluImmediate` takes an `i64`, so the 32-bit masks fit directly. For the 64-bit
masks, load with `Opcode::Move64Immediate` into a scratch and use
`AluRegister`. The lowering must not assume the source register is dead unless
the operand allocator guarantees it for unary intrinsics; if it is not
guaranteed, copy the source to the destination first.

### 5.3 Runtime check

Change `missing_interpreter_cpu_features()` along these lines:

```rust
let mut missing = missing_cpu_features!("ssse3", "sse4.1");
if cfg!(target_feature = "sse4.2") {
    missing.extend(missing_cpu_features!("sse4.2"));
}
if cfg!(target_feature = "popcnt") {
    missing.extend(missing_cpu_features!("popcnt"));
}
if cfg!(target_feature = "lzcnt") {
    missing.extend(missing_cpu_features!("lzcnt"));
}
if cfg!(target_feature = "bmi1") {
    missing.extend(missing_cpu_features!("bmi1"));
}
missing
```

The `cfg!` values and the `build.rs` feature detection must agree, because both
come from the same `CARGO_CFG_TARGET_FEATURE`.

### 5.4 Tests

- Add a `flapc` unit test that compiles a small `flap` input with
  `has_popcnt = false` and inspects the disassembly/assembly, plus one with
  `has_popcnt = true`.
- Add `Tests/LibWasm` cases for `i32.popcnt`/`i64.popcnt` if they are not
  already covered by the spec tests.
- Add a QEMU smoke job (optional CI) using `-cpu Penryn-v1` for the minimal
  build.

## 6. Non-goals

- Making the JIT run on Penryn. The interpreter is the supported path.
- Supporting CPUs without SSSE3/SSE4.1.
- Replacing `flapc`'s register allocator or IR.
- Changing the default/native build to the baseline.
- Fixing the same limitation in the JavaScript JIT.

## 7. Risks and open questions

- **Register pressure.** The unary lowering receives `[destination, source]`.
  The software sequence needs at least one scratch for shifted copies and
  masks. The implementation must either obtain a scratch from the emitter or
  use a sequence that fits in the two registers.
- **SSE4.2 audit.** The current runtime check names SSE4.2, but the Flap source
  only shows an explicit POPCNT use. The requirement exists because the
  generated code might use SSE4.2 for string/memory work. If the audit finds
  nothing, dropping SSE4.2 is a one-line change; if it finds something, that
  instruction needs its own fallback.
- **Performance.** Software popcount is slower than a single `popcnt`. That is
  acceptable on pre-v2 CPUs, and the fast path is unchanged.
- **Feature agreement.** `build.rs` and `check_cpu_features()` must derive the
  same feature set. A mismatch would either assert unnecessarily or emit an
  unsupported instruction.
- **Other callers of `flapc`.** JavaScript profile builds also construct
  `CompileOptions`; they must keep `has_popcnt = false` unless their target
  genuinely supports POPCNT, and must not accidentally inherit the Wasm
  engine's setting.

## 8. File map

- `Libraries/LibJS/Flap/src/lib.rs` — `CompileOptions`, defaults, tests.
- `Libraries/LibJS/Flap/src/main.rs` — `flapc` CLI.
- `Libraries/LibJS/Flap/src/intrinsic.rs` — `popcnt32`, `popcnt64`.
- `Libraries/LibJS/Flap/src/target/x86_64.rs` — opcode forms, including
  `PopulationCount`.
- `Libraries/LibJS/Flap/src/target/x86_64/finalize.rs` — lowering, including
  the existing `clz`/`ctz` fallbacks.
- `Libraries/LibJS/Flap/src/target/finalize_support.rs` — `Emit` feature flags.
- `Libraries/LibWasm/Engine/build.rs` — target feature detection.
- `Libraries/LibWasm/Engine/src/runtime/interpreter.rs` —
  `check_cpu_features()`, `cpu_supports_jit()`.
- `Libraries/LibWasm/Engine/src/runtime/mod.rs` — `Store::create()`.
- `Libraries/LibWasm/Engine/src/runtime/jit.rs` — JIT gate.
- `Libraries/LibWasm/Interpreter/interpreter.flap` — `I32Popcnt`/`I64Popcnt`
  handlers.

## 9. Implementation status

Implemented in the SDE fork on 2026-12-14 and completed on 2026-12-15:

- `CompileOptions` has `has_popcnt` and `has_sse4_2`; `flapc` accepts
  `--has-popcnt` and `--has-sse4-2`, and every `CompileOptions` literal in the
  tree is updated. The JavaScript profile compiler in
  `Libraries/LibJS/Rust/build.rs` keeps both features false.
- `Libraries/LibWasm/Engine/build.rs` derives `has_popcnt` and `has_sse4_2`
  from `CARGO_CFG_TARGET_FEATURE`.
- `Libraries/LibJS/Flap/src/lib.rs` selects the software population-count
  operations in `Compiler::lower` only for x86-64 when `has_popcnt` is false,
  and `GreaterSignedI64Software` when `has_sse4_2` is false. The hardware
  `PopulationCount32`/`PopulationCount64` and `GreaterSignedI64` operations
  keep their original single-instruction descriptions with no scratch
  operands, so builds that target the features are unchanged.
- `Libraries/LibJS/Flap/src/target/x86_64/finalize.rs` lowers
  `PopulationCount32Software` to a 32-bit parallel bit count using `R11` as a
  scratch, and `PopulationCount64Software` to a 64-bit sequence using `R11`
  and `RAX` (the 64-bit masks are loaded with `movabs`).
- `GreaterSignedI64Software` implements signed 64-bit lane compare without
  `pcmpgtq`: high 32-bit lanes are compared signed with `pcmpgtd` and checked
  for equality with `pcmpeqd`; low 32-bit lanes are compared unsigned with
  SSE4.1 `pmaxud` followed by `pcmpeqd` and an inverted mask; the results are
  combined as `high_gt | (high_eq & low_gt)`. Lane duplication uses `pshufd`,
  and three fixed XMM scratch registers carry the intermediates.
- `interpreter::check_cpu_features()` requires SSSE3 and SSE4.1 on x86-64 and
  requires SSE4.2, POPCNT, LZCNT and BMI1 only when the build targets them.
  `cpu_supports_jit()` still requires SSE4.2 and POPCNT, so the JIT stays
  disabled on Penryn and the interpreter runs.
- SSE4.2 audit: the initial audit missed the explicit `v128_gt_s_i64` lowering
  to `pcmpgtq`. The WebAssembly interpreter uses it for `i64x2.gt_s` and the
  other signed i64 lane comparisons, and for the sign masks in `i64x2.abs` and
  `i64x2.shr_s`. On Penryn `pcmpgtq` raises `SIGILL`; the r2 APK reproduced
  this by crashing the WebContent process when a page executed
  `i64x2.gt_s`. The x86-64 backend now uses the software lowering whenever
  `has_sse4_2` is false. No other SSE4.2-only instruction remains in the
  generated interpreter.
- Tests: `Libraries/LibJS/Flap/tests/wasm_profile.rs` gained
  `compares_signed_i64_vectors_without_sse4_2`, which checks that the
  `has_sse4_2 = false` lowering uses no `pcmpgtq` and that the hardware path
  still emits it, plus the earlier `counts_bits_without_popcnt`.
  `Libraries/LibWasm/Engine/tests/execution.rs` gained
  `executes_signed_i64_vector_comparisons`.
- Local validation for a musl build with `-Ctarget-cpu=x86-64`: the generated
  interpreter contains zero `pcmpgtq` and zero `popcnt` instructions, and the
  full `libwasm_engine` `execution` suite (20 tests, including both new tests)
  passes under `qemu-x86_64 -cpu Penryn-v1`. The Flap test suite also passes,
  including the new vector-compare test.
