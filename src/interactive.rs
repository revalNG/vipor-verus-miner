//! Interactive terminal wizard for Windows CMD / PowerShell users.

use crate::config::Config;
use std::io::{self, Write};

const VIPOR_POOLS: [(&str, &str); 10] = [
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

fn prompt(label: &str, default: Option<&str>) -> io::Result<String> {
    match default {
        Some(value) => print!("{label} [{value}]: "),
        None => print!("{label}: "),
    }
    io::stdout().flush()?;
    let mut input = String::new();
    io::stdin().read_line(&mut input)?;
    let input = input.trim();
    if input.is_empty() {
        Ok(default.unwrap_or("").trim().to_string())
    } else {
        Ok(input.to_string())
    }
}

fn prompt_choice(label: &str, choices: &[(&str, &str)], default_index: usize) -> io::Result<String> {
    println!("{label}");
    for (i, (name, _)) in choices.iter().enumerate() {
        println!("  {}. {}", i + 1, name);
    }
    let answer = prompt("Pilihan", Some(&format!("{}", default_index + 1)))?;
    let index = answer.parse::<usize>().unwrap_or(default_index + 1).saturating_sub(1);
    if index >= choices.len() {
        Ok(choices[default_index].1.to_string())
    } else {
        Ok(choices[index].1.to_string())
    }
}

/// Run the CMD / PowerShell interactive setup wizard and return a complete Config.
pub fn wizard(mut config: Config) -> io::Result<Config> {
    println!("============================================");
    println!("  Verus Miner — Terminal Wizard");
    println!("  Windows CMD / PowerShell / terminal");
    println!("============================================");
    println!("Tekan Enter untuk menggunakan nilai default.");
    println!("");

    if config.wallet.trim().is_empty() {
        loop {
            let wallet = prompt("Alamat wallet Verus (R...)", None)?;
            if wallet.trim().is_empty() {
                println!("Wallet wajib diisi. Contoh format: RYourWalletAddress");
                continue;
            }
            if wallet.contains(char::is_whitespace) {
                println!("Wallet tidak boleh mengandung spasi.");
                continue;
            }
            config.wallet = wallet;
            break;
        }
    }

    config.worker = prompt("Nama worker", Some(if config.worker.trim().is_empty() { "windows" } else { &config.worker }))?;
    if config.worker.trim().is_empty() {
        config.worker = "windows".to_string();
    }

    let pool_choices: Vec<(&str, &str)> = VIPOR_POOLS.iter().copied().chain(std::iter::once(("Pool/URL manual", "manual"))).collect();
    let pool_choice = prompt_choice("Pilih server mining:", &pool_choices, 0)?;
    if pool_choice == "manual" {
        config.pool = prompt("Pool URL", Some(&config.pool))?;
    } else {
        config.pool = pool_choice;
    }

    config.password = prompt("Password pool", Some(if config.password.trim().is_empty() { "c=VRSC" } else { &config.password }))?;
    if config.password.trim().is_empty() {
        config.password = "c=VRSC".to_string();
    }

    let algorithm_choices = [("Auto (deteksi v2.2/v2.3)", "auto"), ("VerusHash 2.2", "v22"), ("VerusHash 2.3", "v23")];
    config.algo = prompt_choice("Pilih algoritma:", &algorithm_choices, 0)?;

    let available = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).max(1);
    loop {
        let thread_default = config.threads.unwrap_or(available);
        let threads = prompt("Jumlah thread CPU", Some(&thread_default.to_string()))?;
        match threads.parse::<usize>() {
            Ok(n) if n >= 1 && n <= available => {
                config.threads = Some(n);
                break;
            }
            Ok(n) => println!("Jumlah thread harus antara 1 dan {available} (dimasukkan: {n})."),
            Err(_) => println!("Masukkan angka thread, misalnya 4."),
        }
    }

    println!("");
    println!("Konfigurasi:");
    println!("  Pool       : {}", config.pool);
    println!("  Wallet     : {}", config.wallet);
    println!("  Worker     : {}", config.worker);
    println!("  Password   : {}", config.password);
    println!("  Algoritma  : {}", config.algo);
    println!("  Thread     : {} dari {} logical CPU", config.thread_count(), available);
    println!("");

    println!("Catatan: aplikasi ini berjalan di CMD/terminal. Tekan Ctrl+C untuk menghentikan mining.");

    loop {
        let answer = prompt("Mulai mining sekarang? (Y/n)", Some("Y"))?.to_ascii_lowercase();
        if matches!(answer.as_str(), "y" | "yes" | "ya") {
            break;
        }
        if matches!(answer.as_str(), "n" | "no" | "tidak") {
            println!("Mining dibatalkan. Jalankan lagi untuk mengulang konfigurasi.");
            std::process::exit(0);
        }
        println!("Jawab Y untuk mulai atau n untuk batal.");
    }

    Ok(config)
}
