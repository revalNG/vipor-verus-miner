# verus-miner

A Verus Coin (VRSC) CPU miner in Rust with real **VerusHash 2.2 / 2.3**, PBaaS
pre-header handling, and a Verus (Zcash/Equihash-style) Stratum client. Runs on
Windows, Linux, macOS, and Android 5.0 (API 21) and newer.

Live-tested against **VIPoR** (`sg.vipor.net:5040`) with accepted shares on
mainnet solution v9 (VerusHash 2.3).

## Android app preview

<a href="docs/ui-preview.png"><img src="docs/ui-preview.png" alt="Vipor Verus Miner Android UI: Miner tab and VIPoR status tab" width="100%"></a>

*Left: **Miner** tab — wallet + worker + VIPoR server preset and live local
hashrate/status. Right: **Status VIPoR** tab — balances, payouts, worker
hashrates, and pool/network statistics. Static mockup of the programmatic UI
defined in `MainActivity.java`; source in `docs/ui-preview.html`.*

## Features

- Real VerusHash 2.2 (`SOLUTION_VERUSHHASH_V2_2 = 4`) and 2.3
  (`SOLUTION_VERUSHHASH_V2_3 = 9`), ported from the `vrsminer` reference:
  Haraka512/256, keyed CLHash, SIMD/HW AES paths, and the `"VerusDefaultHash"`
  BLAKE2b-256 PBaaS pre-header check/clear.
- Auto-detects 2.2 vs 2.3 per job from the solution descriptor version
  (`-a auto`, default). `-a v22` / `-a v23` force a variant for testing.
- Correct 1487-byte Verus block template:
  `140-byte header || fd 40 05 || 1344-byte solution`.
- VIPoR 10-field `mining.notify` support: uses the pool's 140-byte header
  template (including its nonce) and rolls the 15-byte nonce tail at
  `solution[1329..1344]`, keeping the PBaaS `hashPreHeader` valid. The pool
  nonce (`extranonce1`) is embedded at the start of the solution tail.
- Zcash-style submit:
  `[worker, job_id, ntime, extranonce2, "fd4005" + solution_hex]`.
- 9-field notify pools are also supported: the header nonce is built from
  `extranonce1` and the PBaaS `hashPreHeader` is recomputed to match.
- Correct target handling: `mining.set_target` display-order hex is reversed to
  internal order and compared byte 31 down to 0 against the internal digest.
- Multi-threaded CPU workers with `PreparedJob` midstate + CLHash key reuse,
  top-64-bit fast prefilter, two-lane hashing, and a full independent hash
  verification before every submit.
- Android JNI library (`libverus_miner.so`) and a single-screen Android app with
  wallet + worker setup, VIPoR server presets, a live local mining dashboard,
  and a built-in VIPoR account/earnings status tab (public REST API).

## Verified hash vectors

`cargo test` checks, among other things:

- Real mainnet block **2000000** (solution v6, VerusHash 2.2) — header + `fd4005`
  + 1344-byte solution reproduces the canonical digest.
- Real mainnet block **4382500** (solution v9, VerusHash 2.3, 3 PBaaS headers) —
  canonical digest including PBaaS canonical clearing.
- `PreparedJob::hash_tail15` matches full-buffer hashing on both real blocks.
- Captured VIPoR job layout, target parsing, nBits target, PBaaS hashPreHeader
  consistency, submit framing, and algorithm selection.

```
cargo test
```

## Build and run (desktop)

```
cargo build --release
```

Example (VIPoR, current mainnet):

```
.\target\release\verus-miner.exe -p stratum+tcp://sg.vipor.net:5040 -u RYourWalletAddress -w PC -P c=VRSC -t 4
```

With `-a auto` (default), v9 jobs use VerusHash 2.3 and older jobs 2.2.

### Options

| Flag | Default | Description |
| --- | --- | --- |
| `-p, --pool` | `stratum+tcp://ap.luckpool.net` | Pool URL, `host:port`, or bare host (port 3333) |
| `-u, --wallet` | required | Verus wallet address used as the stratum username |
| `-w, --worker` | `rust` | Worker name; login is sent as `wallet.worker` |
| `-P, --password` | `x` | Pool password (VIPoR: `c=VRSC`) |
| `-d, --difficulty` | `0.05` | Accepted for compatibility; target is set by the pool via `mining.set_target` |
| `-a, --algo` | `auto` | `auto`, `v22`/`2.2`, or `v23`/`2.3` |
| `-t, --threads` | all logical CPUs | Number of mining threads |
| `--pin-cpus` | auto | Comma-separated CPU ids to pin workers to, e.g. `4,0,1,2,3` (worker `i` → `pin_cpus[i % len]`) |
| `-v, --log-level` | `info` | `trace`, `debug`, `info`, `warn`, `error` |

