//! Android JNI entry points for `com.verusminer.MinerNative`.
//!
//! The Android app calls [`Java_com_verusminer_MinerNative_start`] once; the
//! miner then runs on its own background thread with a Tokio multi-thread
//! runtime. Logs go to logcat under the tag `VerusMiner`.
//!
//! Return codes of `start`:
//! - `0`  miner thread started
//! - `-1` invalid argument / JNI string error
//! - `-2` miner already running
//! - `-3` could not spawn the background thread or runtime

use crate::config::Config;
use crate::miner::Stats;
use jni::objects::{JClass, JString};
use jni::sys::jint;
use jni::JNIEnv;
use serde_json::json;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Once};

static LOG_INIT: Once = Once::new();
static RUNNING: AtomicBool = AtomicBool::new(false);
static STOP_REQUESTED: AtomicBool = AtomicBool::new(false);
/// Stats of the most recently started miner, polled by the Android UI.
static ACTIVE_STATS: Mutex<Option<Arc<Stats>>> = Mutex::new(None);

fn jstring_to_string(env: &mut JNIEnv, s: &JString) -> Result<String, String> {
    env.get_string(s)
        .map(|js| js.into())
        .map_err(|e| format!("JNI get_string failed: {e}"))
}

fn init_logging() {
    LOG_INIT.call_once(|| {
        android_logger::init_once(
            android_logger::Config::default()
                .with_max_level(log::LevelFilter::Info)
                .with_tag("VerusMiner"),
        );
    });
}

/// `public static native int start(String pool, String wallet, String worker,
///  String password, int threads, String algo, String cpuList);`
///
/// `cpuList` is an optional comma-separated list of CPU ids to pin workers to
/// (custom Big/Little thread selection). Empty means automatic Big-first
/// pinning.
#[no_mangle]
pub extern "system" fn Java_com_verusminer_MinerNative_start<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    pool: JString<'local>,
    wallet: JString<'local>,
    worker: JString<'local>,
    password: JString<'local>,
    threads: jint,
    algo: JString<'local>,
    cpu_list: JString<'local>,
) -> jint {
    init_logging();

    let pool = match jstring_to_string(&mut env, &pool) {
        Ok(v) => v,
        Err(e) => {
            log::error!("{e}");
            return -1;
        }
    };
    let wallet = match jstring_to_string(&mut env, &wallet) {
        Ok(v) => v,
        Err(e) => {
            log::error!("{e}");
            return -1;
        }
    };
    let worker = match jstring_to_string(&mut env, &worker) {
        Ok(v) => v,
        Err(e) => {
            log::error!("{e}");
            return -1;
        }
    };
    let password = match jstring_to_string(&mut env, &password) {
        Ok(v) => v,
        Err(e) => {
            log::error!("{e}");
            return -1;
        }
    };
    let algo = match jstring_to_string(&mut env, &algo) {
        Ok(v) if !v.trim().is_empty() => v,
        Ok(_) => "auto".to_string(),
        Err(e) => {
            log::error!("{e}");
            return -1;
        }
    };
    let pin_cpus: Option<Vec<usize>> = match jstring_to_string(&mut env, &cpu_list) {
        Ok(v) => {
            let list: Vec<usize> = v
                .split(',')
                .filter_map(|part| part.trim().parse::<usize>().ok())
                .collect();
            if list.is_empty() {
                None
            } else {
                Some(list)
            }
        }
        Err(e) => {
            log::error!("{e}");
            return -1;
        }
    };

    if pool.trim().is_empty() || wallet.trim().is_empty() {
        log::error!("pool and wallet must not be empty");
        return -1;
    }

    if RUNNING.swap(true, Ordering::SeqCst) {
        log::warn!("Miner is already running");
        return -2;
    }
    STOP_REQUESTED.store(false, Ordering::SeqCst);

    let config = Config {
        pool,
        wallet,
        worker: if worker.trim().is_empty() {
            "android".to_string()
        } else {
            worker
        },
        password: if password.is_empty() {
            "x".to_string()
        } else {
            password
        },
        difficulty: 0.05,
        algo,
        threads: if threads > 0 {
            Some(threads as usize)
        } else {
            pin_cpus.as_ref().map(|list| list.len())
        },
        pin_cpus,
        log_level: "info".to_string(),
    };

    let stats = Arc::new(Stats::new());
    *ACTIVE_STATS.lock().unwrap() = Some(stats.clone());
    let stats_for_thread = stats.clone();

    let spawn = std::thread::Builder::new()
        .name("verus-miner".to_string())
        .spawn(move || {
            let rt = match tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
            {
                Ok(rt) => rt,
                Err(e) => {
                    log::error!("Failed to build Tokio runtime: {e}");
                    stats_for_thread.set_stopped(Some(&format!("runtime error: {e}")));
                    RUNNING.store(false, Ordering::SeqCst);
                    return;
                }
            };
            let stats_for_miner = stats_for_thread.clone();
            let result = rt.block_on(async move {
                let stop_flag = Arc::new(AtomicBool::new(false));
                let stop_flag_for_worker = stop_flag.clone();
                let stop_poller = tokio::spawn(async move {
                    loop {
                        if STOP_REQUESTED.load(Ordering::SeqCst) {
                            stop_flag_for_worker.store(true, Ordering::SeqCst);
                            break;
                        }
                        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                    }
                });
                let miner = crate::miner::Miner::with_stop_flag(config, stats_for_miner, stop_flag);
                let run = miner.run();
                tokio::select! {
                    result = run => {
                        stop_poller.abort();
                        result
                    },
                    _ = async {
                        loop {
                            if STOP_REQUESTED.load(Ordering::SeqCst) {
                                break;
                            }
                            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                        }
                    } => {
                        stop_poller.abort();
                        Err("Stopped by user".to_string())
                    }
                }
            });
            match result {
                Ok(()) => stats_for_thread.set_stopped(None),
                Err(e) => {
                    log::error!("Fatal miner error: {e}");
                    stats_for_thread.set_stopped(Some(&e));
                }
            }
            RUNNING.store(false, Ordering::SeqCst);
        });

    match spawn {
        Ok(_) => 0,
        Err(e) => {
            log::error!("Failed to spawn miner thread: {e}");
            let msg = format!("thread spawn failed: {e}");
            stats.set_stopped(Some(&msg));
            RUNNING.store(false, Ordering::SeqCst);
            -3
        }
    }
}

