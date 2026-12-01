---
name: waveq
description: Query VCD/FST/GHW waveform dumps from the CLI instead of writing an ad-hoc parser. Use to find signals and the clock, sample values by cycle, list value changes, tabulate cycles, compare a golden model against a DUT across many signal pairs (align/compare, two dumps or a golden-value file, delta/bit masks), and cut a small VCD window out of a huge dump.
---

# waveq — waveform queries for RTL debugging agents

The tool is `waveq` (installed in `~/.local/bin`, source and fixtures in
`~/Projects/waveform-query`). Run `waveq --help` or `waveq <command> --help` for
the full option list.

`waveq` answers questions about VCD/FST/GHW dumps from the command line so you
never have to write an ad-hoc parser. Parsing is done by
[`wellen`](https://crates.io/crates/wellen) (VCD, FST, GHW); bit-split VCD
vectors are merged by wellen into derived signals.

**Not supported:** Vivado WDB/WLF and Verdi FSDB (closed formats). See
[format conversion](#format-conversion) for `open_vcd`/`log_vcd` recipes.

## Conventions you must know before interpreting output

* **Cycle numbering**: cycle `c` is the tick of the `c`-th resolved clock edge
  (default `posedge`), cycle 0 = first edge in the file. **Sampling is
  post-edge**: a register that loads exactly at the edge is visible in that
  cycle. A tick before the first edge has no cycle (`-` in text, `null` in
  JSON). `--anchor NAME` redefines cycle 0 as the first cycle where `NAME` is
  `1`; it shifts *every* cycle-indexed command, so `compare` and the following
  `table`/`changes` always agree (the header then reports `a_cycle_origin`).
* **Two sides**: `-f` is side A. Side B is either a second dump (`--b-file`,
  with `--b-clock` for its own clock) or a file of expected values
  (`--map A=@golden.csv:cycle,value`). `--b-cycle-offset N` skips B's first `N`
  cycles and `--b-anchor NAME` redefines B's cycle 0, for runs with different
  preambles. `--b-*` flags are rejected by the single-dump commands instead of
  being ignored.
* **Shifting cycle numbers**: `--cycle-offset N` (side A) and `--b-cycle-offset N`
  (side B) skip a file's first `N` cycles, so local cycle `N` is reported as
  cycle 0 and cycle `local + N` as `local`... in other words every reported cycle
  is the local cycle minus `N`. A window written by `cut` can therefore be read
  with the source's numbering via `--cycle-offset -<from_cycle>`.
* **Times**: `<N><unit>` (`10ns`, `1.5us` is rejected — only integers) converts
  exactly to ticks; a bare integer is a tick count. Conversions that are not an
  integral number of ticks are errors, never rounded. Output times use the
  largest unit that divides exactly (`135ns`, not `135000ps`).
* **Values**: `--radix` (default `auto` = `bin` for 1-bit, `hex` otherwise).
  Every JSON value record carries the canonical `bits` string as well as the
  rendered `value`, so no information is lost to radix choice. `dec` renders
  at any width (exact, unsigned or two's complement) and renders `x` for any
  `x`/`z` bit. Numeric comparison and deltas are exact at any width too; a
  delta that does not fit a JSON integer is emitted as a string.
* **Signedness**: VCD/FST carry none, so `reg signed [7:0]` is *unsigned*
  unless you say otherwise. Precedence: `--signed-sig`/`--unsigned-sig` >
  bare `--signed`/`--unsigned` > config `[types]` > dumped type info
  (`integer`, VHDL `signed`/`unsigned`) > unsigned. Use `signals` (column
  `signed`) or `signal` (`signed_source`) to see what was applied.
* **Divergence cycles** are reported in the **DUT (B-side) cycle** where the
  wrong value is observed; the A-side cycle is in `a_cycle`/`b_cycle` columns.
  With `compare --map A=B:3`, a divergence is reported at `b_cycle = a_cycle+3`.
* **Exit codes**: `0` no divergence / success, `1` divergence found, `2`
  usage, IO, parse, config or clock error. `unpaired` transfers never cause a
  non-zero exit by themselves.

## The golden-vs-pipelined workflow

1. **Find the two signals.**
   `waveq -f dump.vcd signals --match 'tb_top.*' --match '*y*'`
   → `full_name width var_type direction encoding signed index` per signal.
2. **Establish the cycle base.**
   `waveq -f dump.vcd clock`
   → `clock: tb_top.clk (posedge edge, 46 edges, 5ns (tick 5000)..455ns (tick 455000), period 10ns (tick 10000), regular, detected by name)`
   Check `regular: true`; if the detected clock is wrong, pass `--clock NAME`.
3. **Discover the pipeline latency** with a shift scan, restricted to a window
   where the design is not stalled.
   `waveq -f dump.vcd align --a tb_top.ref_y --b tb_top.q3 --shifts 0..=8 --from-cycle 0 --to-cycle 19`
   → `best_shift: 3`, `best_mismatches: 1`, `ambiguous: false`
4. **Compare at that shift** and read the first divergence.
   `waveq -f dump.vcd compare --map tb_top.ref_y=tb_top.q3 --auto-shift --from-cycle 0 --to-cycle 19`
   → `cycle 13  time 135ns  a_cycle 10  b_cycle 13  a 02c  b 02d  cmp mismatch`
5. **Add context at the divergence.**
   `waveq -f dump.vcd compare --map tb_top.ref_y=tb_top.q3:3 --probe tb_top.a,tb_top.stall`
   → the first row is the divergent cycle with the input values that drove the
   expected value (`probe_tb_top.a 0b`, `probe_tb_top.stall 0`).
   Then `waveq -f dump.vcd table --at-cycle 13 --context 2 --signal tb_top.ref_y,tb_top.q1,tb_top.q2,tb_top.q3`
   → `13 135ns 038 034 030 02d` + surrounding cycles.
6. **Localise the failing stage** by comparing every stage against the
   reference with the stage's own latency (`--map` is repeatable; the pairs are
   merged into one sorted divergence list).
   `waveq -f dump.vcd compare --map tb_top.ref_y=tb_top.q1:1 --map tb_top.ref_y=tb_top.q2:2 --map tb_top.ref_y=tb_top.q3:3 --from-cycle 0 --to-cycle 19`
   → `pair 0 (q1, shift 1) status ok`; `pair 1 (q2, shift 2) divergent, first_divergent_cycle 12`;
   `pair 2 (q3, shift 3) divergent, first_divergent_cycle 13`.
   The earliest divergent stage (here `q2` at cycle 12, the stage with the
   injected fault) is the culprit; later stages only show the propagated effect.
7. **When a stall/enable exists, use transfers mode.** A global clock enable
   makes a fixed cycle shift wrong while the pipeline refills; only the
   valid/ready-gated event streams stay comparable.
   `waveq -f dump.vcd compare --align transfers --in-valid tb_top.in_valid --out-valid tb_top.out_go --map tb_top.ref_y=tb_top.q3`
   → `transfer 10  a_cycle 10  b_cycle 13`, summary `a_events 34 b_events 31 paired 31 unpaired 3`,
   exit code 1.
   `unpaired` equals the pipeline depth for a correct design (the last accepted
   inputs have no output event yet). If `unpaired` differs between two runs of
   the same design, a transfer was swallowed or duplicated — that is a real
   bug even when every compared value matches.
   Pass the **gated** output valid (or a `--out-ready`): a held output is not a
   new transfer, so counting `ov` alone during a stall produces phantom
   divergences.

## The composition workflow (many signals, one dump)

When a golden model is a *structural composition* of the same blocks as the DUT
(one dump, two scopes, same leaf names), the question is not "what is the
latency" but "which internal signal goes wrong first":

1. Pair every stage in one command instead of writing 20 `--map`s:
   ```sh
   waveq -f dump.vcd compare --pair-scopes dut,ref --shift 0
   ```
   (equivalent: `--map-glob 'dut.*=ref.*'`, or, in the config,
   `[compare.pairs]` with `"dut.*" = "ref.*"`). Signals that exist on one side
   only are reported (`unpaired_a_signals`, `unpaired_b_signals` plus a stderr
   note) — a missing pair would otherwise be a missing answer. Pairing is by
   leaf name; with repeated leaf names (e.g. `dut.lane0.x` and `dut.lane1.x`)
   the command says so and `--pair-by path` pairs by relative path instead.
2. Read the `pairs:` table's `first_divergent_cycle` column and sort by it: the
   earliest divergent stage is the first candidate, everything later is usually
   propagation. `waveq -f dump.vcd signals --tree` shows the scope structure
   that the pairing is built on.
3. Add magnitude with `--delta`: rows carry `delta` (`b - a`, each side
   interpreted with its own signedness) and `bits_differ` (`a xor b` as hex);
   the `pairs:` table carries `max_abs_delta` and `max_bits_differ`. "Off by
   one sample" and "one bit flipped" then look different immediately.
4. Turn a metric into the rule where that is what you mean: `--max-delta N`
   treats `|b - a| > N` as the divergence instead of exact equality
   (the header echoes the rule), which is how a documented tolerance is
   expressed.
5. Walk the bug back stage by stage: pair the stage's own *inputs* next (they
   should be equal if the stage above them is), and read the mechanism with
   `table --cycles A..B --signal <both sides + the enable>`; `--probe-at
   b-cycle` samples probes at the divergent cycle, `--probe-at a-cycle`
   (default) at the cycle that produced the expected value.
6. Dump the driven inputs (`ce`, `rst`, `tvalid`, `tready`) into the same file.
   A dump with only internal signals cannot say "this diverged on the first
   stall", and `table` rows stay uninterpretable without them.
7. When the recovery is worth keeping: `waveq -f big.vcd cut --cycles A..B
   --signal 'dut.*,ref.*,tb.ce' -o small.vcd` writes a small self-contained
   dump (the resolved clock is always included so the cycle numbers survive),
   ready to attach to a bug report or commit as a regression fixture.

## Commands

Global options work before or after the subcommand:
`-f/--file PATH`, `--b-file PATH`, `--config PATH`, `--no-config`,
`--clock NAME|none`, `--b-clock NAME`, `--b-cycle-offset N`, `--anchor NAME`,
`--b-anchor NAME`, `--expect-file PATH`, `--edge posedge|negedge|both`,
`--radix auto|bin|hex|oct|dec`, `--signed`, `--unsigned`,
`--signed-sig NAME`, `--unsigned-sig NAME`, `--format text|json|jsonl`,
`--max-rows N`, `--quiet`.

`--format text` prints `key: value` header lines and one aligned table;
`json` prints one document; `jsonl` prints one object per line, starting with a
`{"record":"header",...}` line for commands that have a header block
(`align`, `compare`) and ending with `{"record":"footer",...}` when there are
summary fields. Named tables (`pairs`, `candidates`, `resolved`, …) appear
under their own key/record name.

| command | purpose |
|---|---|
| `info` | file format, version, timescale, counts, tick range |
| `scopes` | scope tree with direct var/scope counts |
| `signals` | signal list with width, type, direction, signedness |
| `signal NAME` | one signal: encoding, change statistics, first/last change |
| `clock` | resolved clock: edges, period, regularity, candidates |
| `config` | effective config after discovery/merge, plus resolved signals |
| `value` | value(s) at a time or cycle |
| `changes` | value-change list per signal |
| `table` | per-cycle table of sampled signals |
| `align` | shift scan: mismatches per candidate shift |
| `compare` | compare pairs, report every divergent cycle/transfer |
| `cut` | write a cycle window of a dump as a small VCD |
| `run FILE\|@NAME` | run a Lua script (`[scripts]` entry with `@NAME`) |
| `eval CODE` | run inline Lua |

### info

```
waveq -f dump.vcd info --full --with-clock
file: dump.vcd
format: vcd
timescale: 1ps
scopes: 2
vars: 20
tick_count: 93
first_tick: 0
first_time: 0s
last_tick: 460000
last_time: 460ns
clock: tb_top.clk (posedge edge, 46 edges, 5ns (tick 5000)..455ns (tick 455000), period 10ns (tick 10000), regular, detected by name)
```

`--full` reads the body (tick range); `--with-clock` adds the clock summary
(named `--with-clock` because `--clock` is the global clock selector).

### scopes

```
waveq -f dump.vcd scopes --depth 0
full_name depth<=0 type   vars scopes
tb_top    0        module 17   1
```

`--depth N` limits depth (top-level scopes are depth 0), `--match GLOB` filters
full names, `--max-rows` caps rows (`truncated: true` is reported).

### signals

```
waveq -f dump.vcd signals --match 'tb_top.q*' --scope tb_top
full_name width var_type direction encoding     signed index
tb_top.q1 9     reg      unknown   bitvector(9) false  8:0
tb_top.q2 9     reg      unknown   bitvector(9) false  8:0
tb_top.q3 9     reg      unknown   bitvector(9) false  8:0
```

`--count` prints only `count: N`. `--tree` prints the scope structure with
direct counts and indents each signal under its scope — the fastest way to see
which `dut.*`/`ref.*` names can be paired (and `--scope PREFIX` roots the tree
at one scope). `twos/complement` types are not invented: use `--signed` or
`[types]`.

### signal

```
waveq -f dump.vcd signal tb_top.q3
full_name: tb_top.q3
width: 9
changes: 32
distinct_values: 32
transitions: 31
first_change: 0s (tick 0, cycle -, 000)
last_change: 455ns (tick 455000, cycle 45, 07c)
signed_source: inferred
```

`--bits 7:4` inspects a slice.

### clock

```
waveq -f dump.vcd clock
clock: tb_top.clk (posedge edge, 46 edges, 5ns (tick 5000)..455ns (tick 455000), period 10ns (tick 10000), regular, detected by name)
```

Detection: 1-bit signals whose leaf name contains `clk`/`clock` and that have
≥ 4 edges, ranked by edge count. With no name match it falls back to any 1-bit
signal with ≥ 8 edges and prints a note; if that also fails it errors and lists
the 1-bit signals by edge count. `--clock none` is accepted by `changes` and
`table` (tick/time-only output) and is rejected by the cycle-indexed commands.
`--list` prints only the candidate table.

### config

```
waveq -f dump.vcd --config .waveq.toml config
config: .waveq.toml
file: sim/dump.fst
key            signal      width signed radix source
types.tb_top.sn tb_top.sn  8     true   dec   config
wave.clock     tb_top.clk  1     false  auto  inferred
resolved: 3 signals
```

Without a wave file the merged config is printed with `resolved: null`.
Unresolvable names are errors with suggestions.

### value

```
waveq -f dump.vcd value --cycle 13 --signal tb_top.ref_y,tb_top.q3
signal       cycle tick   time  value bits
tb_top.ref_y 13    135000 135ns 038   000111000
tb_top.q3    13    135000 135ns 02d   000101101
```

`--at <TIME|tick>` or `--cycle N` (exactly one). `--at` also reports the cycle
when the clock can be resolved; a tick before the first edge gives `cycle -`.

### changes

```
waveq -f dump.vcd changes --signal tb_top.ref_y --from-cycle 0 --to-cycle 3
cycle time signal       value bits
0     5ns  tb_top.ref_y 004   000000100
1     15ns tb_top.ref_y 008   000001000
2     25ns tb_top.ref_y 00c   000001100
3     35ns tb_top.ref_y 010   000010000
```

Range flags: `--from-cycle/--to-cycle`, `--from/--to` (time/tick), `--delta`
(adds `delta_cycles`), `--no-initial` (drops each signal's initial value),
`--at-edges-only` (keeps changes exactly at a clock edge — the synchronous
view). Bounds that are pre-edge are simply excluded (rows keep
`"pre_clock": true`).

### table

```
waveq -f dump.vcd table --at-cycle 13 --context 2 --signal tb_top.ref_y,tb_top.q1,tb_top.q2,tb_top.q3
cycle time  tick   tb_top.ref_y tb_top.q1 tb_top.q2 tb_top.q3
11    115ns 115000 030          02c       028       024
12    125ns 125000 034          030       02d       028
13    135ns 135000 038          034       030       02d
14    145ns 145000 03c          038       034       030
15    155ns 155000 040          03c       038       034
```

Ranges: `--cycles 11..15`, `--from-cycle/--to-cycle`, `--at-cycle N --context K`,
`--time 125ns..145ns`, or `--query NAME` from `[queries]`. The default range is
the whole dump, capped by `--max-rows` (default 50) with `truncated: true`.
With `--clock none` rows are time-table ticks instead of cycles.

### align

```
waveq -f dump.vcd align --a tb_top.ref_y --b tb_top.q3 --shifts 0..=8 --from-cycle 0 --to-cycle 19
shift compared mismatches first_divergent_cycle first_divergent_time
0     20       20         0                     5ns      # 8 shifts scanned; only two shown
3     17       1          13                    135ns
best_shift: 3
best_mismatches: 1
ambiguous: false
```

Cycles mode compares `a[c]` with `b[c+shift]` for `c` inside the window
(`--from-cycle/--to-cycle`, so both indices stay in range). `--gate NAME`
restricts compared cycles to those where the gate is `1`.
Transfers mode (`--align transfers --in-valid X [--in-ready Y] --out-valid Z
[--out-ready W]`) compares event `k` of the A stream with event `k+shift` of the
B stream; `--gate` is rejected there. `best_shift` = smallest shift with the
fewest mismatches; `ambiguous: true` means several shifts align equally well, so
the latency is not identifiable from this pair. Each row carries
`max_abs_delta`, and `--max-delta N` makes `|b - a| > N` the mismatch rule (a
shift scan against a documented tolerance rather than exact equality). Exit `0`
when `best_mismatches == 0`, else `1`.

### cut

```
waveq -f big.vcd cut --cycles 2040..2100 --signal 'dut.*,ref.*,tb.ce,tb.rst' -o small.vcd
file: big.vcd
clock: tb.clk
from_cycle: 2040
to_cycle: 2100
from_tick: 20405
to_tick: 21005
signals: 84
changes: 1747
output: small.vcd
```

`--signal` accepts specs, `@group`, and globs (`*`/`?`); `--all` or no
`--signal` keeps every signal. Bounds are never clamped — a cycle outside the
dump is an error. The resolved clock is always included so the cut keeps the
same cycle numbering. Without `-o` the VCD goes to **stdout** and the summary to
stderr, so `waveq cut … > small.vcd` stays clean for every `--format`.
Bit-sliced selections (`NAME[msb:lsb]`) are rejected rather than silently
widened.

The cut keeps an edge that falls exactly on the window start, so its cycle 0 is
the source's `from_cycle`. To read the window with the source's
cycle numbers (e.g. to paste the same `--cycles` bounds), pass
`--cycle-offset -<from_cycle>`; the summary prints a ready-to-paste `read_with`
line. Values are copied, never resampled: ticks, timescale and bit patterns are
the source's.

### compare

```
waveq -f dump.vcd compare --map tb_top.ref_y=tb_top.q3 --auto-shift --from-cycle 0 --to-cycle 19
cycle time  a_cycle b_cycle pair a   b   cmp      a_at b_at
13    135ns 10      13      0    02c 02d mismatch 55ns 55ns
pairs:
pair a            b         shift align  compared mismatches x_involved skipped first_divergent_cycle first_divergent_time status
0    tb_top.ref_y tb_top.q3 3     cycles 17       1          0          0       13                    135ns                divergent
```

* `--map A=B[:SHIFT]` is repeatable; `--check NAME` uses a `[checks]` entry;
  CLI `--map`s are *appended* to a check's pair, and any CLI flag overrides the
  check's field (including `--shift`).
* In cycles mode a pair **must** have a shift (`A=B:3`, the check entry, or
  `--auto-shift`). Without it the command errors: a silent 0 would compare
  pipelined values against each other as if the latency were zero.
* `--cmp bit-exact` (default) compares canonical bit strings (equal widths
  required — use `--cmp numeric` for width-agnostic comparison);
  `--cmp numeric` interprets each side with its own signedness and width and
  compares as an integer (reals/strings are never coerced).
* `--x mismatch` (default) counts an `x`/`z`-involved unit as a divergence
  labeled `x-involved`; `--x wildcard` treats it as neither a match nor a
  divergence but still counts `x_involved`.
* `--probe NAME` adds a column per signal sampled at the row's A-side cycle by
  default; `--probe-at b-cycle` samples at the divergent (DUT) cycle instead,
  which is what you want when reading `ce`/`tready` *at* the divergence.
  `--at-edges-only` keeps only rows whose values changed exactly at an edge;
  `--first-only`/`--max-rows` (default 20) trim rows.
* `--pair-scopes A,B` / `--pair-by leaf|path` / `--map-glob 'A.*=B.*'` build
  many pairs from matching names (see the composition workflow above).
* `--delta` adds `delta` and `bits_differ` columns; every pair always reports
  `max_abs_delta` and `max_bits_differ`.
* `--max-delta N` makes `|b - a| > N` the divergence rule (numeric
  interpretation of bit-vectors, even with the default `--cmp bit-exact`).
* Side B can be a file of golden values instead of a signal:
  `--map dut.dout=@golden.csv:cycle,dout` (CSV/JSONL, `--expect-file PATH` lets
  you write `--map dut.dout=@:cycle,dout`). Covers the "the model logged its
  outputs" case; values are validated up front (a value that does not fit the
  compared width is an error, not a silent skip) and cycles the file does not
  cover are counted as `skipped`, never as matches.

### run / eval

The declarative commands answer questions that already have a flag. For the
data-dependent ones — "first cycle where `out != f(inputs[-3:])`", a hand-rolled
scoreboard, a sweep over a knob — run Lua 5.4 against the loaded dump:

```sh
waveq -f dump.vcd eval 'local y = wave.signal("tb_top.ref_y")
  wave.emit{cycle = 13, value = y:value(13), int = y:int(13)}
  return y:int(13) == 56'
# rows: {"cycle": 13, "value": "038", "int": 56}
```

`run FILE` runs a file, `run @NAME` a `[scripts]` entry, `eval CODE` inline
code. Emitted rows go through the normal document printer, so `--format
text|json|jsonl` behave as elsewhere.

```
wave.sides()                     -- {'a'} or {'a','b'}
wave.path([side])  wave.info()
wave.clock([side])               -- same fields as `clock --format json`
wave.cycles([side])  wave.last_cycle([side])
wave.tick(cycle, [side])         -- nil outside 0..=last_cycle
wave.time(tick)                  -- "135ns"
wave.signals([pattern], [side])  -- signal records, pattern is a glob
wave.signal(name, [side])        -- handle: NAME or NAME[msb:lsb]

  handle fields   name spec width signed radix kind direction index
  handle methods  :at(c)        {cycle, tick, time, value, bits, has_x}
                  :at_tick(t)   same, without cycle
                  :bits(c)      canonical bits, nil without a value
                  :value(c[,radix])  rendered ("auto|bin|hex|oct|dec")
                  :int(c)       Lua integer, nil for x/z or no value
                  :is_xz(c)     bool
                  :changes([from_cycle[, to_cycle]])  ascending by tick

wave.emit(record)  wave.columns{...}  wave.trailer(key, value)  wave.note(msg)
wave.encode_json(v)  wave.decode_json(s)  wave.read_json(path)
```

* Cycles are **logical** cycles (local cycle minus the side's origin), exactly
  like the CLI's `cycle`/`a_cycle`/`b_cycle` columns; `"b"` needs a B side
  (`--b-file`/`--b-clock`/`--b-anchor`/`--b-cycle-offset`). With
  `--b-cycle-offset 3`, `wave.signal("q3", "b"):at(10)` is `q3`'s cycle 13.
* `--clock none` is allowed: tick/time calls work, cycle-indexed ones error
  (`wave.cycles: no clock (--clock none)`).
* The first `wave.emit` fixes the column list (from `wave.columns` if called,
  else the record's sorted keys); a later unknown key is an error and a missing
  key emits `null`/`-`. `wave.columns` after the first `emit` is an error.
* Return `nil`/`true` for exit 0, `false` for exit 1; anything else exits 2,
  as does a script error (with `stack traceback`) — so an `eval` is usable as a
  check in a shell pipeline.
* Scripts are untrusted: `io`/`os`/`debug`/`package`/`require`/`loadfile`/
  `dofile` are absent, `--budget` (default 50M instructions) and `--memory`
  (default 256 MiB) bound CPU and RAM, and `print` goes to stderr unless
  `--format text` (stdout stays parseable).

The documented `align` result, recomputed as a script (the class of question
that would otherwise need a host-language loop):

```sh
waveq -f dump.vcd eval 'local y, q = wave.signal("tb_top.ref_y"), wave.signal("tb_top.q3")
  local best, best_m, pairs
  for s = 0, 8 do local m, n = 0, 0
    for c = s, 19 do n = n + 1; if y:bits(c - s) ~= q:bits(c) then m = m + 1 end end
    if best_m == nil or m < best_m then best, best_m, pairs = s, m, n end end
  wave.emit{shift = best, mismatches = best_m, pairs = pairs}
  return true'
# rows: {"shift": 3, "mismatches": 1, "pairs": 17}
```

[SCRIPTING.md](SCRIPTING.md) is the extended guide: full API reference, cycle and
signedness semantics, recipes (expression checks, sweeps, transfer-indexed
scoreboards, x/z audits, golden-JSON joins), performance, and the sharp edges.
[`scripts/`](scripts) holds six runnable examples with their expected results.

## Config file (`.waveq.toml`)

Discovered from the CWD upward (stopping at the first ancestor containing
`.git`), or given with `--config`; `--no-config` disables discovery. When a
discovered config is used, `using config PATH` is printed to stderr
(`--quiet` suppresses it).

```toml
[wave]
file   = "sim/dump.fst"      # default for -f (side A)
b_file = "model.vcd"         # default for --b-file (side B)
clock  = "tb_top.clk"        # default for --clock
b_clock = "tb.clk"           # default for --b-clock
b_cycle_offset = 3           # skip side B's first N cycles
anchor  = "tb_top.start"     # logical cycle 0 of side A
b_anchor = "tb.start"        # logical cycle 0 of side B
edge   = "posedge"           # posedge|negedge|both

[compare]                    # defaults for align/compare
align     = "cycles"         # cycles|transfers
cmp       = "bit-exact"      # bit-exact|numeric
x         = "mismatch"       # mismatch|wildcard
max_shift = 16
max_delta = 0                # treat |b - a| > N as a divergence
delta     = true             # add delta / bits_differ columns
expect_file = "golden.csv"   # default for `--map A=@:cycle,value`
in_valid  = "tb_top.in_valid"   # transfers mode
in_ready  = "tb_top.in_ready"   # optional
out_valid = "tb_top.out_go"     # transfers mode
out_ready = "tb_top.out_ready"  # optional
gate      = "tb_top.in_valid"   # cycles mode

[compare.pairs]              # pair every matching name, like --map-glob
"dut.*" = "ref.*"

[types]                      # rendering/signedness overrides (specs or globs)
"tb_top.sn"        = { signed = true, radix = "dec" }
"tb_top.q*"        = { radix = "hex" }
"tb_top.bus[15:8]" = { radix = "bin" }

[signals]                    # named groups: --signal @inputs
inputs = ["tb_top.a", "tb_top.b", "tb_top.in_valid"]

[checks]                     # named compare invocations: --check out_delay
out_delay = { a = "tb_top.ref_y", b = "tb_top.q3", shift = 3, from_cycle = 0, to_cycle = 19 }

[queries]                    # named table invocations: --query pipeline
pipeline = { signals = ["tb_top.ref_y", "tb_top.q1"], context = 3 }

[scripts]                    # named run invocations: waveq run @probe
probe = { file = "scripts/probe.lua" }
```

Unknown keys are errors (`unknown config key "x"`). `[checks]` accepts every
`compare` option (`a`, `b`, `shift`, `auto_shift`, `max_shift`, `align`, `cmp`,
`x`, `gate`, `in_valid`, `in_ready`, `out_valid`, `out_ready`, `from_cycle`,
`to_cycle`, `from`, `to`, `probe`, `probe_at`, `at_edges_only`, `pairs`,
`max_delta`, `delta`, `map_glob`, `pair_scopes`, `pair_by`); `[queries]` accepts
`signals`, `context`, `cycles`, `from_cycle`, `to_cycle`, `at_cycle`; `[scripts]`
entry accepts `file` (used as written, relative to the CWD, like `[wave] file`).
`[types]` keys are exact signal specs (winner) or globs (first match in file
order).

**Precedence, highest first:** explicit CLI option → named entry
(`--check`/`--query`/`@group`) → config section default → built-in default.

## Failure modes and how to tell them apart

| symptom | cause | query that distinguishes it |
|---|---|---|
| Everything mismatches, `a_at`/`b_at` constant | wrong clock or wrong edge | `clock`; then `--clock NAME` / `--edge negedge` |
| Values lag by one cycle | the design dumps register updates 1ps after the edge, and you sampled pre-edge... post-edge sampling is the default | `compare` row `a_change_time`/`b_change_time` right after the edge tick; then `--edge` or shift by one |
| Exactly one extra cycle of latency | correct pipeline depth discovered wrongly | `align --shifts 0..=8` and check `ambiguous` |
| Mismatch only after a stall | fixed shift used across a clock-enable stall | `align` unbounded vs a pre-stall window, or `--align transfers` |
| Mismatch count changes with `--from/--to` | the window excludes the interesting region | `compare --from-cycle 0 --to-cycle N` and watch `first_divergent_cycle` |
| `cmp: x-involved` | unknown bits in the dump (uninitialised memory, no reset) | `value --at T --signal S --radix bin`, or `--x wildcard` to ignore |
| Values that look 2×/256× off, negatives shown as big positives | wrong radix/signedness | `signals` column `signed`, `signal` field `signed_source` |
| `unpaired` differs between two runs | swallowed or duplicated transfer | transfers-mode summary `a_events`/`b_events`/`unpaired` |
| Two dumps disagree everywhere at every shift | different reset length / preamble | `--anchor NAME` (one per side), `--b-cycle-offset N`, then `align --shifts 0..=8` |
| `unpaired_a_signals`/`unpaired_b_signals` non-empty | a signal exists on one side only (rename/omission) | `signals --tree --match '*<name>*'` on both sides; `--pair-by path` if leaves repeat |
| Delta is huge but only a few bits differ | scale/sign mismatch between the two sides | `--delta` (`max_bits_differ`) and `--signed`/`[types]` |
| `no clock found` | no name match and no busy 1-bit signal | `clock` candidate list, then `--clock NAME` or `[wave] clock` |

## Format conversion

```
# Vivado / XSim, in the Tcl console:
open_vcd dump.vcd ; log_vcd * ; run all ; close_vcd
# ModelSim / Questa:
vcd file dump.vcd ; vcd add -r /tb/* ; run -all
# Icarus Verilog:  $dumpfile("dump.vcd"); $dumpvars(0, tb);
# GHDL:            ghdl -r tb --wave=dump.ghw --stop-time=1us
# Verilator:       --trace (VCD) / --trace-fst (FST)
# gtkwave/surfer can export VCD from many sources
```

### Turn a big VCD into an FST first

Most tools dump VCD by default, but VCD is verbose and slow to read; FST is much
smaller and faster, and waveq reads it identically (same values, cycles, times —
VCD/FST parity is covered by the test suite). `vcd2fst` is installed at
`~/.local/bin/vcd2fst`:

```sh
vcd2fst dump.vcd dump.fst          # lz4 packing by default (-4, fastest write)
vcd2fst -Z dump.vcd small.fst      # zlib packing: smallest file
waveq -f dump.fst compare --pair-scopes dut,ref --shift 0
```

Measured on a 2 MB / 4036-cycle / 112-signal dump: `vcd2fst` gives **55 kB (35×
smaller)**, and reading the whole body takes ~0.01 s instead of 0.05 s
(`waveq info --full`). The comparison itself is dominated by sampling, so the
gap grows with dump size — convert before a long session, and keep the VCD only
as the archive copy. The conversion is lossless.

### Dumping a golden model next to the DUT into one VCD

Two independent writers into one file (a Verilator DUT plus a C++/Python model)
gives one dump with both sides, which is the cheapest way to compare them — and
it is what `compare --pair-scopes dut,ref` is built for.

For C++ models use **[vcd-writer](https://github.com/favorart/vcd-writer)** (a
C++ port of PyVCD): a local clone lives at `~/git_extern/vcd-writer/` with the
headers in `include/`, wired in via `CPMAddPackage(NAME libvcdwriter
GITHUB_REPOSITORY favorart/vcd-writer …)`. Register the model's signals in the
same dump as the DUT, under a separate scope:

```cpp
// once: both sides, same leaf names, different scopes
HeadPtr head = makeVCDHeader(TimeScale::ONE, TimeScaleUnit::ns, "2026-01-01");
VCDWriter w("dump.vcd", head);
auto clk = w.register_var("tb",  "clk", VariableType::wire, 1);
auto a0d = w.register_var("dut", "a0",  VariableType::wire, 18);
auto a0r = w.register_var("ref", "a0",  VariableType::wire, 18);
// per cycle: post-edge samples (waveq samples post-edge), one clock pump
w.change(clk, 10*c,     "0");  w.change(clk, 10*c + 5, "1");
w.change(a0d, 10*c + 5, bits(dut_signal, 18));
w.change(a0r, 10*c + 5, bits(model_value, 18));
```

* dump the **post-edge** state on both sides, otherwise every pair looks shifted
  by one cycle (`compare` rows show `a_change_time`/`b_change_time` if unsure);
* provide a clock variable named `*clk*`/`*clock*` (or pass `--clock`);
* VCD has no signedness: use `--signed` or `[types]` in the config;
* emit the port's width, MSB first, two's complement for negatives — then
  `--cmp bit-exact` means something and `--cmp numeric` stays available.

If the two sides cannot share a process, dump them to **two files** and let
waveq join them: `--b-file` for the second dump, `--b-clock`/`--b-anchor`/
`--b-cycle-offset` to align the timelines; or write the model's per-cycle
output to CSV/JSONL and use `--map dut.dout=@golden.csv:cycle,dout`.

### FST-native tooling: `fst-tools` (`fstquery`, `fstprobe`, `fstclip`, `fstfind`)

A checkout of [MaxXSoft/fst-tools](https://github.com/MaxXSoft/fst-tools) lives at
`~/git_extern/fst-tools/` (build once with `git submodule update --init
--recursive && cargo build --release --workspace`; binaries land in
`target/release/`, they are not installed on `PATH`).

They are **FST-only and time/tick-indexed**: they do not infer clock edges, clock
cycles, delta cycles or the meaning of signal names — the cycle numbering waveq
works in. What they add is *aggregation and search*:

| tool | use it for | verified example |
|---|---|---|
| `fstquery` | event lists per signal, and **SQL over sampled state** (group-by, counts, sums, context windows, row/byte budgets) | `fstquery trace.fst --period 10 --phase 5 --sql 'SELECT COUNT(*) AS samples, SUM("tb.ce") AS ce_high FROM samples' --json` → `4036` samples, `3970` with `tb.ce` high |
| `fstprobe` | metadata, hierarchy and variables as JSON (discover exact paths before a waveq run) | `fstprobe --format json -a trace.fst` |
| `fstfind` | value search (fstminer-like, structured JSON) | `fstfind --format json trace.fst ...` |
| `fstclip` | clip a window/signal subset **FST→FST** (lossless, smallest) | `fstclip in.fst out.fst --start 20405 --end 21005 -S '^(dut|ref|tb)\.'` → 55 kB → 3.8 kB |

Division of labour: cycle numbers, clock-edge semantics, valid/transfer gating
and golden-vs-DUT divergence scans are waveq (`table`, `changes`, `align`,
`compare`); **aggregation** ("per-mode cycle counts", "retirements per PC",
`GROUP BY`) is `fstquery` (`--sql` over the virtual `samples` table; `--period P
--phase Q` samples ticks with `t % P == Q` — you must know the clock cadence).
Their JSON reports completion explicitly (`scan_complete`, `output_truncated`) —
check it before trusting a partial result, the same way waveq's `truncated`
field and exit codes must be checked.

Pick the clipper by what the consumer needs:

* **`waveq cut`** (any format → VCD) reproduces an edge that falls exactly on the
  window start, so the window's cycle 0 **is** the source's `from_cycle` and
  `--cycle-offset -<from_cycle>` restores the source's numbering (tested).
* **`fstclip`** (FST → FST, much smaller) rebases timestamps to zero; the value
  at `--start` is kept, but a clock edge landing exactly on `--start` is not
  reproduced, so the clip's first edge is the *next* one (verified on the fir
  dump: `--start 20405` → first posedge at 10 ns). Read such a window in its own
  frame (`waveq -f clip.fst clock` names the first edge) or label it with
  `--cycle-offset -<that cycle>`; do not assume the source's numbers.

WDB, WLF (Vivado/ModelSim native) and FSDB (Verdi) are closed formats and are
**not** read by waveq; dump to VCD/FST/GHW instead. Bounded windows help: a
10 GB FST is slow to read even when only 20 cycles matter — use
`log_vcd`/`vcd add` windows, or `--max-rows 0` only when needed.

## Notes for agents

* Before analysing a large dump, convert it: `vcd2fst big.vcd big.fst` (see
  [above](#turn-a-big-vcd-into-an-fst-first)) — same results, far less time.
* When a testbench has to be instrumented to dump a model's signals next to the
  DUT, `~/git_extern/vcd-writer/` (C++, `include/`) is the library to pull in.
* For FST-only work that is *not* about cycles — value search, hierarchy JSON,
  lossless FST clipping, and SQL aggregation over sampled state — use the
  `fst-tools` binaries in `~/git_extern/fst-tools/target/release/`
  (`fstquery`/`fstprobe`/`fstfind`/`fstclip`, see above).
* Prefer `--format jsonl` for streaming: `header`, then `row`s, then `footer`.
* Cycle-indexed numbers are only meaningful together with the clock they came
  from; `align`/`compare`/`table` echo `clock`/`edge` in their header.
* `--max-rows 0` means unlimited; the default caps are `signals`/`scopes` 500,
  `changes`/`table` 50, `align` 50, `compare` 20. A capped table reports
  `truncated`/`omitted`, and `align` still prints the `best_shift` even when
  that row falls past the cap.
* `--quiet` silences notes (`using config`, truncation, clock fallback), never
  errors. Errors always go to stderr and exit with code 2.