Notes:

- `stratum+ssl://` / TLS is not implemented in the Stratum client; use a
  plain TCP port (VIPoR `5040`).
- Pools that use `mining.set_difficulty` instead of `mining.set_target` are not
  tuned automatically; the miner falls back to the job's block `nBits` target
  until a `set_target` arrives.
- If `-a v22` is forced on a v9 job the miner logs a warning; the pool will
  reject those shares because mainnet v9 requires VerusHash 2.3.

## Interactive CMD / terminal mode

Run the CLI miner in a terminal to see a guided setup wizard:

```powershell
.\target\release\verus-miner.exe --interactive
```

Running `.\target\release\verus-miner.exe` without `--wallet` also opens the wizard.
The wizard asks for:

- Verus wallet address (`R...`)
- Worker name
- VIPoR pool/server or a manual pool URL
- Pool password (default `c=VRSC`)
- Algorithm (`auto`, `v22`, or `v23`)
- Exact number of mining threads (1–logical CPU count)

The terminal displays the selected configuration and asks for confirmation before
mining starts. Use `Ctrl+C` to stop the process. Non-interactive/script usage
continues to work with `--wallet`, `--worker`, `--pool`, `--threads`, and
`--algo`, for example:

```powershell
.\target\release\verus-miner.exe --wallet RYourWalletAddress --worker PC --pool stratum+tcp://sg.vipor.net:5040 --password c=VRSC --threads 4
```

## Windows desktop UI

Build the native Windows UI:

```powershell
cargo build --release --bin verus-miner-ui
.\target\release\verus-miner-ui.exe
```

The UI uses the same Rust `Miner`, `Stats`, `StratumClient`, and VerusHash engine
as the CLI and Android app. It provides a wallet/worker/server form, pool preset
selection, algorithm selection, an **Otomatis (semua logical CPU)** thread mode,
and a 1–N thread slider for a fixed thread count. Mining status is polled directly
from the shared `Stats` snapshot and includes hashrate, accepted/rejected/found
shares, phase, job ID, and active thread count.

The desktop binary is separate from `verus-miner.exe`, so the CLI remains
available for scripts and headless Windows rigs.

## How the Verus protocol works here

`mining.notify` (VIPoR, 10 fields):

```
[job_id, version, prevhash, merkleroot, hashReserved,
 ntime, nbits, clean, solution_prefix, header_140]
```

- `header_140` already contains the 32-byte nonce and is bound into the PBaaS
  `hashPreHeader` (`solution[92..124] == blake2b_256("VerusDefaultHash",
  prev || merkle || reserved || nonce || nbits || solution[8..72])`).
  Changing the header nonce without recomputing `hashPreHeader` invalidates the
  PBaaS check, so the miner leaves the header intact.
- The miner rolls the last 15 bytes of the solution (`solution[1329..1344]`):
  `extranonce1` first (VIPoR requires its pool nonce in the tail), a per-thread
  tag, then a 64-bit counter.
- For solution versions > 6 with `numPBaaSHeaders > 0`, the same 196-byte
  pre-header is hashed and compared to `solution[92..124]`; on match the
  non-canonical fields (`header[4..100]`, `header[104..108]`,
  `header[108..140]`, `solution[8..72]`) are cleared before VerusHash.

`mining.submit`:

```
[worker_login, job_id, ntime_hex, extranonce2_hex, "fd4005" + solution_hex]
```