/// `public static native String getStatus();`
///
/// Returns a JSON snapshot with `running`, `phase`, local hashrate in H/s,
/// accepted/rejected/found share counters, uptime, current job, target, etc.
#[no_mangle]
pub extern "system" fn Java_com_verusminer_MinerNative_getStatus<'local>(
    env: JNIEnv<'local>,
    _class: JClass<'local>,
) -> jni::sys::jstring {
    let running = RUNNING.load(Ordering::SeqCst);
    let stats = ACTIVE_STATS.lock().unwrap().clone();
    let payload = match stats {
        Some(stats) => stats.to_json(running),
        None => json!({
            "running": false,
            "phase": "idle",
            "connected": false,
            "authorized": false,
            "mining": false,
            "hashrate": 0.0,
            "hashrateAvg": 0.0,
            "hashes": 0,
            "accepted": 0,
            "rejected": 0,
            "found": 0,
            "uptimeSecs": 0.0,
            "jobId": "",
            "solutionVersion": null,
            "target": "",
            "algo": "",
            "pool": "",
            "worker": "",
            "threads": 0,
            "lastError": "",
            "lastRejection": ""
        })
        .to_string(),
    };
    match env.new_string(payload) {
        Ok(s) => s.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

/// `public static native boolean isRunning();`
#[no_mangle]
pub extern "system" fn Java_com_verusminer_MinerNative_isRunning<'local>(
    _env: JNIEnv<'local>,
    _class: JClass<'local>,
) -> jni::sys::jboolean {
    if RUNNING.load(Ordering::SeqCst) {
        1
    } else {
        0
    }
}

/// `public static native boolean stop();`
///
/// Requests the running miner runtime to stop. The Tokio/Stratum loop and all
/// mining worker threads observe this flag and shut down best-effort.
#[no_mangle]
pub extern "system" fn Java_com_verusminer_MinerNative_stop<'local>(
    _env: JNIEnv<'local>,
    _class: JClass<'local>,
) -> jni::sys::jboolean {
    if !RUNNING.load(Ordering::SeqCst) {
        return 0;
    }
    STOP_REQUESTED.store(true, Ordering::SeqCst);
    if let Some(stats) = ACTIVE_STATS.lock().unwrap().clone() {
        stats.set_stopped(Some("Stopped by user"));
    }
    1
}

/// `public static native String version();`
#[no_mangle]
pub extern "system" fn Java_com_verusminer_MinerNative_version<'local>(
    env: JNIEnv<'local>,
    _class: JClass<'local>,
) -> jni::sys::jstring {
    match env.new_string(env!("CARGO_PKG_VERSION")) {
        Ok(s) => s.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}
