#!/usr/bin/env bash
# Mutation gate of the rule engine: cargo-mutants changes the code of the files below one mutation at a time (a `&&`
# made `||`, a match arm deleted, a function that returns a default), and the library's tests must fail on each one.
# A mutant they pass is a change of behaviour no test sees: it fails the gate, until a test catches it or it is shown
# equivalent (it cannot change any result) and excluded in .cargo/mutants.toml, with its reason in the test module of
# its file.
#
# Usage:
#   scripts/mutants-gate.sh <diff>   the mutants in the lines the diff touches (pushes and pull requests)
#   scripts/mutants-gate.sh          every mutant of the covered files (the weekly run)
# Environment: MUTANTS_JOBS (default 1) builds and tests that many mutants at once, each in its own copy of the tree;
# MUTANTS_IN_PLACE=1 mutates the checkout itself instead, one at a time, reusing its target/ (disposable checkouts
# only: an interrupted run can leave a mutation in the file). MUTANTS_OUT keeps the report there (default: a temporary
# directory). MUTANTS_SHARD=k/n judges only the k-th of n shares of the mutants (k from 0), one CI job each: the whole
# scope takes hours, and a GitHub job stops at six. MUTANTS_DEADLINE (seconds, default 5 h 15 min) stops the judging
# before GitHub does, and fails with what was judged; MUTANTS_SECONDS_EACH (default 100) is what a mutant is assumed to
# cost when the gate checks that a job can judge its mutants before the deadline.
#
# A mutant that makes the tests run until the timeout counts as caught: an endless loop fails the suite too. One that
# makes them allocate without end is stopped by a memory limit, and counts as caught as well.
set -euo pipefail

# The files the gate covers, each with no surviving mutant left unexplained. A file joins once a run
# over it (`cargo mutants -f <file>`) leaves none.
SCOPE=(
  src/engine/matcher.rs src/engine/template.rs src/engine/script.rs src/engine/script_budget.rs src/engine/renderer.rs
  src/engine/template_dates.rs src/engine/shadowing.rs src/engine/script_json.rs src/engine/proxy.rs
  src/engine/json_pointer.rs src/engine/regex_cache.rs src/engine/proxy/targets.rs src/engine/escape.rs
  src/server/rate_limits.rs
)

# A failure is also an annotation of the GitHub job, which anyone reads without a token (its log needs one).
fail() {
  if [ -n "${GITHUB_ACTIONS:-}" ]; then echo "::error title=Mutation gate::$*"; else echo "$*" >&2; fi
}
warn() {
  if [ -n "${GITHUB_ACTIONS:-}" ]; then echo "::warning title=Mutation gate::$*"; else echo "warning: $*" >&2; fi
}
note() {
  if [ -n "${GITHUB_ACTIONS:-}" ]; then echo "::notice title=Mutation gate::$*"; else echo "$*"; fi
}
hm() { printf '%d h %02d min' $(($1 / 3600)) $(($1 % 3600 / 60)); }

args=()
for file in "${SCOPE[@]}"; do
  # A file renamed or split would otherwise give no mutant, and a green gate that judged nothing.
  [ -f "$file" ] || { fail "$file, covered by the gate, does not exist: update SCOPE"; exit 1; }
  args+=(--file "$file")
done

# Every exclusion of .cargo/mutants.toml names mutants by file, function and mutation, never by line, and still matches
# at least one of them: an exclusion anchored on a line number misses its mutant as soon as a line is added above it,
# which then survives in the weekly run, and an exclusion that matches nothing hides whatever mutant comes to match it.
all=$(cargo mutants --list --colors never --no-config "${args[@]}") || { fail "cargo-mutants could not list the mutants"; exit 1; }
stale=0
while IFS= read -r pattern; do
  if [[ $pattern != *':\d+:\d+:'* ]]; then
    fail "exclusion anchored on a line in .cargo/mutants.toml (write :\\d+:\\d+: instead): $pattern"
    stale=1
  elif ! grep -qP -- "$pattern" <<< "$all"; then
    fail "exclusion of .cargo/mutants.toml that matches no mutant (code moved or changed): $pattern"
    stale=1
  fi
