//! Windows desktop UI support for the Vipor Verus Miner.

use eframe::egui;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;

use crate::config::Config;
use crate::miner::{Miner, Stats};

const POOLS: [(&str, &str); 10] = [
    ("VIPoR Singapura", "stratum+tcp://sg.vipor.net:5040"),
    ("VIPoR Korea", "stratum+tcp://ap.vipor.net:5040"),
    ("VIPoR Hong Kong", "stratum+tcp://cn.vipor.net:5040"),
    ("VIPoR Jerman", "stratum+tcp://de.vipor.net:5040"),
    ("VIPoR Polandia", "stratum+tcp://pl.vipor.net:5040"),
    ("VIPoR Prancis", "stratum+tcp://fr.vipor.net:5040"),
    ("VIPoR AS Timur", "stratum+tcp://usse.vipor.net:5040"),
    ("VIPoR AS Barat", "stratum+tcp://usw.vipor.net:5040"),
    ("VIPoR AS Chicago", "stratum+tcp://us.vipor.net:5040"),
    ("VIPoR Kanada", "stratum+tcp://ca.vipor.net:5040"),
];

struct MinerRuntime {
    running: Arc<AtomicBool>,
    stats: Arc<Stats>,
}

pub struct ViporMinerApp {
    wallet: String,
    worker: String,
    password: String,
    pool_index: usize,
    custom_pool: String,
    threads: usize,
    thread_auto: bool,
    algo_index: usize,
    tab: usize,
    runtime: Option<MinerRuntime>,
    last_error: String,
}

impl Default for ViporMinerApp {
    fn default() -> Self {
        let logical = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            .max(1);
        Self {
            wallet: String::new(),
            worker: "PC".to_string(),
            password: "c=VRSC".to_string(),
            pool_index: 0,
            custom_pool: "stratum+tcp://sg.vipor.net:5040".to_string(),
            threads: logical,
            thread_auto: true,
            algo_index: 0,
            tab: 0,
            runtime: None,
            last_error: String::new(),
        }
    }
}

impl ViporMinerApp {
    fn pool_url(&self) -> String {
        if self.pool_index == POOLS.len() {
            self.custom_pool.trim().to_string()
        } else {
            POOLS[self.pool_index].1.to_string()
        }
    }

    fn algo_name(&self) -> &'static str {
        match self.algo_index {
            1 => "v22",
            2 => "v23",
            _ => "auto",
        }
    }

    fn start(&mut self) {
        if self.runtime.as_ref().is_some_and(|r| r.running.load(Ordering::Relaxed)) {
            return;
        }
        self.last_error.clear();
        if self.wallet.trim().is_empty() {
            self.last_error = "Wallet address belum diisi".to_string();
            return;
        }

        let config = Config {
            pool: self.pool_url(),
            wallet: self.wallet.trim().to_string(),
            worker: if self.worker.trim().is_empty() { "windows".to_string() } else { self.worker.trim().to_string() },
            password: self.password.clone(),
            difficulty: 0.05,
            algo: self.algo_name().to_string(),
            threads: Some(if self.thread_auto { std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).max(1) } else { self.threads.max(1) }),
            pin_cpus: None,
            log_level: "info".to_string(),
        };

        let running = Arc::new(AtomicBool::new(true));
        let stats = Arc::new(Stats::new());
        let rt_running = running.clone();
        let rt_stats = stats.clone();
        let rt_wallet = config.wallet.clone();

        let handle = thread::Builder::new()
            .name("verus-miner-desktop".to_string())
            .spawn(move || {
                let rt = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
                    Ok(rt) => rt,
                    Err(e) => {
                        rt_stats.set_stopped(Some(&format!("runtime error: {e}")));
                        rt_running.store(false, Ordering::Relaxed);
                        return;
                    }
                };
                let miner = Miner::with_stats(config, rt_stats.clone());
                let result = rt.block_on(miner.run());
                match result {
                    Ok(()) => rt_stats.set_stopped(None),
                    Err(e) => rt_stats.set_stopped(Some(&e)),
                }
                rt_running.store(false, Ordering::Relaxed);
                log::info!("Desktop miner stopped for wallet {rt_wallet}");
            });

        match handle {
            Ok(_) => self.runtime = Some(MinerRuntime { running, stats }),
            Err(e) => self.last_error = format!("Gagal membuat thread miner: {e}"),
        }
    }

    fn stop(&mut self) {
        if let Some(runtime) = &self.runtime {
            runtime.running.store(false, Ordering::Relaxed);
            runtime.stats.set_stopped(Some("Stopped by user"));
        }
        self.runtime = None;
    }
}

