package com.verusminer;

/** JNI bridge to the Rust verus-miner library (libverus_miner.so). */
public final class MinerNative {
    static {
        System.loadLibrary("verus_miner");
    }

    private MinerNative() {}

    /**
     * Start mining on a background thread inside the Rust library.
     *
     * @param cpuList optional comma-separated CPU ids to pin the workers to
     *                (custom Big/Little thread selection), e.g. "4,5,0,1".
     *                Empty string means automatic Big-first pinning.
     * @return 0 on success, -1 bad arguments, -2 already running,
     *         -3 could not start the worker thread/runtime.
     */
    public static native int start(
            String pool,
            String wallet,
            String worker,
            String password,
            int threads,
            String algo,
            String cpuList);

    /** True while the native miner thread is running. */
    public static native boolean isRunning();

    /** Request the native miner runtime and all worker threads to stop. */
    public static native boolean stop();

    /**
     * Live miner status as a JSON string: running, phase, connected,
     * authorized, mining, hashrate (H/s), hashrateAvg, hashes, accepted,
     * rejected, found, uptimeSecs, jobId, solutionVersion, target, algo,
     * pool, worker, threads, lastError, lastRejection.
     */
    public static native String getStatus();

    /** Rust crate version, e.g. "0.1.0". */
    public static native String version();
}