done < <(python3 -c 'import sys, tomllib; print(*tomllib.load(open(sys.argv[1], "rb")).get("exclude_re", []), sep="\n")' \
  .cargo/mutants.toml || echo '<.cargo/mutants.toml could not be read>')
[ "$stale" = 0 ] || exit 1

# What a CI job can judge: a GitHub job stops at six hours, the judging stops at the deadline (the job's setup and its
# report fit in what is left). A mutant is taken to cost 100 s on a GitHub runner, above the slowest shard seen (92 s
# on 2026-12-07, its eight shards at 63 to 92 s; 57 to 62 s on 2026-11-30, 47 to 64 s on 2026-11-16; 2026-11-23: two
# shards of about 300 mutants cancelled at six hours), and a job is planned to fill four fifths of the deadline: the
# rest absorbs a slower runner. Each run prints what its mutants cost, and warns when they cost more than assumed.
deadline=${MUTANTS_DEADLINE:-18900}
seconds_each=${MUTANTS_SECONDS_EACH:-100}
[[ $deadline =~ ^[0-9]+$ && $seconds_each =~ ^[1-9][0-9]*$ ]] || { fail "MUTANTS_DEADLINE and MUTANTS_SECONDS_EACH are seconds"; exit 1; }
fits=$((deadline * 4 / 5 / seconds_each))
[ "$fits" -ge 1 ] || { fail "a deadline of $deadline s holds no mutant at $seconds_each s each"; exit 1; }
scope_args=("${args[@]}")
if [ $# -ge 1 ]; then args+=(--in-diff "$1"); fi
if [ -n "${MUTANTS_SHARD:-}" ]; then
  # Round-robin, mutant i in share i % n: the mutants of one function, which may all hang until the timeout, spread
  # over the shares instead of making one of them the longest.
  args+=(--shard "$MUTANTS_SHARD" --sharding round-robin)
fi
list=$(cargo mutants --list --colors never "${args[@]}") || { fail "cargo-mutants could not list the mutants to judge"; exit 1; }
count=$(printf '%s' "$list" | grep -c '' || true)
if [ -n "${MUTANTS_SHARD:-}" ]; then
  # Every shard checks the whole weekly run: a scope grown too large fails in a minute, in every shard, with the number
  # of shards it needs, instead of shards cancelled after six hours.
  whole=$(cargo mutants --list --colors never "${scope_args[@]}" | grep -c '' || true)
  shards=${MUTANTS_SHARD#*/}
  needed=$(((whole + fits - 1) / fits))
  if [ "$needed" -gt "$shards" ]; then
    fail "$whole mutants at $seconds_each s each need $needed shards of $fits mutants at most to end within" \
      "$(hm "$deadline"), and the weekly run has $shards: raise MUTANT_SHARDS in scripts/ci-plan.mjs to $needed or more"
    exit 1
  fi
elif [ $# -ge 1 ] && [ "$count" -gt "$fits" ]; then
  fail "$count mutants in the lines this change touches, more than the $fits a CI job can judge within" \
    "$(hm "$deadline") at $seconds_each s each: push the change in smaller parts"
  exit 1
fi
echo "$count mutants to judge."
if [ "${MUTANTS_IN_PLACE:-}" = 1 ]; then args+=(--in-place); else args+=(--jobs "${MUTANTS_JOBS:-1}"); fi
out=${MUTANTS_OUT:-$(mktemp -d)}
args+=(--output "$out")

# Each run of the tests gets 2 GiB of data at most; the suite needs about 100 MB, and passes under 256 MiB. A mutant that
# makes a loop allocate without end (an index that stays in place while each turn pushes a byte, `i *= 1` in
# url_decode: 6 GB in 19 s) then aborts within seconds, caught, instead of filling the memory before its timeout: on a
# GitHub runner (16 GB), the whole job is stopped with it (exit code 143). Cargo runs each test binary through the
# runner of its target. Not limited: the compiler, and a mutant that writes without end to the disk. prlimit makes the
# gate Linux only.
command -v prlimit > /dev/null || { fail "prlimit (util-linux) is missing: it limits the memory of the tests"; exit 1; }
host=$(rustc -vV | sed -n 's/^host: //p')
export "CARGO_TARGET_$(echo "$host" | tr 'a-z.-' 'A-Z__')_RUNNER=prlimit --data=2147483648 --"

# Optimised a little, the tests cost an eighth of the processor time. Debug assertions and overflow checks stay on.
export CARGO_PROFILE_DEV_OPT_LEVEL=1
# Each mutant changes one function: only what holds it is compiled again. A CI turns that off (rust-cache does), which
# suits a build made once, and the light LTO that comes with an optimised build compiles most of the crate again for
# any change. With both settings a mutant takes 45 s, and 110 s without, 90 of them to build (December 2026).
export CARGO_INCREMENTAL=1 CARGO_PROFILE_DEV_LTO=off

# A CI job (a shard or a diff) stops judging at the deadline; a run of the whole scope by hand has none.
limit=()
if [ -n "${MUTANTS_SHARD:-}" ] || [ $# -ge 1 ]; then limit=(timeout --signal=INT --kill-after=300 "$deadline"); fi
started=$SECONDS
rc=0
"${limit[@]}" cargo mutants "${args[@]}" || rc=$?
elapsed=$((SECONDS - started))
report="$out/mutants.out"
lines_of() { cat "$@" 2> /dev/null | grep -c '' || true; }
judged=$(lines_of "$report"/caught.txt "$report"/missed.txt "$report"/timeout.txt "$report"/unviable.txt)
timed_out=$(lines_of "$report"/timeout.txt)
missed="$report/missed.txt"
# 124 (or 137 once killed): the deadline came first. What was judged still counts: its survivors are listed below.
if [ "$rc" = 124 ] || [ "$rc" = 137 ]; then
  fail "stopped at the deadline of $(hm "$deadline"), before GitHub cancels the job at six hours: $judged of $count" \
    "mutants judged ($timed_out until their timeout); mutants cost more than the $seconds_each s assumed: raise" \
    "MUTANT_SHARDS in scripts/ci-plan.mjs (weekly run) and MUTANTS_SECONDS_EACH, or push in smaller parts (diff)"
  if [ -s "$missed" ]; then
    fail "surviving mutants among those judged: $(paste -sd ';' "$missed")"
    sed 's/^/  /' "$missed" >&2
  fi
  exit 1
fi
# 2: mutants missed, 3: mutants timed out (it wins over 2, so the missed list decides below). Anything else but 0 is a
# baseline that fails or a diff that does not apply.
case $rc in
  0 | 2 | 3) ;;
  *)
    fail "cargo-mutants failed before judging the mutants (exit code $rc)"
    exit "$rc"
    ;;
esac
if [ "$judged" -gt 0 ]; then
  each=$((elapsed / judged))
  note "$judged mutants judged in $(hm "$elapsed"), $each s each ($timed_out until their timeout)"
  # The signal before a stop: a job that fills more than four fifths of its deadline, or mutants that cost more than
  # the shards were drawn for.
  if [ -n "${limit[*]}" ] && [ $((elapsed * 5)) -gt $((deadline * 4)) ]; then
    warn "this job took $(hm "$elapsed") of its $(hm "$deadline"): raise MUTANT_SHARDS in scripts/ci-plan.mjs before" \
      "a slower week stops it"
  fi
  # Over a shard's hundred mutants the baseline build is a small share of the time; over a diff's few, it is not.
  if [ -n "${MUTANTS_SHARD:-}" ] && [ "$each" -gt "$seconds_each" ]; then
    warn "mutants cost $each s each here, more than the $seconds_each s the shards are drawn for: raise" \
      "MUTANTS_SECONDS_EACH's default in scripts/mutants-gate.sh"
  fi
fi
# A diff that touches none of the covered files ends before any report is written.
if [ -s "$missed" ]; then
  fail "surviving mutants: catch each one with a test, or exclude it in .cargo/mutants.toml if it is equivalent:" \
    "$(paste -sd ';' "$missed")"
  sed 's/^/  /' "$missed" >&2
  exit 1
fi
# Every covered file has mutants the tests catch: none caught on a full run means nothing was judged.
if [ $# -eq 0 ] && [ ! -s "$report/caught.txt" ]; then
  fail "No mutant was caught in the covered files: the gate judged nothing"
  exit 1
fi
echo "No surviving mutant."