`extranonce2` is zero-filled to `32 - extranonce1.len()` bytes (28 bytes for
VIPoR's 4-byte extranonce1).

## Android (API 21+)

Rust code compiles for `aarch64-linux-android` (hardware AES path when
available), `armv7-linux-androideabi` (portable fallback), and
`x86_64-linux-android` (HW path when AES is available). `minSdk` is 21
(Android 5.0), `targetSdk`/`compileSdk` 35.

### Prerequisites

1. Android SDK (platform 35 + build-tools) and NDK **r27d**.
2. Rust targets:

   ```
   rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android
   cargo install cargo-ndk
   ```

3. NDK location: set `ANDROID_NDK_HOME`, or extract the NDK under
   `%LOCALAPPDATA%\Android\Sdk\ndk\<version>`.

### Build

```
.\build-android.ps1            # builds libverus_miner.so for all 3 ABIs
.\build-android.ps1 -Apk       # also builds the debug APK via Gradle
.\build-android.ps1 -Abi arm64-v8a -Platform 21 -Clean
```

The script cross-compiles `libverus_miner.so` with
`cargo ndk -t ... -P 21 -o android/app/src/main/jniLibs build --release --lib`
into:

```
android/app/src/main/jniLibs/arm64-v8a/libverus_miner.so
android/app/src/main/jniLibs/armeabi-v7a/libverus_miner.so
android/app/src/main/jniLibs/x86_64/libverus_miner.so
```

Then, if `-Apk` is given (or open the `android/` folder in Android Studio):

```
adb install -r android\app\build\outputs\apk\debug\app-debug.apk
```

### Using the Android app

The Android app is named **Vipor Verus Miner** (package `com.verusminer`). It is
a dark, two-tab single screen. Settings are saved automatically.
A static mockup of both tabs is in `docs/ui-preview.png` (source:
`docs/ui-preview.html`).

**Tab "Miner"**

1. Enter your Verus **wallet address** (`R...`) and a **worker name**
   (e.g. `android-1`). Those two fields are all you need.
2. Pick a **VIPoR server** from the list (Singapore, Korea, Hong Kong, Germany,
   Poland, France, US East, US West, US Chicago, Canada, or "Lainnya" for a
   custom `stratum+tcp://host:port`). Singapore is the default and the closest
   to Indonesia.
3. Choose **Jumlah Thread Mining** directly on the main form. Saved
   automatically:
   - **Otomatis** — all cores.
   - **N thread** — a fixed total (1..N). Numbers up to the Big-core count are
     labelled `(core Big)`, larger ones `(Big + Little)`.
   - **Kustom — atur Big/Little per core** — opens a panel with one `− count +`
     stepper per detected cluster (e.g. `Big 4 core` → 1, `Little 4 core` → 4).
     The panel shows `Total: 5 thread (1 Big + 4 Little)` and refuses to start
     with 0 threads. The exact selected CPU ids are sent to the Rust miner as
     `cpuList`, so only those cores are used (e.g. 1 Big + 4 Little on a
     2 Big + 6 Little phone).
4. Check the **CPU panel** under the thread picker. Cluster membership is read
   from the phone kernel itself (never guessed from a frequency heuristic), in
   this order:
   1. `/sys/devices/system/cpu/cpuN/topology/cluster_id` — kernel topology.
   2. `cpufreq/related_cpus` (or `affected_cpus`) — the exact set of CPUs
      sharing one frequency policy, i.e. one hardware cluster.
   3. `/sys/devices/system/cpu/cpuN/cpu_capacity` — scheduler capacity groups.
   4. Exact `cpufreq/cpuinfo_max_freq` equality — same clock domain.
   5. If none is readable: a single `CPU` cluster with every core (the app does
      **not** invent a Big/Little split).

   Real clusters are ordered by their kernel max frequency (then capacity):
   fastest = `BIG` (amber), slowest = `LITTLE` (purple), anything between =
   `MID` (blue). The panel shows the device's actual counts, e.g.
   `CPU 8 core • 2 Big + 6 Little` or `CPU 8 core • 4 Big + 4 Little`, each with
   core count, max clock, and core range (e.g. `4 core • maks 2.40 GHz • core
   4-7`), plus a `Sumber cluster: ...` line naming the kernel source used. The
   custom thread panel lists exactly these detected clusters.
5. Optionally expand **Pengaturan lanjutan** to change the pool password
   (default `c=VRSC`) or algorithm (`auto` / `v22` / `v23`).
6. Tap **Mulai Mining**. The app acquires a partial wake lock and starts the
   Rust miner in a background thread.

**Thread scheduling / Big-Little behavior (Android):** each mining worker is
pinned with `sched_setaffinity` to an online CPU allowed by the process cpuset.

- **Fixed total / Otomatis:** cores are used fastest-first (highest
  `cpuinfo_max_freq`), so a count up to the number of **Big** cores keeps all
  hashing on the Big cluster; more spills onto the remaining cores, and
  "Otomatis" uses all cores.
- **Kustom:** the app picks the first `k` CPUs of each kernel-detected cluster
  according to the steppers (e.g. Big=1 → core 4, Little=4 → cores 0-3) and
  passes that exact list; worker `i` is pinned to `cpuList[i]`. The counts
  available per row come from the device's real clusters (2 Big + 6 Little
  shows `Big • 2 core` and `Little • 6 core`, so only 1 Big + 4 Little can be
  selected there). While running, the dashboard shows the active split, e.g.
  `5 dari 8 core (1 Big + 4 Little)`.