impl eframe::App for ViporMinerApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let available = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            .max(1);

        egui::TopBottomPanel::top("title").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.heading("Vipor Verus Miner");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label("Windows Desktop");
                });
            });
        });

        egui::TopBottomPanel::bottom("tabs").show(ctx, |ui| {
            ui.horizontal(|ui| {
                if ui.selectable_label(self.tab == 0, "Miner").clicked() { self.tab = 0; }
                if ui.selectable_label(self.tab == 1, "Status VIPoR").clicked() { self.tab = 1; }
            });
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                if self.tab == 0 {
                    ui.heading("Konfigurasi Mining");
                    ui.add_space(8.0);

                    egui::Grid::new("settings_grid")
                        .num_columns(2)
                        .spacing([12.0, 8.0])
                        .show(ui, |ui| {
                            ui.label("Wallet:");
                            ui.add(egui::TextEdit::singleline(&mut self.wallet).desired_width(520.0));
                            ui.end_row();

                            ui.label("Worker:");
                            ui.add(egui::TextEdit::singleline(&mut self.worker).desired_width(240.0));
                            ui.end_row();

                            ui.label("Password:");
                            ui.add(egui::TextEdit::singleline(&mut self.password).desired_width(240.0));
                            ui.end_row();

                            ui.label("Server:");
                            egui::ComboBox::from_id_salt("desktop_pool")
                                .width(520.0)
                                .selected_text(if self.pool_index < POOLS.len() { POOLS[self.pool_index].0 } else { "Lainnya (manual)" })
                                .show_ui(ui, |ui| {
                                    for (i, (label, _)) in POOLS.iter().enumerate() {
                                        ui.selectable_value(&mut self.pool_index, i, *label);
                                    }
                                    ui.selectable_value(&mut self.pool_index, POOLS.len(), "Lainnya (manual)");
                                });
                            ui.end_row();

                            if self.pool_index == POOLS.len() {
                                ui.label("Pool URL:");
                                ui.add(egui::TextEdit::singleline(&mut self.custom_pool).desired_width(520.0));
                                ui.end_row();
                            }

                            ui.label("Algoritma:");
                            egui::ComboBox::from_id_salt("desktop_algo")
                                .width(240.0)
                                .selected_text(["Auto", "VerusHash 2.2", "VerusHash 2.3"][self.algo_index])
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(&mut self.algo_index, 0, "Auto");
                                    ui.selectable_value(&mut self.algo_index, 1, "VerusHash 2.2");
                                    ui.selectable_value(&mut self.algo_index, 2, "VerusHash 2.3");
                                });
                            ui.end_row();

                            ui.label("Jumlah thread:");
                            ui.horizontal(|ui| {
                                ui.checkbox(&mut self.thread_auto, "Otomatis (semua logical CPU)");
                                ui.add_enabled(!self.thread_auto, egui::Slider::new(&mut self.threads, 1..=available).text("thread"));
                            });
                            ui.end_row();
                        });

                    ui.add_space(12.0);
                    let running = self.runtime.as_ref().is_some_and(|r| r.running.load(Ordering::Relaxed));
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(!running, egui::Button::new("Mulai Mining").min_size(egui::vec2(150.0, 38.0)))
                            .clicked()
                        {
                            self.start();
                        }
                        if ui
                            .add_enabled(running, egui::Button::new("Berhenti").min_size(egui::vec2(150.0, 38.0)))
                            .clicked()
                        {
                            self.stop();
                        }
                    });

                    if !self.last_error.is_empty() {
                        ui.colored_label(egui::Color32::from_rgb(255, 110, 110), &self.last_error);
                    }

                    ui.separator();
                    ui.heading("Status Lokal");
                    if let Some(runtime) = &self.runtime {
                        let json = runtime.stats.to_json(runtime.running.load(Ordering::Relaxed));
                        let v: serde_json::Value = serde_json::from_str(&json).unwrap_or_default();
                        let hps = v["hashrate"].as_f64().unwrap_or(0.0);
                        let avg = v["hashrateAvg"].as_f64().unwrap_or(0.0);
                        egui::Grid::new("status_grid")
                            .num_columns(4)
                            .spacing([24.0, 8.0])
                            .show(ui, |ui| {
                                ui.label("Hashrate:"); ui.label(format!("{:.2} kH/s", hps / 1000.0));
                                ui.label("Rata-rata:"); ui.label(format!("{:.2} kH/s", avg / 1000.0)); ui.end_row();
                                ui.label("Accepted:"); ui.label(v["accepted"].as_u64().unwrap_or(0).to_string());
                                ui.label("Rejected:"); ui.label(v["rejected"].as_u64().unwrap_or(0).to_string()); ui.end_row();
                                ui.label("Found:"); ui.label(v["found"].as_u64().unwrap_or(0).to_string());
                                ui.label("Phase:"); ui.label(v["phase"].as_str().unwrap_or("idle")); ui.end_row();
                                ui.label("Job:"); ui.label(v["jobId"].as_str().unwrap_or("-"));
                                ui.label("Thread:"); ui.label(v["threads"].as_u64().unwrap_or(0).to_string()); ui.end_row();
                            });
                        let err = v["lastError"].as_str().unwrap_or("");
                        if !err.is_empty() { ui.colored_label(egui::Color32::from_rgb(255, 170, 100), err); }
                        ctx.request_repaint_after(std::time::Duration::from_millis(750));
                    } else {
                        ui.label("Miner belum dijalankan.");
                    }
                } else {
                    ui.heading("Status VIPoR");
                    ui.label("Tab ini akan memuat saldo, worker hashrate, payout, dan statistik pool melalui REST API VIPoR.");
                    ui.separator();
                    ui.label(format!("Wallet: {}", if self.wallet.trim().is_empty() { "-" } else { self.wallet.trim() }));
                    ui.label("Data akan diperbarui otomatis setiap 60 detik saat tab ini aktif.");
                    ui.label("Implementasi pemanggilan HTTP REST VIPoR desktop sedang dilengkapi.");
                }
            });
        });
    }
}

pub fn run() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([980.0, 720.0])
            .with_min_inner_size([760.0, 560.0])
            .with_title("Vipor Verus Miner — Windows"),
        ..Default::default()
    };
    eframe::run_native(
        "Vipor Verus Miner",
        options,
        Box::new(|_cc| Ok(Box::<ViporMinerApp>::default())),
    )
}
