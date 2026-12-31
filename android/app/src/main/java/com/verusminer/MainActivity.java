package com.verusminer;

import android.app.Activity;
import android.content.Context;
import android.content.SharedPreferences;
import android.content.res.ColorStateList;
import android.graphics.Color;
import android.graphics.Typeface;
import android.graphics.drawable.ColorDrawable;
import android.graphics.drawable.GradientDrawable;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.os.PowerManager;
import android.text.InputType;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.widget.AdapterView;
import android.widget.ArrayAdapter;
import android.widget.Button;
import android.widget.EditText;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.Spinner;
import android.widget.TextView;
import android.widget.Toast;

import org.json.JSONObject;

import java.io.File;
import java.io.FileInputStream;
import java.util.ArrayList;
import java.util.Collections;
import java.util.Comparator;
import java.util.Iterator;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

/**
 * Single-activity UI for the Verus CPU miner.
 *
 * Tab 1 (Miner): wallet + worker + VIPoR server preset + visible thread-count
 * picker with CPU Big/Little cluster info, optional advanced settings, and a
 * live local mining dashboard (hashrate, shares, uptime).
 *
 * Tab 2 (Status VIPoR): earnings/balance and pool/worker hashrate fetched from
 * VIPoR's public REST API, refreshed automatically every 60 seconds.
 *
 * Native logs: adb logcat -s VerusMiner
 */
public class MainActivity extends Activity {
    private static final String PREFS = "verus_miner";

    private static final int COLOR_BG = 0xFF0B1220;
    private static final int COLOR_CARD = 0xFF121B2E;
    private static final int COLOR_CARD_ALT = 0xFF1B2740;
    private static final int COLOR_STROKE = 0xFF26344F;
    private static final int COLOR_TEXT = 0xFFF1F5F9;
    private static final int COLOR_MUTED = 0xFF94A3B8;
    private static final int COLOR_HINT = 0xFF64748B;
    private static final int COLOR_GREEN = 0xFF4ADE80;
    private static final int COLOR_YELLOW = 0xFFFBBF24;
    private static final int COLOR_RED = 0xFFF87171;
    private static final int COLOR_BLUE = 0xFF60A5FA;
    private static final int COLOR_ACCENT = 0xFF3B82F6;
    private static final int COLOR_PRIMARY = 0xFF16A34A;
    private static final int COLOR_PURPLE = 0xFFA78BFA;

    private static final String[] VIPOR_SERVER_LABELS = {
            "VIPoR Singapura (Asia Tenggara)",
            "VIPoR Korea (Asia Timur)",
            "VIPoR Hong Kong (Asia Timur)",
            "VIPoR Jerman (Eropa Tengah)",
            "VIPoR Polandia (Eropa Timur)",
            "VIPoR Prancis (Gravelines)",
            "VIPoR AS Timur (Atlanta)",
            "VIPoR AS Barat (San Jose)",
            "VIPoR AS Chicago (Utara)",
            "VIPoR Kanada (Montreal)",
    };
    private static final String[] VIPOR_SERVER_URLS = {
            "stratum+tcp://sg.vipor.net:5040",
            "stratum+tcp://ap.vipor.net:5040",
            "stratum+tcp://cn.vipor.net:5040",
            "stratum+tcp://de.vipor.net:5040",
            "stratum+tcp://pl.vipor.net:5040",
            "stratum+tcp://fr.vipor.net:5040",
            "stratum+tcp://usse.vipor.net:5040",
            "stratum+tcp://usw.vipor.net:5040",
            "stratum+tcp://us.vipor.net:5040",
            "stratum+tcp://ca.vipor.net:5040",
    };
    private static final String CUSTOM_SERVER_LABEL = "Lainnya (input manual)";
    private static final String CUSTOM_THREAD_LABEL = "Kustom — atur Big/Little per core";

    private SharedPreferences prefs;
    private Handler uiHandler;
    private ExecutorService executor;
    private boolean nativeLoaded;
    private int currentTab = 0;

    // Tabs and header.
    private TextView tabMiner;
    private TextView tabVipor;
    private View minerScroll;
    private View viporScroll;
    private TextView headerStatusText;

    // Miner tab: configuration.
    private EditText walletField;
    private EditText workerField;
    private Spinner serverSpinner;
    private LinearLayout customPoolRow;
    private EditText customPoolField;
    private TextView advancedToggle;
    private LinearLayout advancedPanel;
    private EditText passwordField;
    private EditText algoField;
    private Spinner threadsSpinner;
    private LinearLayout customThreadsBox;
    private TextView customThreadsTotalText;
    private TextView cpuSummaryText;
    private LinearLayout cpuClustersBox;
    private TextView cpuSourceText;
    private String topologySourceLabel = "";
    private Button startButton;

    // Detected CPU topology (big.LITTLE clusters) for the thread picker.
    private final List<CpuCluster> cpuClusters = new ArrayList<>();
    private int cpuCoreCount = 1;
    private int bigCoreCount = 1;
    // Cluster breakdown shown in the dashboard while a custom selection runs,
    // e.g. "1 Big + 4 Little" (empty when the selection is not custom).
    private String activeThreadSummary = "";

    // Miner tab: local live status.
    private TextView localHashrateText;
    private TextView localHashrateSubText;
    private TextView localPhaseText;
    private TextView localErrorText;
    private TextView statAccepted;
    private TextView statRejected;
    private TextView statFound;
    private TextView statThreads;
    private TextView statUptime;
    private TextView statHashes;
    private TextView statJob;
    private TextView statAlgo;
    private TextView statPool;
    private TextView statTarget;

    // VIPoR tab.
    private TextView viporUpdatedText;
    private TextView viporErrorText;
    private Button viporRefreshButton;
    private TextView viporPendingBalance;
    private TextView viporEstimatedBalance;
    private TextView viporTodayPaid;
    private TextView viporTotalPaid;
    private TextView viporPendingShares;
    private TextView viporLastPayment;
    private TextView viporWorkerName;
    private TextView viporWorkerHashrate;
    private TextView viporWorkerShares;
    private TextView viporWorkerSource;
    private TextView viporTotalWorkers;
    private TextView viporTotalWorkersHashrate;
    private LinearLayout viporWorkersList;
    private TextView viporPoolHashrate;
    private TextView viporPoolMiners;
    private TextView viporPoolSps;
    private TextView viporPoolHeight;
    private TextView viporNetworkHashrate;
    private TextView viporPoolFee;
    private TextView viporPoolMinPayout;
    private TextView viporPoolLastBlock;

    private volatile boolean viporLoading = false;
    private long lastViporFetchMs = 0L;
    private PowerManager.WakeLock wakeLock;
    private boolean advancedVisible = false;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        prefs = getSharedPreferences(PREFS, MODE_PRIVATE);
        uiHandler = new Handler(Looper.getMainLooper());
        executor = Executors.newSingleThreadExecutor();
        nativeLoaded = loadNative();