Pinning is best-effort: if the device rejects the affinity call (or the cluster
was misdetected), the worker keeps running unpinned. For fixed mode the
dashboard shows `Thread mining` like `4 dari 8 core (core Big)`; the hashrate
sub-line shows the active/total thread count (`5 dari 8 thread`).

The live local dashboard below the form refreshes every second and shows:
current hashrate (smoothed, in H/s / kH/s / MH/s), lifetime average, phase
(`Menghubungkan` → `Terhubung` → `Terautentikasi` → `Mining`, or
`Terputus, mencoba ulang` with automatic reconnect), last error / rejection
reason, accepted / rejected / found shares, active thread count, total hashes,
uptime, current job and solution version, target, algorithm, and the active
server / worker.

**Tab "Status VIPoR"**

Fetches your account directly from VIPoR's public REST API
(`https://restapi.vipor.net/api/pools/verus/miners/<wallet>` and
`.../api/pools/verus`) on a background thread — no browser needed. It shows:

- Balances and payouts: pending balance, estimated balance, paid today, total
  paid, pending shares, last payment timestamp.
- Your configured worker (highlighted in the worker list): pool-reported
  hashrate, shares/second, and source region, plus all other workers on the
  wallet and their combined hashrate.
- Pool/network stats: pool hashrate, connected miners, shares/second, network
  block height, network hashrate, pool fee, minimum payout and last pool block.

Data refreshes automatically every 60 seconds while the tab is visible, or
immediately with **Muat Ulang Sekarang**. Note that VIPoR's pool-side worker
hashrate is updated on a delay (roughly every 10 minutes), while the local
dashboard is instantaneous.

Native logs go to logcat:

```
adb logcat -s VerusMiner
```

JNI entry points (`com.verusminer.MinerNative`):

- `int start(pool, wallet, worker, password, threads, algo, cpuList)` — returns
  `0` on success, `-1` bad arguments, `-2` already running, `-3` runtime/thread
  spawn failure. `cpuList` is a comma-separated list of CPU ids for custom
  Big/Little pinning (empty = automatic Big-first pinning).
- `boolean isRunning()`
- `String getStatus()` — JSON snapshot polled every second by the UI:
  `running`, `phase`, `connected`, `authorized`, `mining`, `hashrate` (H/s,
  smoothed), `hashrateAvg` (H/s, lifetime), `hashes`, `accepted`, `rejected`,
  `found`, `uptimeSecs`, `jobId`, `solutionVersion`, `target`, `algo`, `pool`,
  `worker`, `threads`, `lastError`, `lastRejection`.
- `String version()`

Limitations: mining runs inside the app process (there is no foreground
service, so Android may stop it when the app is backgrounded/force-stopped);
there is no Stop button yet — use force-stop or restart the app to change
settings; 32-bit x86 is not built. On `armeabi-v7a` the portable CLHash
fallback is used, so hashrate is much lower than arm64 with hardware AES.

## Project layout

| Path | Purpose |
| --- | --- |
| `src/main.rs` | CLI entry point |
| `src/config.rs` | CLI flags and defaults |
| `src/stratum.rs` | Verus Stratum client, target parsing, job template builder |
| `src/miner.rs` | Worker threads, nonce-tail search, submit framing |
| `src/verushash.rs` | VerusHash state loop, PBaaS handling, `PreparedJob` |
| `src/haraka.rs`, `src/clhash.rs`, `src/simd.rs`, `src/blake2b.rs` | Hash primitives |
| `src/hasher.rs` | Stable hashing facade (`VerusAlgo`, `hash_block`) |
| `src/android.rs` | Android JNI bridge (`start`, `isRunning`, `getStatus`, `version`) |
| `src/lib.rs` | Library crate root (rlib + cdylib) |
| `tests/vectors/` | Real mainnet block vectors used by unit tests |
| `build-android.ps1` | Android cross-compile + APK helper |
| `android/` | Android Studio / Gradle app project (plain framework UI, no AndroidX) |
| `android/.../MainActivity.java` | Tabs, setup form, local miner dashboard, VIPoR dashboard |
| `android/.../ViporApi.java` | VIPoR REST API client (`HttpURLConnection` + `org.json`) |
