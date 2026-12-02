# Native brush on KUMO

This fork adds a native KUMO backend for brush's default `ProcessLauncher`.
It uses `posix_spawn` and file actions rather than `fork` or `pre_exec`.
Build with a NIMBUS SDK containing the native-shell pipe metadata and epoll
lifetime, condition-clock, timed-futex and live-watch admissions:

```sh
export SDK=/path/to/nimbus-sdk
export CC_aarch64_unknown_kumo="$SDK/bin/nimbus-cc"
export CXX_aarch64_unknown_kumo="$SDK/bin/nimbus-c++"
export AR_aarch64_unknown_kumo="$SDK/bin/nimbus-ar"
"$SDK/bin/nimbus-cargo" build --release --no-default-features --features minimal --bin brush
```

The SDK owns the target specification, admitted dependency versions, libc,
backend cfgs, unwind runtime and target LTO policy. Build-generated changes to
`Cargo.lock` resolve the SDK's path admissions; they are not source patches.

The launcher passes the resolved program, argv, complete environment, working
directory and explicit descriptor map from `LaunchRequest`. Temporary descriptor
copies avoid collisions between source and destination numbers. Parent descriptors
outside the requested map are closed in the child. Each child gets an independent
blocking wait task, so pipeline stages can start concurrently. Dropping a child
configured for termination sends SIGKILL; its wait task still reaps it.

Authority comes from the caller's existing KUMO grants. The backend neither
requests additional authority nor implements a privileged command vocabulary.
Regular-file descriptors follow the SDK's existing reopen-by-path contract:
parent and child offsets are independent, and a renamed or unlinked path can
prevent startup.

Interactive shells use their passed terminal capability and keep job control off
by default. Process groups, sessions, foreground-terminal handoff and stop events
are deferred.
Native image replacement is unavailable, so `exec PROGRAM` reports unsupported;
descriptor-only `exec` remains a shell operation. Upstream brush also does not yet
implement `wait PID`. Its asynchronous jobs run as internal tasks and do not
provide a representative native PID through `$!`, including on the host backend.
Job-spec waits such as `wait %+` use its existing implementation.

The original native suite uses a small C fixture rather than assuming coreutils
are installed. It checks external and builtin pipelines, a 128 KiB concurrent
pipeline, redirection order, arbitrary descriptors, explicit inheritance,
here-documents, substitutions, status, environment, cwd and repeated child waits:

```sh
python3 tests/kumo/run.py --sdk "$SDK" \
  --brush target/aarch64-unknown-kumo/release/brush --out /tmp/brush-qemu-proof
```

For an OPI5, add `--netboot /path/to/new-tftp-root` to stage the same suite through
`nimbus-deploy`. This stages files only; capture the board's console and verify
both the deployment token's status and every suite marker. The KUMO repository's
`scripts/native-shell-brush-smoke.py --target opi5` automates that board check.

The implementation and fixtures were independently authored from brush's extension
interfaces and KUMO's POSIX APIs. No Bash implementation material was inspected or
imported. AI assistance is recorded in the contribution's commit trailer.