        detectCpuTopology();
        buildUi();
        loadSavedSettings();
        selectTab(0);
    }

    @Override
    protected void onResume() {
        super.onResume();
        uiHandler.post(localPoller);
        uiHandler.removeCallbacks(viporAutoRefresh);
        uiHandler.postDelayed(viporAutoRefresh, 60000L);
        updateAdvancedVisibility();
    }

    @Override
    protected void onPause() {
        uiHandler.removeCallbacks(localPoller);
        uiHandler.removeCallbacks(viporAutoRefresh);
        super.onPause();
    }

    @Override
    protected void onDestroy() {
        uiHandler.removeCallbacksAndMessages(null);
        executor.shutdownNow();
        if (wakeLock != null && wakeLock.isHeld()) {
            wakeLock.release();
        }
        super.onDestroy();
    }

    private boolean loadNative() {
        try {
            System.loadLibrary("verus_miner");
            return true;
        } catch (Throwable t) {
            return false;
        }
    }

    // ---------------------------------------------------------------------
    // UI construction
    // ---------------------------------------------------------------------

    private void buildUi() {
        LinearLayout root = new LinearLayout(this);
        root.setOrientation(LinearLayout.VERTICAL);
        root.setBackgroundColor(COLOR_BG);
        root.setFitsSystemWindows(true);

        // Header: title + always-visible live status pill.
        LinearLayout header = new LinearLayout(this);
        header.setOrientation(LinearLayout.VERTICAL);
        header.setPadding(dp(16), dp(12), dp(16), dp(6));

        LinearLayout titleRow = new LinearLayout(this);
        titleRow.setOrientation(LinearLayout.HORIZONTAL);
        titleRow.setGravity(Gravity.CENTER_VERTICAL);

        TextView title = new TextView(this);
        title.setText("Vipor Verus Miner");
        title.setTextColor(COLOR_TEXT);
        title.setTextSize(24);
        title.setTypeface(Typeface.DEFAULT, Typeface.BOLD);
        titleRow.addView(title, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));

        TextView version = new TextView(this);
        version.setText("v" + safeVersion());
        version.setTextColor(COLOR_MUTED);
        version.setTextSize(12);
        version.setGravity(Gravity.END);
        titleRow.addView(version);

        header.addView(titleRow);

        headerStatusText = new TextView(this);
        headerStatusText.setText("Siap • 0.0 H/s");
        headerStatusText.setTextColor(COLOR_MUTED);
        headerStatusText.setTextSize(13);
        headerStatusText.setPadding(0, dp(2), 0, 0);
        header.addView(headerStatusText);
        root.addView(header);

        // Tabs.
        LinearLayout tabBar = new LinearLayout(this);
        tabBar.setOrientation(LinearLayout.HORIZONTAL);
        tabBar.setPadding(dp(12), dp(4), dp(12), dp(8));
        tabMiner = makeTab("Miner");
        tabVipor = makeTab("Status VIPoR");
        tabBar.addView(tabMiner);
        tabBar.addView(tabVipor);
        root.addView(tabBar);

        // Content.
        FrameLayout content = new FrameLayout(this);
        content.setLayoutParams(new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f));
        minerScroll = buildMinerTab();
        viporScroll = buildViporTab();
        content.addView(minerScroll);
        content.addView(viporScroll);
        root.addView(content);

        setContentView(root);
    }

    private TextView makeTab(String label) {
        TextView tab = new TextView(this);
        tab.setText(label);
        tab.setTextSize(14);
        tab.setGravity(Gravity.CENTER);
        tab.setPadding(dp(8), dp(10), dp(8), dp(10));
        tab.setClickable(true);
        tab.setFocusable(true);
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
        lp.setMargins(dp(4), 0, dp(4), 0);
        tab.setLayoutParams(lp);
        return tab;
    }

    private void selectTab(int index) {
        currentTab = index;
        minerScroll.setVisibility(index == 0 ? View.VISIBLE : View.GONE);
        viporScroll.setVisibility(index == 1 ? View.VISIBLE : View.GONE);
        styleTab(tabMiner, index == 0);
        styleTab(tabVipor, index == 1);
        if (index == 0) {
            tabMiner.setOnClickListener(v -> { /* already selected */ });
        } else {
            tabMiner.setOnClickListener(v -> selectTab(0));
        }
        if (index == 1) {
            tabVipor.setOnClickListener(v -> { /* already selected */ });
            if (!viporLoading && System.currentTimeMillis() - lastViporFetchMs > 30000L) {
                fetchViporStatus();
            }
        } else {
            tabVipor.setOnClickListener(v -> selectTab(1));
        }
    }

    private void styleTab(TextView tab, boolean selected) {
        tab.setTextColor(selected ? COLOR_TEXT : COLOR_MUTED);
        tab.setTypeface(Typeface.DEFAULT, selected ? Typeface.BOLD : Typeface.NORMAL);
        tab.setBackground(makeRoundRect(
                selected ? COLOR_CARD_ALT : Color.TRANSPARENT,
                selected ? COLOR_ACCENT : Color.TRANSPARENT,
                10));
    }

    private ScrollView buildMinerTab() {
        ScrollView scroll = new ScrollView(this);
        scroll.setFillViewport(true);
        scroll.setBackgroundColor(COLOR_BG);
        scroll.setLayoutParams(new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));

        LinearLayout col = new LinearLayout(this);
        col.setOrientation(LinearLayout.VERTICAL);
        col.setPadding(dp(12), dp(4), dp(12), dp(28));
        scroll.addView(col);

        // ---- Setup card ----
        LinearLayout setupCard = makeCard(col);
        addCardHeading(setupCard, "Mulai Mining");

        addFieldLabel(setupCard, "Wallet Verus (alamat R...)");
        walletField = makeEdit("Contoh: RYourWalletAddress",
                InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD);
        setupCard.addView(walletField, inputParams());

        addFieldLabel(setupCard, "Nama Worker");
        workerField = makeEdit("Contoh: android-1", InputType.TYPE_CLASS_TEXT);
        setupCard.addView(workerField, inputParams());

        addFieldLabel(setupCard, "Server Mining (VIPoR, koneksi TCP biasa)");
        serverSpinner = new Spinner(this);
        setupCard.addView(serverSpinner, inputParams());
        customPoolRow = new LinearLayout(this);
        customPoolRow.setOrientation(LinearLayout.VERTICAL);
        customPoolField = makeEdit("stratum+tcp://host:port", InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_URI);
        customPoolRow.addView(customPoolField, inputParams());
        setupCard.addView(customPoolRow);
        setupServerSpinner();

        addFieldLabel(setupCard, "Jumlah Thread Mining");
        threadsSpinner = new Spinner(this);
        setupCard.addView(threadsSpinner, inputParams());
        setupThreadSpinner();

        customThreadsBox = buildCustomThreadsBox();
        customThreadsBox.setVisibility(View.GONE);
        setupCard.addView(customThreadsBox);

        LinearLayout cpuBox = new LinearLayout(this);
        cpuBox.setOrientation(LinearLayout.VERTICAL);
        cpuBox.setPadding(dp(10), dp(8), dp(10), dp(8));
        cpuBox.setBackground(makeRoundRect(COLOR_CARD_ALT, COLOR_STROKE, 10));
        LinearLayout.LayoutParams cpuLp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        cpuLp.setMargins(0, dp(8), 0, 0);
        setupCard.addView(cpuBox, cpuLp);

        cpuSummaryText = new TextView(this);
        cpuSummaryText.setTextColor(COLOR_TEXT);
        cpuSummaryText.setTextSize(12);
        cpuSummaryText.setTypeface(Typeface.DEFAULT, Typeface.BOLD);
        cpuBox.addView(cpuSummaryText);

        cpuClustersBox = new LinearLayout(this);
        cpuClustersBox.setOrientation(LinearLayout.VERTICAL);
        cpuBox.addView(cpuClustersBox);

        cpuSourceText = new TextView(this);
        cpuSourceText.setTextColor(COLOR_HINT);
        cpuSourceText.setTextSize(10);
        cpuSourceText.setPadding(0, dp(5), 0, 0);
        cpuBox.addView(cpuSourceText);

        TextView cpuHint = new TextView(this);
        cpuHint.setText("Big/Mid/Little dibaca dari info kernel HP (cpufreq policy / topologi / kapasitas), "
                + "bukan perkiraan. Mode angka memprioritaskan core Big; pilih \"Kustom\" untuk mengatur sendiri.");
        cpuHint.setTextColor(COLOR_MUTED);
        cpuHint.setTextSize(10);
        cpuHint.setPadding(0, dp(6), 0, 0);
        cpuBox.addView(cpuHint);
        renderCpuTopology();

        advancedToggle = new TextView(this);
        advancedToggle.setText("Pengaturan lanjutan (opsional) ▾");
        advancedToggle.setTextColor(COLOR_BLUE);
        advancedToggle.setTextSize(13);
        advancedToggle.setPadding(0, dp(8), 0, dp(8));
        advancedToggle.setOnClickListener(v -> {
            advancedVisible = !advancedVisible;
            updateAdvancedVisibility();
        });
        setupCard.addView(advancedToggle);

        advancedPanel = new LinearLayout(this);
        advancedPanel.setOrientation(LinearLayout.VERTICAL);

        addFieldLabel(advancedPanel, "Password pool");
        passwordField = makeEdit("c=VRSC", InputType.TYPE_CLASS_TEXT);
        advancedPanel.addView(passwordField, inputParams());

        addFieldLabel(advancedPanel, "Algoritma (auto / v22 / v23)");
        algoField = makeEdit("auto", InputType.TYPE_CLASS_TEXT);
        advancedPanel.addView(algoField, inputParams());

        setupCard.addView(advancedPanel);

        startButton = makeButton("Mulai Mining", COLOR_PRIMARY);
        startButton.setOnClickListener(v -> {
            if (MinerNative.isRunning()) {
                stopMining();
            } else {
                startMining();
            }
        });
        setupCard.addView(startButton);

        TextView setupHint = new TextView(this);
        setupHint.setText("Cukup isi wallet dan nama worker. Jumlah thread bisa diatur di atas (Otomatis, angka tetap, "
                + "atau Kustom per core Big/Little). Password default c=VRSC dan server VIPoR Singapura biasanya "
                + "paling cepat untuk Indonesia.");
        setupHint.setTextColor(COLOR_MUTED);
        setupHint.setTextSize(11);
        setupHint.setPadding(0, dp(8), 0, 0);
        setupCard.addView(setupHint);

        // ---- Live local status card ----
        LinearLayout liveCard = makeCard(col);
        addCardHeading(liveCard, "Kecepatan & Status Mining (Lokal)");

        localHashrateText = new TextView(this);
        localHashrateText.setText("0.0 H/s");
        localHashrateText.setTextColor(COLOR_GREEN);
        localHashrateText.setTextSize(36);
        localHashrateText.setTypeface(Typeface.DEFAULT, Typeface.BOLD);
        liveCard.addView(localHashrateText);

        localHashrateSubText = new TextView(this);
        localHashrateSubText.setText("Rata-rata 0.0 H/s • 0 thread");
        localHashrateSubText.setTextColor(COLOR_MUTED);
        localHashrateSubText.setTextSize(12);
        liveCard.addView(localHashrateSubText);

        localPhaseText = new TextView(this);
        localPhaseText.setText("Siap");
        localPhaseText.setTextColor(COLOR_MUTED);
        localPhaseText.setTextSize(14);
        localPhaseText.setTypeface(Typeface.DEFAULT, Typeface.BOLD);
        localPhaseText.setPadding(0, dp(10), 0, dp(2));
        liveCard.addView(localPhaseText);

        localErrorText = new TextView(this);
        localErrorText.setTextColor(COLOR_RED);
        localErrorText.setTextSize(12);
        localErrorText.setVisibility(View.GONE);
        localErrorText.setPadding(0, dp(2), 0, dp(4));
        liveCard.addView(localErrorText);

        statAccepted = addValueRow(liveCard, "Share diterima (Accepted)", "0");
        statRejected = addValueRow(liveCard, "Share ditolak (Rejected)", "0");
        statFound = addValueRow(liveCard, "Share ditemukan (Found)", "0");
        statThreads = addValueRow(liveCard, "Thread mining", "-");
        statUptime = addValueRow(liveCard, "Uptime", "00:00:00");
        statHashes = addValueRow(liveCard, "Total hash dihitung", "0");
        statJob = addValueRow(liveCard, "Job aktif", "-");
        statAlgo = addValueRow(liveCard, "Algoritma", "-");
        statTarget = addValueRow(liveCard, "Target pool", "-");
        statPool = addValueRow(liveCard, "Server / Worker", "-");

        TextView logHint = new TextView(this);
        logHint.setText("Log native: adb logcat -s VerusMiner");
        logHint.setTextColor(COLOR_HINT);
        logHint.setTextSize(10);
        logHint.setPadding(0, dp(4), 0, 0);
        liveCard.addView(logHint);

        return scroll;
    }

    private ScrollView buildViporTab() {
        ScrollView scroll = new ScrollView(this);
        scroll.setFillViewport(true);
        scroll.setBackgroundColor(COLOR_BG);
        scroll.setLayoutParams(new FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));

        LinearLayout col = new LinearLayout(this);
        col.setOrientation(LinearLayout.VERTICAL);
        col.setPadding(dp(12), dp(4), dp(12), dp(28));
        scroll.addView(col);

        // Intro / refresh card.
        LinearLayout introCard = makeCard(col);
        addCardHeading(introCard, "Status Mining di VIPoR");

        TextView intro = new TextView(this);
        intro.setText("Data diambil dari API publik VIPoR berdasarkan alamat wallet Anda, "
                + "jadi Anda tidak perlu membuka situs VIPoR untuk mengecek pendapatan. "
                + "Hashrate pool biasanya diperbarui setiap sekitar 10 menit.");
        intro.setTextColor(COLOR_MUTED);
        intro.setTextSize(12);
        introCard.addView(intro);

        viporUpdatedText = new TextView(this);
        viporUpdatedText.setText("Belum dimuat");
        viporUpdatedText.setTextColor(COLOR_MUTED);
        viporUpdatedText.setTextSize(12);
        viporUpdatedText.setPadding(0, dp(8), 0, dp(4));
        introCard.addView(viporUpdatedText);

        viporRefreshButton = makeButton("Muat Ulang Sekarang", COLOR_ACCENT);
        viporRefreshButton.setOnClickListener(v -> fetchViporStatus());
        introCard.addView(viporRefreshButton);

        viporErrorText = new TextView(this);
        viporErrorText.setTextColor(COLOR_RED);
        viporErrorText.setTextSize(12);
        viporErrorText.setVisibility(View.GONE);
        viporErrorText.setPadding(0, dp(6), 0, 0);
        introCard.addView(viporErrorText);

        // Account card.
        LinearLayout accountCard = makeCard(col);
        addCardHeading(accountCard, "Pendapatan & Saldo (VRSC)");
        viporPendingBalance = addValueRow(accountCard, "Pending balance", "-");
        viporEstimatedBalance = addValueRow(accountCard, "Estimasi balance", "-");
        viporTodayPaid = addValueRow(accountCard, "Dibayar hari ini", "-");
        viporTotalPaid = addValueRow(accountCard, "Total dibayar", "-");
        viporPendingShares = addValueRow(accountCard, "Pending shares", "-");
        viporLastPayment = addValueRow(accountCard, "Pembayaran terakhir", "-");

        // Worker card.
        LinearLayout workerCard = makeCard(col);
        addCardHeading(workerCard, "Worker Anda di VIPoR");
        viporWorkerName = addValueRow(workerCard, "Nama worker", "-");
        viporWorkerHashrate = addValueRow(workerCard, "Hashrate worker (pool)", "-");
        viporWorkerShares = addValueRow(workerCard, "Shares/detik", "-");
        viporWorkerSource = addValueRow(workerCard, "Region server", "-");
        viporTotalWorkers = addValueRow(workerCard, "Jumlah worker di wallet", "-");
        viporTotalWorkersHashrate = addValueRow(workerCard, "Total hashrate semua worker", "-");

        TextView listLabel = new TextView(this);
        listLabel.setText("Daftar worker");
        listLabel.setTextColor(COLOR_MUTED);
        listLabel.setTextSize(12);
        listLabel.setPadding(0, dp(10), 0, dp(4));
        workerCard.addView(listLabel);

        viporWorkersList = new LinearLayout(this);
        viporWorkersList.setOrientation(LinearLayout.VERTICAL);
        workerCard.addView(viporWorkersList);

        // Pool card.
        LinearLayout poolCard = makeCard(col);
        addCardHeading(poolCard, "Statistik Pool VIPoR");
        viporPoolHashrate = addValueRow(poolCard, "Hashrate pool", "-");
        viporPoolMiners = addValueRow(poolCard, "Miner terhubung", "-");
        viporPoolSps = addValueRow(poolCard, "Shares/detik pool", "-");
        viporPoolHeight = addValueRow(poolCard, "Tinggi blok jaringan", "-");
        viporNetworkHashrate = addValueRow(poolCard, "Hashrate jaringan", "-");
        viporPoolFee = addValueRow(poolCard, "Fee pool", "-");
        viporPoolMinPayout = addValueRow(poolCard, "Minimal pembayaran", "-");
        viporPoolLastBlock = addValueRow(poolCard, "Blok terakhir pool", "-");

        return scroll;
    }

    private void setupServerSpinner() {
        List<String> labels = new ArrayList<>();
        Collections.addAll(labels, VIPOR_SERVER_LABELS);
        labels.add(CUSTOM_SERVER_LABEL);

        ArrayAdapter<String> adapter = makeSpinnerAdapter(labels);
        serverSpinner.setAdapter(adapter);
        serverSpinner.setPopupBackgroundDrawable(new ColorDrawable(COLOR_CARD_ALT));
        serverSpinner.setBackgroundTintList(ColorStateList.valueOf(COLOR_ACCENT));
        serverSpinner.setOnItemSelectedListener(new AdapterView.OnItemSelectedListener() {
            @Override
            public void onItemSelected(AdapterView<?> parent, View view, int position, long id) {
                boolean custom = position == VIPOR_SERVER_URLS.length;
                customPoolRow.setVisibility(custom ? View.VISIBLE : View.GONE);
            }

            @Override
            public void onNothingSelected(AdapterView<?> parent) {
                // Keep current visibility.
            }
        });
    }

    private ArrayAdapter<String> makeSpinnerAdapter(List<String> labels) {
        ArrayAdapter<String> adapter = new ArrayAdapter<String>(
                this, android.R.layout.simple_spinner_item, labels) {
            @Override
            public View getView(int position, View convertView, ViewGroup parent) {
                TextView v = (TextView) super.getView(position, convertView, parent);
                v.setTextColor(COLOR_TEXT);
                v.setTextSize(14);
                v.setPadding(0, dp(8), 0, dp(8));
                return v;
            }

            @Override
            public View getDropDownView(int position, View convertView, ViewGroup parent) {
                TextView v = (TextView) super.getDropDownView(position, convertView, parent);
                v.setTextColor(COLOR_TEXT);
                v.setTextSize(14);
                v.setBackgroundColor(COLOR_CARD_ALT);
                v.setPadding(dp(12), dp(12), dp(12), dp(12));
                return v;
            }
        };
        adapter.setDropDownViewResource(android.R.layout.simple_spinner_dropdown_item);
        return adapter;
    }

    // ---------------------------------------------------------------------
    // Thread picker + CPU topology (big.LITTLE)
    // ---------------------------------------------------------------------

    private void setupThreadSpinner() {
        List<String> labels = new ArrayList<>();
        labels.add("Otomatis — semua core (" + cpuCoreCount + " thread)");
        boolean hasBigLittle = cpuClusters.size() >= 2;
        String mixedSuffix = "";
        if (hasBigLittle) {
            StringBuilder sb = new StringBuilder("Big + ");
            for (int c = 1; c < cpuClusters.size(); c++) {
                if (c > 1) {
                    sb.append(" + ");
                }
                sb.append(prettyClusterName(cpuClusters.get(c).label));
            }
            mixedSuffix = " (" + sb + ")";
        }
        for (int i = 1; i <= cpuCoreCount; i++) {
            String suffix = "";
            if (i == cpuCoreCount) {
                suffix = " (semua core)";
            } else if (hasBigLittle && i <= bigCoreCount) {
                suffix = " (core Big)";
            } else if (hasBigLittle) {
                suffix = mixedSuffix;
            }
            labels.add(i + " thread" + suffix);
        }
        labels.add(CUSTOM_THREAD_LABEL);
        threadsSpinner.setAdapter(makeSpinnerAdapter(labels));
        threadsSpinner.setPopupBackgroundDrawable(new ColorDrawable(COLOR_CARD_ALT));
        threadsSpinner.setBackgroundTintList(ColorStateList.valueOf(COLOR_ACCENT));
        threadsSpinner.setOnItemSelectedListener(new AdapterView.OnItemSelectedListener() {
            @Override
            public void onItemSelected(AdapterView<?> parent, View view, int position, long id) {
                updateCustomThreadsVisibility();
            }

            @Override
            public void onNothingSelected(AdapterView<?> parent) {
                // Keep current visibility.
            }
        });
    }

    /** Custom Big/Little thread panel, shown only when "Kustom" is selected. */
    private LinearLayout buildCustomThreadsBox() {
        LinearLayout box = new LinearLayout(this);
        box.setOrientation(LinearLayout.VERTICAL);
        box.setPadding(dp(10), dp(8), dp(10), dp(8));
        box.setBackground(makeRoundRect(COLOR_CARD_ALT, COLOR_STROKE, 10));
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        lp.setMargins(0, dp(8), 0, 0);
        box.setLayoutParams(lp);

        TextView title = new TextView(this);
        title.setText("Pilih jumlah thread per cluster");
        title.setTextColor(COLOR_TEXT);
        title.setTextSize(12);
        title.setTypeface(Typeface.DEFAULT, Typeface.BOLD);
        box.addView(title);

        for (CpuCluster c : cpuClusters) {
            c.selected = c.coreIds.size();
            box.addView(buildClusterSelectorRow(c));
        }

        customThreadsTotalText = new TextView(this);
        customThreadsTotalText.setTextSize(12);
        customThreadsTotalText.setTypeface(Typeface.DEFAULT, Typeface.BOLD);
        customThreadsTotalText.setPadding(0, dp(8), 0, 0);
        box.addView(customThreadsTotalText);
        updateCustomThreadsTotal();
        return box;
    }

    private View buildClusterSelectorRow(final CpuCluster c) {
        LinearLayout row = new LinearLayout(this);
        row.setOrientation(LinearLayout.HORIZONTAL);
        row.setGravity(Gravity.CENTER_VERTICAL);
        row.setPadding(0, dp(6), 0, 0);

        TextView badge = new TextView(this);
        badge.setText(c.label);
        badge.setTextColor(c.color);
        badge.setTextSize(10);
        badge.setTypeface(Typeface.DEFAULT, Typeface.BOLD);
        badge.setGravity(Gravity.CENTER);
        badge.setPadding(dp(7), dp(2), dp(7), dp(2));
        badge.setBackground(makeRoundRect(COLOR_CARD, c.color, 6));
        row.addView(badge);

        TextView name = new TextView(this);
        name.setText(prettyClusterName(c.label) + " • " + c.coreIds.size() + " core");
        name.setTextColor(COLOR_TEXT);
        name.setTextSize(12);
        LinearLayout.LayoutParams nameLp = new LinearLayout.LayoutParams(
                0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f);
        nameLp.setMargins(dp(8), 0, 0, 0);
        row.addView(name, nameLp);

        final TextView countView = new TextView(this);
        countView.setText(String.valueOf(c.selected));
        countView.setTextColor(COLOR_TEXT);
        countView.setTextSize(14);
        countView.setTypeface(Typeface.DEFAULT, Typeface.BOLD);
        countView.setGravity(Gravity.CENTER);
        countView.setLayoutParams(new LinearLayout.LayoutParams(dp(30), dp(36)));
        c.countView = countView;

        final CpuCluster cluster = c;
        TextView minus = makeStepButton("−");
        minus.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                if (cluster.selected > 0) {
                    cluster.selected--;
                    countView.setText(String.valueOf(cluster.selected));
                }
                updateCustomThreadsTotal();
            }
        });
        TextView plus = makeStepButton("+");
        plus.setOnClickListener(new View.OnClickListener() {
            @Override
            public void onClick(View v) {
                if (cluster.selected < cluster.coreIds.size()) {
                    cluster.selected++;
                    countView.setText(String.valueOf(cluster.selected));
                }
                updateCustomThreadsTotal();
            }
        });
        row.addView(minus);
        row.addView(countView);
        row.addView(plus);
        return row;
    }

    private TextView makeStepButton(String glyph) {
        TextView b = new TextView(this);
        b.setText(glyph);
        b.setTextColor(COLOR_TEXT);
        b.setTextSize(18);
        b.setTypeface(Typeface.DEFAULT, Typeface.BOLD);
        b.setGravity(Gravity.CENTER);
        b.setBackground(makeRoundRect(COLOR_CARD, COLOR_ACCENT, 8));
        b.setClickable(true);
        b.setFocusable(true);
        b.setLayoutParams(new LinearLayout.LayoutParams(dp(38), dp(36)));
        return b;
    }

    private boolean isCustomThreadMode() {
        if (threadsSpinner == null) {
            return false;
        }
        return threadsSpinner.getSelectedItemPosition() == cpuCoreCount + 1;
    }

    private void updateCustomThreadsVisibility() {
        if (customThreadsBox != null) {
            customThreadsBox.setVisibility(isCustomThreadMode() ? View.VISIBLE : View.GONE);
        }
    }

    private int customThreadTotal() {
        int total = 0;
        for (CpuCluster c : cpuClusters) {
            total += Math.max(0, Math.min(c.selected, c.coreIds.size()));
        }
        return total;
    }

    /** e.g. "1 Big + 4 Little" for the selected custom counts (zero skipped). */
    private String customSelectionSummary() {
        StringBuilder sb = new StringBuilder();
        for (CpuCluster c : cpuClusters) {
            if (c.selected <= 0) {
                continue;
            }
            if (sb.length() > 0) {
                sb.append(" + ");
            }
            sb.append(c.selected).append(" ").append(prettyClusterName(c.label));
        }
        return sb.toString();
    }

    /** CPU ids for the custom selection: first `selected` cores of each cluster. */
    private List<Integer> selectedCustomCpuIds() {
        List<Integer> ids = new ArrayList<>();
        for (CpuCluster c : cpuClusters) {
            List<Integer> sorted = new ArrayList<>(c.coreIds);
            Collections.sort(sorted);
            int take = Math.max(0, Math.min(c.selected, sorted.size()));
            ids.addAll(sorted.subList(0, take));
        }
        return ids;
    }

    private void updateCustomThreadsTotal() {
        if (customThreadsTotalText == null) {
            return;
        }
        int total = customThreadTotal();
        if (total <= 0) {
            customThreadsTotalText.setText("Total: 0 thread — pilih minimal 1 thread");
            customThreadsTotalText.setTextColor(COLOR_RED);
            return;
        }
        String summary = customSelectionSummary();
        String text = "Total: " + total + " thread";
        if (cpuClusters.size() >= 2 && !summary.isEmpty()) {
            text += " (" + summary + ")";
        }
        customThreadsTotalText.setText(text);
        customThreadsTotalText.setTextColor(COLOR_GREEN);
    }

    private static final int KEY_CLUSTER_ID = 0;
    private static final int KEY_CAPACITY = 1;
    private static final int KEY_FREQUENCY = 2;

    /**
     * Detect the real CPU clusters exposed by this device's kernel instead of
     * guessing them from a frequency heuristic:
     *
     * 1. `/sys/devices/system/cpu/cpuN/topology/cluster_id` (kernel topology)
     * 2. `cpufreq/related_cpus` / `affected_cpus` (exactly the CPUs sharing one
     *    frequency policy = one hardware cluster)
     * 3. `/sys/devices/system/cpu/cpuN/cpu_capacity` (scheduler capacity groups)
     * 4. exact `cpuinfo_max_freq` equality (same clock domain)
     * 5. only if none of the above is readable: a single "CPU" cluster with every
     *    core — the app never invents a Big/Little split.
     *
     * Real clusters are ordered by max frequency (then capacity): fastest =
     * BIG, slowest = LITTLE, anything in between = MID.
     */
    private void detectCpuTopology() {
        cpuClusters.clear();
        List<CoreEntry> cores = new ArrayList<>();
        File[] dirs = new File("/sys/devices/system/cpu").listFiles();
        if (dirs != null) {
            for (File d : dirs) {
                String name = d.getName();
                if (!name.startsWith("cpu") || name.length() <= 3) {
                    continue;
                }
                int id;
                try {
                    id = Integer.parseInt(name.substring(3));
                } catch (NumberFormatException e) {
                    continue;
                }
                String online = readSmallFile(new File(d, "online"));
                if (online != null && "0".equals(online.trim())) {
                    continue;
                }
                long freq = parseLong(readSmallFile(new File(d, "cpufreq/cpuinfo_max_freq")));
                if (freq <= 0) {
                    freq = parseLong(readSmallFile(new File(d, "cpufreq/scaling_max_freq")));
                }
                int capacity = (int) parseLong(readSmallFile(new File(d, "cpu_capacity")));
                String related = readSmallFile(new File(d, "cpufreq/related_cpus"));
                if (related == null || related.isEmpty()) {
                    related = readSmallFile(new File(d, "cpufreq/affected_cpus"));
                }
                String clusterId = readSmallFile(new File(d, "topology/cluster_id"));
                cores.add(new CoreEntry(id, freq, capacity, related, clusterId));
            }
        }

        if (cores.isEmpty()) {
            cpuCoreCount = Math.max(1, Runtime.getRuntime().availableProcessors());
            topologySourceLabel = "Runtime.availableProcessors()";
            CpuCluster only = new CpuCluster(0);
            only.label = "CPU";
            only.color = COLOR_BLUE;
            for (int i = 0; i < cpuCoreCount; i++) {
                only.coreIds.add(i);
            }
            cpuClusters.add(only);
            bigCoreCount = cpuCoreCount;
            return;
        }

        Collections.sort(cores, new Comparator<CoreEntry>() {
            @Override
            public int compare(CoreEntry a, CoreEntry b) {
                return Integer.compare(a.id, b.id);
            }
        });
        cpuCoreCount = cores.size();

        List<CpuCluster> detected = clustersByKey(cores, KEY_CLUSTER_ID);
        topologySourceLabel = "topologi kernel (cluster_id)";
        if (singleClusterContradictsFreq(detected, cores)) {
            detected = null;
        }
        if (detected == null) {
            detected = clustersByRelatedCpus(cores);
            topologySourceLabel = "cpufreq policy kernel (related_cpus)";
            if (singleClusterContradictsFreq(detected, cores)) {
                detected = null;
            }
        }
        if (detected == null) {
            detected = clustersByKey(cores, KEY_CAPACITY);
            topologySourceLabel = "cpu_capacity kernel";
            if (singleClusterContradictsFreq(detected, cores)) {
                detected = null;
            }
        }
        if (detected == null) {
            detected = clustersByKey(cores, KEY_FREQUENCY);
            topologySourceLabel = "frekuensi maksimum kernel";
        }
        if (detected == null) {
            // No trustworthy topology data: keep all cores in one "CPU" cluster.
            // Never invent a Big/Little split from missing info.
            topologySourceLabel = "topologi tidak terbaca (semua core)";
            CpuCluster only = new CpuCluster(0);
            for (CoreEntry c : cores) {
                only.coreIds.add(c.id);
            }
            detected = new ArrayList<>();
            detected.add(only);
        }

        // Order real clusters: highest max frequency first, then capacity.
        Collections.sort(detected, new Comparator<CpuCluster>() {
            @Override
            public int compare(CpuCluster a, CpuCluster b) {
                int c = Long.compare(b.freqKhz, a.freqKhz);
                if (c != 0) {
                    return c;
                }
                c = Integer.compare(b.capacity, a.capacity);
                if (c != 0) {
                    return c;
                }
                int aMin = a.coreIds.isEmpty() ? Integer.MAX_VALUE : a.coreIds.get(0);
                int bMin = b.coreIds.isEmpty() ? Integer.MAX_VALUE : b.coreIds.get(0);
                return Integer.compare(aMin, bMin);
            }
        });
        for (CpuCluster c : detected) {
            Collections.sort(c.coreIds);
        }
        cpuClusters.addAll(detected);

        if (cpuClusters.size() == 1) {
            CpuCluster only = cpuClusters.get(0);
            only.label = "CPU";
            only.color = COLOR_BLUE;
            bigCoreCount = cpuCoreCount;
        } else {
            int n = cpuClusters.size();
            for (int i = 0; i < n; i++) {
                CpuCluster c = cpuClusters.get(i);
                if (i == 0) {
                    c.label = "BIG";
                    c.color = COLOR_YELLOW;
                } else if (i == n - 1) {
                    c.label = "LITTLE";
                    c.color = COLOR_PURPLE;
                } else {
                    c.label = "MID";
                    c.color = COLOR_BLUE;
                }
            }
            bigCoreCount = cpuClusters.get(0).coreIds.size();
        }
    }

    /**
     * A single cluster is only believable when the cores also report the same
     * max frequency. If a source claims "one cluster" while the kernel reports
     * different max frequencies (e.g. a cluster_id file stuck at 0 on some
     * vendor kernels), reject that source and try the next one.
     */
    private static boolean singleClusterContradictsFreq(
            List<CpuCluster> detected, List<CoreEntry> cores) {
        if (detected == null || detected.size() != 1) {
            return false;
        }
        long first = 0;
        for (CoreEntry c : cores) {
            if (c.freqKhz <= 0) {
                continue;
            }
            if (first == 0) {
                first = c.freqKhz;
            } else if (c.freqKhz != first) {
                return true;
            }
        }
        return false;
    }

    /**
     * Group cores by an integer key (topology cluster id, scheduler capacity
     * or exact max frequency). Returns null unless every core has a valid key.
     */
    private static List<CpuCluster> clustersByKey(List<CoreEntry> cores, int keyType) {
        Map<String, CpuCluster> groups = new LinkedHashMap<>();
        for (CoreEntry c : cores) {
            String key;
            if (keyType == KEY_CLUSTER_ID) {
                key = c.clusterId;
            } else if (keyType == KEY_CAPACITY) {
                key = c.capacity > 0 ? String.valueOf(c.capacity) : null;
            } else {
                key = c.freqKhz > 0 ? String.valueOf(c.freqKhz) : null;
            }
            if (key == null || key.trim().isEmpty()) {
                return null;
            }
            key = key.trim();
            CpuCluster cluster = groups.get(key);
            if (cluster == null) {
                cluster = new CpuCluster(0);
                groups.put(key, cluster);
            }
            if (c.freqKhz > cluster.freqKhz) {
                cluster.freqKhz = c.freqKhz;
            }
            if (c.capacity > cluster.capacity) {
                cluster.capacity = c.capacity;
            }
            cluster.coreIds.add(c.id);
        }
        // More than 4 "clusters" means the file is per-core or misparsed, not
        // a real big.LITTLE topology; fall through to the next source.
        if (groups.size() > 4) {
            return null;
        }
        return new ArrayList<>(groups.values());
    }

    /**
     * Build clusters from cpufreq `related_cpus` / `affected_cpus`: the kernel
     * lists exactly the CPUs that share one frequency policy (one cluster).
     * The data is rejected (returns null) if any core lacks it or if the listed
     * membership does not match the discovered cores.
     */
    private static List<CpuCluster> clustersByRelatedCpus(List<CoreEntry> cores) {
        Map<Integer, CoreEntry> byId = new LinkedHashMap<>();
        for (CoreEntry c : cores) {
            byId.put(c.id, c);
        }
        Map<String, CpuCluster> groups = new LinkedHashMap<>();
        for (CoreEntry c : cores) {
            List<Integer> related = parseCpuList(c.relatedCpus, byId);
            if (related.isEmpty()) {
                return null;
            }
            StringBuilder keyBuilder = new StringBuilder();
            for (int i = 0; i < related.size(); i++) {
                if (i > 0) {
                    keyBuilder.append(',');
                }
                keyBuilder.append(related.get(i));
            }
            String key = keyBuilder.toString();
            CpuCluster cluster = groups.get(key);
            if (cluster == null) {
                cluster = new CpuCluster(0);
                groups.put(key, cluster);
            }
            if (c.freqKhz > cluster.freqKhz) {
                cluster.freqKhz = c.freqKhz;
            }
            if (c.capacity > cluster.capacity) {
                cluster.capacity = c.capacity;
            }
            cluster.coreIds.add(c.id);
        }
        // Each policy group must contain exactly the CPUs its related list named.
        for (Map.Entry<String, CpuCluster> e : groups.entrySet()) {
            List<Integer> ids = e.getValue().coreIds;
            Collections.sort(ids);
            StringBuilder actual = new StringBuilder();
            for (int i = 0; i < ids.size(); i++) {
                if (i > 0) {
                    actual.append(',');
                }
                actual.append(ids.get(i));
            }
            if (!e.getKey().contentEquals(actual)) {
                return null;
            }
        }
        if (groups.size() > 4) {
            // Per-core policies rather than real hardware clusters.
            return null;
        }
        return new ArrayList<>(groups.values());
    }

    /** Parse a kernel CPU list such as "0 1 2 3" or "0-3", keeping online cores. */
    private static List<Integer> parseCpuList(String raw, Map<Integer, CoreEntry> online) {
        List<Integer> out = new ArrayList<>();
        if (raw == null) {
            return out;
        }
        String[] parts = raw.trim().split("[\\s,]+");
        for (String part : parts) {
            if (part.isEmpty()) {
                continue;
            }
            int dash = part.indexOf('-');
            try {
                if (dash > 0) {
                    int from = Integer.parseInt(part.substring(0, dash));
                    int to = Integer.parseInt(part.substring(dash + 1));
                    for (int id = from; id <= to && id - from <= 4096; id++) {
                        if (online.containsKey(id) && !out.contains(id)) {
                            out.add(id);
                        }
                    }
                } else {
                    int id = Integer.parseInt(part);
                    if (online.containsKey(id) && !out.contains(id)) {
                        out.add(id);
                    }
                }
            } catch (NumberFormatException ignored) {
                // Skip malformed entries; callers fall back to another source.
            }
        }
        Collections.sort(out);
        return out;
    }

    private void renderCpuTopology() {
        if (cpuSummaryText == null || cpuClustersBox == null) {
            return;
        }
        StringBuilder summary = new StringBuilder("CPU ");
        summary.append(cpuCoreCount).append(" core");
        if (cpuClusters.size() >= 2) {
            summary.append(" • ");
            for (int i = 0; i < cpuClusters.size(); i++) {
                if (i > 0) {
                    summary.append(" + ");
                }
                CpuCluster c = cpuClusters.get(i);
                summary.append(c.coreIds.size()).append(" ").append(prettyClusterName(c.label));
            }
        } else if (cpuClusters.size() == 1 && cpuClusters.get(0).freqKhz > 0) {
            summary.append(" • maks ").append(formatFreq(cpuClusters.get(0).freqKhz));
        }
        cpuSummaryText.setText(summary.toString());
        if (cpuSourceText != null) {
            cpuSourceText.setText("Sumber cluster: " + topologySourceLabel);
        }

        cpuClustersBox.removeAllViews();
        for (CpuCluster c : cpuClusters) {
            LinearLayout row = new LinearLayout(this);
            row.setOrientation(LinearLayout.HORIZONTAL);
            row.setGravity(Gravity.CENTER_VERTICAL);
            row.setPadding(0, dp(5), 0, 0);

            TextView badge = new TextView(this);
            badge.setText(c.label);
            badge.setTextColor(c.color);
            badge.setTextSize(10);
            badge.setTypeface(Typeface.DEFAULT, Typeface.BOLD);
            badge.setGravity(Gravity.CENTER);
            badge.setPadding(dp(7), dp(2), dp(7), dp(2));
            badge.setBackground(makeRoundRect(COLOR_CARD, c.color, 6));
            row.addView(badge);

            StringBuilder detailText = new StringBuilder();
            detailText.append(c.coreIds.size()).append(" core");
            if (c.freqKhz > 0) {
                detailText.append(" • maks ").append(formatFreq(c.freqKhz));
            }
            detailText.append(" • core ").append(formatCoreRange(c.coreIds));

            TextView detail = new TextView(this);
            detail.setText(detailText.toString());
            detail.setTextColor(COLOR_MUTED);
            detail.setTextSize(11);
            detail.setPadding(dp(8), 0, 0, 0);
            row.addView(detail);
            cpuClustersBox.addView(row);
        }
        if (cpuClusters.isEmpty()) {
            TextView tv = new TextView(this);
            tv.setText("Info Big/Little tidak tersedia di perangkat ini.");
            tv.setTextColor(COLOR_MUTED);
            tv.setTextSize(11);
            tv.setPadding(0, dp(4), 0, 0);
            cpuClustersBox.addView(tv);
        }
    }

    private static String prettyClusterName(String label) {
        switch (label) {
            case "BIG":
                return "Big";
            case "MID":
                return "Mid";
            case "LITTLE":
                return "Little";
            default:
                return "CPU";
        }
    }

    private static String formatFreq(long khz) {
        if (khz <= 0) {
            return "-";
        }
        double ghz = khz / 1_000_000.0;
        if (ghz >= 1.0) {
            return String.format(Locale.US, "%.2f GHz", ghz);
        }
        return String.format(Locale.US, "%.0f MHz", khz / 1000.0);
    }

    private static String formatCoreRange(List<Integer> ids) {
        List<Integer> sorted = new ArrayList<>(ids);
        Collections.sort(sorted);
        if (sorted.isEmpty()) {
            return "-";
        }
        boolean contiguous = true;
        for (int i = 1; i < sorted.size(); i++) {
            if (sorted.get(i) != sorted.get(i - 1) + 1) {
                contiguous = false;
                break;
            }
        }
        if (!contiguous) {
            StringBuilder sb = new StringBuilder();
            for (int i = 0; i < sorted.size(); i++) {
                if (i > 0) {
                    sb.append(",");
                }
                sb.append(sorted.get(i));
            }
            return sb.toString();
        }
        if (sorted.size() == 1) {
            return String.valueOf(sorted.get(0));
        }
        return sorted.get(0) + "-" + sorted.get(sorted.size() - 1);
    }

    private static String readSmallFile(File file) {
        if (!file.exists() || !file.canRead()) {
            return null;
        }
        try (FileInputStream in = new FileInputStream(file)) {
            byte[] buf = new byte[64];
            int n = in.read(buf);
            if (n <= 0) {
                return null;
            }
            return new String(buf, 0, n, "US-ASCII").trim();
        } catch (Exception e) {
            return null;
        }
    }

    private static long parseLong(String s) {
        if (s == null) {
            return 0L;
        }
        try {
            return Long.parseLong(s.trim());
        } catch (NumberFormatException e) {
            return 0L;
        }
    }

    private void loadSavedSettings() {
        walletField.setText(prefs.getString("wallet", ""));
        workerField.setText(prefs.getString("worker", "android"));
        passwordField.setText(prefs.getString("password", "c=VRSC"));
        algoField.setText(prefs.getString("algo", "auto"));

        int savedThreads;
        try {
            savedThreads = Integer.parseInt(prefs.getString("threads", "0").trim());
        } catch (NumberFormatException e) {
            savedThreads = 0;
        }
        if (savedThreads < 0) {
            savedThreads = 0;
        }
        if (savedThreads > cpuCoreCount + 1) {
            savedThreads = cpuCoreCount + 1;
        }
        threadsSpinner.setSelection(savedThreads);

        for (CpuCluster c : cpuClusters) {
            int savedCount = prefs.getInt("cluster_" + c.label, c.coreIds.size());
            c.selected = Math.max(0, Math.min(savedCount, c.coreIds.size()));
            if (c.countView != null) {
                c.countView.setText(String.valueOf(c.selected));
            }
        }
        updateCustomThreadsTotal();
        updateCustomThreadsVisibility();

        String savedPool = prefs.getString("pool", VIPOR_SERVER_URLS[0]);
        int idx = -1;
        for (int i = 0; i < VIPOR_SERVER_URLS.length; i++) {
            if (VIPOR_SERVER_URLS[i].equals(savedPool)) {
                idx = i;
                break;
            }
        }
        if (idx >= 0) {
            serverSpinner.setSelection(idx);
            customPoolField.setText("");
        } else {
            serverSpinner.setSelection(VIPOR_SERVER_URLS.length);
            customPoolField.setText(savedPool);
        }
        updateAdvancedVisibility();
    }

    private void updateAdvancedVisibility() {
        if (advancedPanel == null || advancedToggle == null) {
            return;
        }
        advancedPanel.setVisibility(advancedVisible ? View.VISIBLE : View.GONE);
        advancedToggle.setText(advancedVisible
                ? "Pengaturan lanjutan (opsional) ▴"
                : "Pengaturan lanjutan (opsional) ▾");
    }

    // ---------------------------------------------------------------------
    // Local mining status
    // ---------------------------------------------------------------------

    private final Runnable localPoller = new Runnable() {
        @Override
        public void run() {
            pollLocalStatus();
            uiHandler.postDelayed(this, 1000L);
        }
    };

    private void pollLocalStatus() {
        if (!nativeLoaded) {
            headerStatusText.setText("Native library belum termuat");
            headerStatusText.setTextColor(COLOR_RED);
            localPhaseText.setText("Native library verus_miner belum termuat");
            localPhaseText.setTextColor(COLOR_RED);
            return;
        }
        try {
            boolean running = MinerNative.isRunning();
            String raw = MinerNative.getStatus();
            JSONObject o = new JSONObject(raw == null ? "{}" : raw);

            double hps = o.optDouble("hashrate", 0.0);
            double avg = o.optDouble("hashrateAvg", 0.0);
            String phase = o.optString("phase", "idle");
            String worker = o.optString("worker", "");
            String algo = o.optString("algo", "");
            String pool = o.optString("pool", "");
            String lastError = o.optString("lastError", "");
            String lastRejection = o.optString("lastRejection", "");
            int threads = o.optInt("threads", 0);

            localHashrateText.setText(formatHashrate(hps));
            localHashrateSubText.setText("Rata-rata " + formatHashrate(avg)
                    + " • " + threads + " dari " + cpuCoreCount + " thread");
            String phaseText = phaseLabel(phase);
            if (!worker.isEmpty()) {
                phaseText += " • " + worker;
            }
            localPhaseText.setText(phaseText);
            localPhaseText.setTextColor(phaseColor(phase));

            if (!lastError.isEmpty()) {
                localErrorText.setText("Error: " + lastError);
                localErrorText.setVisibility(View.VISIBLE);
            } else if (!lastRejection.isEmpty()) {
                localErrorText.setText("Share terakhir ditolak: " + lastRejection);
                localErrorText.setVisibility(View.VISIBLE);
            } else {
                localErrorText.setVisibility(View.GONE);
            }

            statAccepted.setText(String.valueOf(o.optLong("accepted", 0)));
            statRejected.setText(String.valueOf(o.optLong("rejected", 0)));
            statFound.setText(String.valueOf(o.optLong("found", 0)));
            if (threads > 0) {
                String clusterNote = "";
                if (!activeThreadSummary.isEmpty()) {
                    clusterNote = " (" + activeThreadSummary + ")";
                } else if (cpuClusters.size() >= 2) {
                    clusterNote = threads <= bigCoreCount ? " (core Big)" : " (Big + Little)";
                }
                statThreads.setText(threads + " dari " + cpuCoreCount + " core" + clusterNote);
            } else {
                statThreads.setText("-");
            }
            statUptime.setText(formatUptime(o.optDouble("uptimeSecs", 0.0)));
            statHashes.setText(String.valueOf(o.optLong("hashes", 0)));

            String jobId = o.optString("jobId", "");
            if (jobId.isEmpty()) {
                statJob.setText("-");
            } else if (o.isNull("solutionVersion")) {
                statJob.setText(jobId);
            } else {
                statJob.setText(jobId + " (solution v" + o.optInt("solutionVersion", 0) + ")");
            }
            statAlgo.setText(algo.isEmpty() ? "-" : algo);

            String target = o.optString("target", "");
            statTarget.setText(target.isEmpty() ? "-" : shortHex(target));

            if (pool.isEmpty() && worker.isEmpty()) {
                statPool.setText("-");
            } else {
                statPool.setText((pool.isEmpty() ? "-" : pool) + "\n" + (worker.isEmpty() ? "-" : worker));
            }

            headerStatusText.setText(phaseLabel(phase) + " • " + formatHashrate(hps));
            headerStatusText.setTextColor(phaseColor(phase));

            if (running) {
                startButton.setEnabled(true);
                startButton.setText("Berhenti Mining");
                startButton.setTextColor(0xFFFFFFFF);
                setButtonColor(startButton, COLOR_RED);
            } else {
                startButton.setEnabled(true);
                startButton.setText("Mulai Mining");
                startButton.setTextColor(0xFFFFFFFF);
                setButtonColor(startButton, COLOR_PRIMARY);
            }
        } catch (Throwable t) {
            headerStatusText.setText("Gagal membaca status native");
            headerStatusText.setTextColor(COLOR_RED);
        }
    }

    private void stopMining() {
        try {
            boolean requested = MinerNative.stop();
            if (requested) {
                Toast.makeText(this, "Menghentikan mining...", Toast.LENGTH_SHORT).show();
            }
        } catch (Throwable t) {
            Toast.makeText(this, "Gagal menghentikan mining: " + t.getMessage(), Toast.LENGTH_LONG).show();
        } finally {
            releaseWakeLock();
            startButton.setEnabled(true);
            startButton.setText("Mulai Mining");
            startButton.setTextColor(0xFFFFFFFF);
            setButtonColor(startButton, COLOR_PRIMARY);
            uiHandler.postDelayed(this::pollLocalStatus, 250L);
        }
    }

    private void startMining() {
        if (!nativeLoaded) {
            Toast.makeText(this, "Native library verus_miner tidak termuat", Toast.LENGTH_LONG).show();
            return;
        }
        String wallet = walletField.getText().toString().trim();
        String worker = workerField.getText().toString().trim();
        String pool = selectedPool();
        String password = passwordField.getText().toString().trim();
        String algo = algoField.getText().toString().trim();
        if (password.isEmpty()) {
            password = "c=VRSC";
        }
        if (algo.isEmpty()) {
            algo = "auto";
        }

        if (wallet.isEmpty()) {
            Toast.makeText(this, "Alamat wallet Verus wajib diisi", Toast.LENGTH_SHORT).show();
            walletField.requestFocus();
            return;
        }
        if (containsWhitespace(wallet)) {
            Toast.makeText(this, "Alamat wallet tidak boleh mengandung spasi", Toast.LENGTH_SHORT).show();
            walletField.requestFocus();
            return;
        }
        if (worker.isEmpty()) {
            Toast.makeText(this, "Nama worker wajib diisi", Toast.LENGTH_SHORT).show();
            workerField.requestFocus();
            return;
        }
        if (containsWhitespace(worker)) {
            Toast.makeText(this, "Nama worker tidak boleh mengandung spasi", Toast.LENGTH_SHORT).show();
            workerField.requestFocus();
            return;
        }
        if (pool.isEmpty()) {
            Toast.makeText(this, "Server mining tidak boleh kosong", Toast.LENGTH_SHORT).show();
            return;
        }

        // Spinner: 0 = automatic (all cores), 1..N = exact thread count,
        // N+1 = custom Big/Little selection.
        int threadSelection = threadsSpinner.getSelectedItemPosition();
        int threads;
        String cpuList = "";
        String customSummary = "";
        if (threadSelection == cpuCoreCount + 1) {
            List<Integer> cpuIds = selectedCustomCpuIds();
            if (cpuIds.isEmpty()) {
                Toast.makeText(this, "Pilih minimal 1 thread untuk mode Kustom", Toast.LENGTH_SHORT).show();
                return;
            }
            StringBuilder csv = new StringBuilder();
            for (int i = 0; i < cpuIds.size(); i++) {
                if (i > 0) {
                    csv.append(',');
                }
                csv.append(cpuIds.get(i));
            }
            cpuList = csv.toString();
            threads = cpuIds.size();
            if (cpuClusters.size() >= 2) {
                customSummary = customSelectionSummary();
            }
        } else {
            threads = threadSelection;
            if (threads < 0) {
                threads = 0;
            }
            if (threads > cpuCoreCount) {
                threads = cpuCoreCount;
            }
        }

        SharedPreferences.Editor editor = prefs.edit()
                .putString("wallet", wallet)
                .putString("worker", worker)
                .putString("pool", pool)
                .putString("password", password)
                .putString("threads", String.valueOf(threadSelection))
                .putString("algo", algo);
        for (CpuCluster c : cpuClusters) {
            editor.putInt("cluster_" + c.label, c.selected);
        }
        editor.apply();

        try {
            int rc = MinerNative.start(pool, wallet, worker, password, threads, algo, cpuList);
            switch (rc) {
                case 0:
                    activeThreadSummary = customSummary;
                    Toast.makeText(this, "Mining dimulai...", Toast.LENGTH_SHORT).show();
                    acquireWakeLock();
                    uiHandler.postDelayed(this::pollLocalStatus, 250L);
                    break;
                case -2:
                    Toast.makeText(this, "Mining sudah berjalan", Toast.LENGTH_SHORT).show();
                    acquireWakeLock();
                    break;
                case -1:
                    Toast.makeText(this, "Argumen tidak valid (cek wallet / server)", Toast.LENGTH_LONG).show();
                    break;
                default:
                    Toast.makeText(this, "Gagal memulai mining (kode " + rc + ")", Toast.LENGTH_LONG).show();
                    break;
            }
        } catch (Throwable t) {
            Toast.makeText(this, "Error native: " + t.getMessage(), Toast.LENGTH_LONG).show();
        }
    }

    private String selectedPool() {
        int pos = serverSpinner.getSelectedItemPosition();
        if (pos >= 0 && pos < VIPOR_SERVER_URLS.length) {
            return VIPOR_SERVER_URLS[pos];
        }
        return customPoolField.getText().toString().trim();
    }

    private void releaseWakeLock() {
        if (wakeLock != null && wakeLock.isHeld()) {
            wakeLock.release();
        }
    }

    private void acquireWakeLock() {
        if (wakeLock != null && wakeLock.isHeld()) {
            return;
        }
        PowerManager pm = (PowerManager) getSystemService(Context.POWER_SERVICE);
        if (pm == null) {
            return;
        }
        wakeLock = pm.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "VerusMiner:mining");
        wakeLock.setReferenceCounted(false);
        wakeLock.acquire(24L * 60L * 60L * 1000L);
    }

    // ---------------------------------------------------------------------
    // VIPoR status tab
    // ---------------------------------------------------------------------

    private final Runnable viporAutoRefresh = new Runnable() {
        @Override
        public void run() {
            if (currentTab == 1 && !viporLoading) {
                fetchViporStatus();
            }
            uiHandler.postDelayed(this, 60000L);
        }
    };

    private void fetchViporStatus() {
        if (viporLoading) {
            return;
        }
        final String wallet = ViporApi.normalizeWallet(walletField.getText().toString());
        final String worker = workerField.getText().toString().trim();
        if (wallet.isEmpty()) {
            showViporError("Isi alamat wallet di tab Miner terlebih dahulu.");
            viporUpdatedText.setText("Belum dimuat");
            return;
        }

        viporLoading = true;
        viporRefreshButton.setEnabled(false);
        viporErrorText.setVisibility(View.GONE);
        viporUpdatedText.setText("Memuat data dari VIPoR...");

        executor.execute(() -> {
            JSONObject account = null;
            JSONObject pool = null;
            String accountError = null;
            String poolError = null;
            try {
                account = ViporApi.fetchAccount(wallet);
            } catch (Exception e) {
                accountError = friendlyError(e);
            }
            try {
                pool = ViporApi.fetchPool();
            } catch (Exception e) {
                poolError = friendlyError(e);
            }

            final JSONObject fAccount = account;
            final JSONObject fPool = pool;
            final String fAccountError = accountError;
            final String fPoolError = poolError;

            runOnUiThread(() -> {
                viporLoading = false;
                if (isFinishing()) {
                    return;
                }
                viporRefreshButton.setEnabled(true);

                boolean accountOk = false;
                boolean noData = false;
                if (fAccount != null) {
                    accountOk = true;
                    noData = looksUnregistered(fAccount);
                    renderViporAccount(fAccount, worker);
                    if (noData) {
                        showViporError("Belum ada data mining untuk wallet ini di VIPoR. "
                                + "Pastikan alamat benar dan sudah pernah mengirim share (bisa perlu beberapa menit).");
                    } else {
                        viporErrorText.setVisibility(View.GONE);
                    }
                } else {
                    showViporError("Gagal memuat data VIPoR: "
                            + (fAccountError != null ? fAccountError : "tidak diketahui"));
                    viporUpdatedText.setText("Gagal memuat data akun");
                    clearViporAccount();
                }

                if (fPool != null) {
                    renderViporPool(fPool);
                } else {
                    clearViporPool(fPoolError);
                }

                if (accountOk) {
                    lastViporFetchMs = System.currentTimeMillis();
                    String time = new java.text.SimpleDateFormat("HH:mm:ss", Locale.getDefault())
                            .format(new java.util.Date());
                    if (noData) {
                        viporUpdatedText.setText("Wallet belum memiliki data • diperbarui " + time);
                    } else {
                        viporUpdatedText.setText("Diperbarui " + time + " • otomatis tiap 60 detik");
                    }
                }
            });
        });
    }

    private boolean looksUnregistered(JSONObject account) {
        return account.optJSONObject("miner") == null
                && account.optJSONObject("performance") == null
                && account.optDouble("totalPaid", 0.0) == 0.0
                && account.optDouble("pendingBalance", 0.0) == 0.0;
    }

    private void renderViporAccount(JSONObject account, String workerName) {
        viporPendingBalance.setText(formatVrsc(account.optDouble("pendingBalance", 0.0)) + " VRSC");
        viporEstimatedBalance.setText(formatVrsc(account.optDouble("estimatedBalance", 0.0)) + " VRSC");
        viporTodayPaid.setText(formatVrsc(account.optDouble("todayPaid", 0.0)) + " VRSC");
        viporTotalPaid.setText(formatVrsc(account.optDouble("totalPaid", 0.0)) + " VRSC");
        viporPendingShares.setText(String.valueOf(account.optLong("pendingShares", 0)));
        viporLastPayment.setText(formatTimestamp(account.optString("lastPayment", "")));

        List<WorkerInfo> list = new ArrayList<>();
        WorkerInfo selected = null;
        double totalHps = 0.0;

        JSONObject performance = account.optJSONObject("performance");
        JSONObject workers = performance != null ? performance.optJSONObject("workers") : null;
        if (workers != null) {
            Iterator<String> keys = workers.keys();
            while (keys.hasNext()) {
                String name = keys.next();
                JSONObject w = workers.optJSONObject(name);
                if (w == null) {
                    continue;
                }
                WorkerInfo info = new WorkerInfo(
                        name,
                        w.optDouble("hashrate", 0.0),
                        w.optDouble("sharesPerSecond", 0.0),
                        w.optString("source", ""));
                list.add(info);
                totalHps += info.hashrate;
                if (name.equalsIgnoreCase(workerName)) {
                    selected = info;
                }
            }
        }

        Collections.sort(list, new Comparator<WorkerInfo>() {
            @Override
            public int compare(WorkerInfo a, WorkerInfo b) {
                return Double.compare(b.hashrate, a.hashrate);
            }
        });

        viporWorkerName.setText(workerName.isEmpty() ? "-" : workerName);
        if (selected != null) {
            viporWorkerHashrate.setText(formatHashrate(selected.hashrate));
            viporWorkerShares.setText(String.format(Locale.US, "%.3f sh/s", selected.sps));
            viporWorkerSource.setText(selected.source.isEmpty() ? "-" : selected.source);
            viporWorkerHashrate.setTextColor(COLOR_GREEN);
        } else {
            viporWorkerHashrate.setText("Belum ada data");
            viporWorkerHashrate.setTextColor(COLOR_YELLOW);
            viporWorkerShares.setText("-");
            viporWorkerSource.setText("-");
        }
        viporTotalWorkers.setText(list.size() + " worker");
        viporTotalWorkersHashrate.setText(formatHashrate(totalHps));

        renderWorkerList(list, workerName);
    }

    private void clearViporAccount() {
        viporPendingBalance.setText("-");
        viporEstimatedBalance.setText("-");
        viporTodayPaid.setText("-");
        viporTotalPaid.setText("-");
        viporPendingShares.setText("-");
        viporLastPayment.setText("-");
        viporWorkerName.setText("-");
        viporWorkerHashrate.setText("-");
        viporWorkerHashrate.setTextColor(COLOR_MUTED);
        viporWorkerShares.setText("-");
        viporWorkerSource.setText("-");
        viporTotalWorkers.setText("-");
        viporTotalWorkersHashrate.setText("-");
        viporWorkersList.removeAllViews();
    }

    private void renderWorkerList(List<WorkerInfo> list, String selectedName) {
        viporWorkersList.removeAllViews();
        if (list.isEmpty()) {
            TextView empty = new TextView(this);
            empty.setText("Belum ada worker yang terdaftar di wallet ini.");
            empty.setTextColor(COLOR_MUTED);
            empty.setTextSize(12);
            empty.setPadding(0, dp(4), 0, dp(4));
            viporWorkersList.addView(empty);
            return;
        }

        int max = Math.min(list.size(), 40);
        for (int i = 0; i < max; i++) {
            WorkerInfo w = list.get(i);
            boolean isMe = w.name.equalsIgnoreCase(selectedName);
            TextView row = new TextView(this);
            row.setTypeface(Typeface.MONOSPACE);
            row.setTextSize(11);
            row.setTextColor(isMe ? COLOR_GREEN : COLOR_TEXT);
            row.setPadding(dp(8), dp(6), dp(8), dp(6));
            row.setBackground(makeRoundRect(
                    isMe ? COLOR_CARD_ALT : Color.TRANSPARENT,
                    isMe ? COLOR_GREEN : Color.TRANSPARENT,
                    6));
            String region = w.source.isEmpty() ? "-" : w.source;
            row.setText(String.format(Locale.US, "%s%s\n%s  •  %.3f sh/s  •  %s",
                    isMe ? "▶ " : "  ",
                    w.name,
                    formatHashrate(w.hashrate),
                    w.sps,
                    region));
            LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
            lp.setMargins(0, dp(2), 0, dp(2));
            viporWorkersList.addView(row, lp);
        }
        if (list.size() > max) {
            TextView more = new TextView(this);
            more.setText("+" + (list.size() - max) + " worker lain");
            more.setTextColor(COLOR_MUTED);
            more.setTextSize(11);
            more.setPadding(0, dp(4), 0, 0);
            viporWorkersList.addView(more);
        }
    }

    private void renderViporPool(JSONObject root) {
        JSONObject pool = root.optJSONObject("pool");
        if (pool == null) {
            clearViporPool("format respons pool tidak dikenal");
            return;
        }
        JSONObject poolStats = pool.optJSONObject("poolStats");
        JSONObject networkStats = pool.optJSONObject("networkStats");
        JSONObject payment = pool.optJSONObject("paymentProcessing");

        if (poolStats != null) {
            viporPoolHashrate.setText(formatHashrate(poolStats.optDouble("poolHashrate", 0.0)));
            viporPoolMiners.setText(String.valueOf(poolStats.optLong("connectedMiners", 0)));
            viporPoolSps.setText(String.format(Locale.US, "%.0f sh/s",
                    poolStats.optDouble("sharesPerSecond", 0.0)));
        }
        if (networkStats != null) {
            viporPoolHeight.setText(String.valueOf(networkStats.optLong("blockHeight", 0)));
            viporNetworkHashrate.setText(formatHashrate(networkStats.optDouble("networkHashrate", 0.0)));
        }
        viporPoolFee.setText(String.format(Locale.US, "%.2f%%", pool.optDouble("poolFeePercent", 0.0)));
        if (payment != null) {
            viporPoolMinPayout.setText(formatVrsc(payment.optDouble("minimumPayment", 0.0))
                    + " VRSC (" + payment.optString("payoutScheme", "-") + ")");
        }
        viporPoolLastBlock.setText(formatTimestamp(pool.optString("lastPoolBlockTime", "")));
    }

    private void clearViporPool(String error) {
        viporPoolHashrate.setText("-");
        viporPoolMiners.setText("-");
        viporPoolSps.setText("-");
        viporPoolHeight.setText("-");
        viporNetworkHashrate.setText("-");
        viporPoolFee.setText("-");
        viporPoolMinPayout.setText("-");
        viporPoolLastBlock.setText("-");
        if (error != null && !error.isEmpty()) {
            viporPoolLastBlock.setText("- (" + error + ")");
        }
    }

    private void showViporError(String message) {
        viporErrorText.setText(message);
        viporErrorText.setVisibility(View.VISIBLE);
    }

    private static String friendlyError(Exception e) {
        String msg = e.getMessage();
        if (msg == null || msg.isEmpty()) {
            return e.getClass().getSimpleName();
        }
        if (msg.contains("Unable to resolve host") || msg.contains("UnknownHostException")) {
            return "tidak ada koneksi internet";
        }
        if (msg.contains("timed out") || msg.contains("timeout")) {
            return "koneksi ke VIPoR timeout";
        }
        return msg;
    }

    private static final class WorkerInfo {
        final String name;
        final double hashrate;
        final double sps;
        final String source;

        WorkerInfo(String name, double hashrate, double sps, String source) {
            this.name = name;
            this.hashrate = hashrate;
            this.sps = sps;
            this.source = source;
        }
    }

    private static final class CoreEntry {
        final int id;
        final long freqKhz;
        final int capacity;
        final String relatedCpus;
        final String clusterId;

        CoreEntry(int id, long freqKhz, int capacity, String relatedCpus, String clusterId) {
            this.id = id;
            this.freqKhz = freqKhz;
            this.capacity = capacity;
            this.relatedCpus = relatedCpus;
            this.clusterId = clusterId;
        }
    }

    private static final class CpuCluster {
        long freqKhz;
        int capacity;
        final List<Integer> coreIds = new ArrayList<>();
        String label = "CPU";
        int color = COLOR_BLUE;
        int selected = 0;
        TextView countView;

        CpuCluster(long freqKhz) {
            this.freqKhz = freqKhz;
        }
    }

    // ---------------------------------------------------------------------
    // Formatting helpers
    // ---------------------------------------------------------------------

    private String safeVersion() {
        if (!nativeLoaded) {
            return "(native belum termuat)";
        }
        try {
            String v = MinerNative.version();
            return v == null ? "?" : v;
        } catch (Throwable t) {
            return "?";
        }
    }

    private static String formatHashrate(double hps) {
        if (Double.isNaN(hps) || Double.isInfinite(hps) || hps < 0) {
            hps = 0.0;
        }
        if (hps >= 1e9) {
            return String.format(Locale.US, "%.2f GH/s", hps / 1e9);
        }
        if (hps >= 1e6) {
            return String.format(Locale.US, "%.2f MH/s", hps / 1e6);
        }
        if (hps >= 1e3) {
            return String.format(Locale.US, "%.2f kH/s", hps / 1e3);
        }
        return String.format(Locale.US, "%.1f H/s", hps);
    }

    private static String formatVrsc(double v) {
        if (Double.isNaN(v) || Double.isInfinite(v) || v < 0) {
            v = 0.0;
        }
        return String.format(Locale.US, "%.8f", v);
    }

    private static String formatTimestamp(String iso) {
        if (iso == null) {
            return "-";
        }
        String s = iso.trim();
        if (s.isEmpty() || s.equals("null") || s.startsWith("0001-01-01")) {
            return "-";
        }
        if (s.length() >= 19) {
            return s.substring(0, 19).replace('T', ' ') + " UTC";
        }
        return s;
    }

    private static String formatUptime(double seconds) {
        if (Double.isNaN(seconds) || seconds < 0) {
            seconds = 0;
        }
        long total = (long) seconds;
        long h = total / 3600;
        long m = (total % 3600) / 60;
        long s = total % 60;
        return String.format(Locale.US, "%02d:%02d:%02d", h, m, s);
    }

    private static String phaseLabel(String phase) {
        switch (phase) {
            case "starting":
                return "Menyiapkan";
            case "connecting":
                return "Menghubungkan";
            case "connected":
                return "Terhubung";
            case "authorized":
                return "Terautentikasi";
            case "mining":
                return "Mining";
            case "disconnected":
                return "Terputus, mencoba ulang";
            case "stopped":
                return "Berhenti";
            case "idle":
            default:
                return "Siap";
        }
    }

    private static int phaseColor(String phase) {
        switch (phase) {
            case "mining":
                return COLOR_GREEN;
            case "connecting":
            case "connected":
            case "authorized":
                return COLOR_YELLOW;
            case "disconnected":
            case "stopped":
                return COLOR_RED;
            default:
                return COLOR_MUTED;
        }
    }

    private static String shortHex(String hex) {
        if (hex.length() <= 26) {
            return hex;
        }
        return hex.substring(0, 12) + "…" + hex.substring(hex.length() - 10);
    }

    private static boolean containsWhitespace(String s) {
        for (int i = 0; i < s.length(); i++) {
            if (Character.isWhitespace(s.charAt(i))) {
                return true;
            }
        }
        return false;
    }

    // ---------------------------------------------------------------------
    // View helpers
    // ---------------------------------------------------------------------

    private LinearLayout makeCard(LinearLayout parent) {
        LinearLayout card = new LinearLayout(this);
        card.setOrientation(LinearLayout.VERTICAL);
        card.setPadding(dp(14), dp(14), dp(14), dp(14));
        card.setBackground(makeRoundRect(COLOR_CARD, COLOR_STROKE, 14));
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        lp.setMargins(0, 0, 0, dp(12));
        parent.addView(card, lp);
        return card;
    }

    private void addCardHeading(LinearLayout card, String text) {
        TextView tv = new TextView(this);
        tv.setText(text);
        tv.setTextColor(COLOR_TEXT);
        tv.setTextSize(16);
        tv.setTypeface(Typeface.DEFAULT, Typeface.BOLD);
        tv.setPadding(0, 0, 0, dp(8));
        card.addView(tv);
    }

    private void addFieldLabel(LinearLayout parent, String text) {
        TextView tv = new TextView(this);
        tv.setText(text);
        tv.setTextColor(COLOR_MUTED);
        tv.setTextSize(12);
        tv.setPadding(0, dp(8), 0, dp(2));
        parent.addView(tv);
    }

    private EditText makeEdit(String hint, int inputType) {
        EditText field = new EditText(this);
        field.setHint(hint);
        field.setHintTextColor(COLOR_HINT);
        field.setTextColor(COLOR_TEXT);
        field.setTextSize(15);
        field.setSingleLine(true);
        field.setInputType(inputType);
        field.setBackgroundTintList(ColorStateList.valueOf(COLOR_ACCENT));
        field.setPadding(dp(4), dp(8), dp(4), dp(8));
        return field;
    }

    private LinearLayout.LayoutParams inputParams() {
        return new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
    }

    private void setButtonColor(Button button, int color) {
        button.setBackgroundTintList(ColorStateList.valueOf(color));
        button.setBackgroundColor(color);
    }

    private Button makeButton(String text, int background) {
        Button button = new Button(this);
        button.setText(text);
        button.setAllCaps(false);
        button.setTextColor(Color.WHITE);
        button.setTextSize(15);
        button.setTypeface(Typeface.DEFAULT, Typeface.BOLD);
        button.setBackgroundTintList(ColorStateList.valueOf(background));
        button.setPadding(dp(14), dp(12), dp(14), dp(12));
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        lp.setMargins(0, dp(10), 0, 0);
        button.setLayoutParams(lp);
        return button;
    }

    private TextView addValueRow(LinearLayout parent, String label, String initial) {
        LinearLayout row = new LinearLayout(this);
        row.setOrientation(LinearLayout.HORIZONTAL);
        row.setGravity(Gravity.CENTER_VERTICAL);
        row.setPadding(0, dp(4), 0, dp(4));

        TextView labelView = new TextView(this);
        labelView.setText(label);
        labelView.setTextColor(COLOR_MUTED);
        labelView.setTextSize(12);
        row.addView(labelView, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));

        TextView valueView = new TextView(this);
        valueView.setText(initial);
        valueView.setTextColor(COLOR_TEXT);
        valueView.setTextSize(13);
        valueView.setGravity(Gravity.END);
        valueView.setPadding(dp(8), 0, 0, 0);
        row.addView(valueView, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1.35f));

        parent.addView(row, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT));
        return valueView;
    }

    private GradientDrawable makeRoundRect(int fill, int stroke, int radiusDp) {
        GradientDrawable d = new GradientDrawable();
        d.setShape(GradientDrawable.RECTANGLE);
        d.setColor(fill);
        d.setCornerRadius(dp(radiusDp));
        if (stroke != Color.TRANSPARENT) {
            d.setStroke(Math.max(1, dp(1)), stroke);
        }
        return d;
    }

    private int dp(int value) {
        return (int) (value * getResources().getDisplayMetrics().density + 0.5f);
    }
}
