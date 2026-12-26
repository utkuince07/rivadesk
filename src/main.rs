#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use anyhow::{ensure, Result};
use clap::{Parser, Subcommand};
use std::path::PathBuf;
use std::sync::Arc;
use rivadesk::{config::Config, gui, host::Host, p2p, platform, proto, relay::Relay};

/// Riva Desk: uçtan uca şifreli uzak masaüstü. Komutsuz çalıştırınca pencere açılır.
#[derive(Parser)]
#[command(version)]
struct Cli {
    #[command(subcommand)]
    cmd: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
    /// Pencereyi bir adres doldurulmuş olarak açar (parola: RIVADESK_PASSWORD)
    Connect { address: String },
    /// Kimlikle bağlantı için buluşma/aktarma sunucusunu çalıştırır
    Relay {
        #[arg(long, default_value = "[::]:7419")]
        listen: String,
        /// Kimlik kayıtlarının tutulduğu dosya
        #[arg(long, default_value = "rivadesk-kimlikler.txt")]
        db: PathBuf,
    },
    /// Bu bilgisayarı pencere açmadan paylaşır; parolayı bilen sorulmadan bağlanır
    /// (parola: RIVADESK_PASSWORD)
    Host,
    /// Windows hizmeti (Windows başlatır)
    #[cfg(windows)]
    #[command(hide = true)]
    Service,
    /// Hizmetin ekran başındaki oturumda açtığı yardımcı
    #[cfg(windows)]
    #[command(hide = true)]
    Helper,
    /// Program Files'a kurar; yönetici yetkisi ister
    #[cfg(windows)]
    #[command(hide = true)]
    Install,
    /// Kurulumu kaldırır
    #[cfg(windows)]
    #[command(hide = true)]
    Uninstall {
        /// Kullanıcıya soran sürecin kimliği; yönetici yetkili ikinci adımda verilir
        #[arg(long)]
        by: Option<u32>,
    },
}

fn main() -> Result<()> {
    // Bunların karşısında kullanıcı yoktur: pencere açmamalı, hatayı günlüğe yazmalıdır.
    #[cfg(windows)]
    match std::env::args().nth(1).as_deref() {
        Some("service") => return rivadesk::service::run_service(),
        Some("helper") => {
            rivadesk::dxgi::full_speed(true);
            return rivadesk::service::run_helper();
        }
        _ => {}
    }
    platform::attach_console();
    let result = run();
    if let Err(e) = &result {
        platform::fatal(&format!("{e:#}"));
    }
    result
}

fn run() -> Result<()> {
    let cli = Cli::parse();
    let rt = tokio::runtime::Runtime::new()?;
    let password = std::env::var("RIVADESK_PASSWORD").unwrap_or_default();
    match cli.cmd {
        #[cfg(windows)]
        Some(Cmd::Service | Cmd::Helper) => unreachable!("main içinde ele alındı"),
        #[cfg(windows)]
        Some(Cmd::Install) => rivadesk::setup::install(),
        #[cfg(windows)]
        Some(Cmd::Uninstall { by }) => rivadesk::setup::uninstall(by),
        None => gui::run(rt.handle().clone(), None, String::new()),
        Some(Cmd::Connect { address }) => gui::run(rt.handle().clone(), Some(address), password),
        Some(Cmd::Relay { listen, db }) => rt.block_on(async {
            // Programın eski adıyla tutulan kayıtlar varsa kimlikler değişmesin.
            let old = PathBuf::from("uzakmasa-kimlikler.txt");
            let db = if !db.exists() && old.exists() { old } else { db };
            Relay::run(&listen, db).await
        }),
        Some(Cmd::Host) => {
            ensure!(
                password.chars().count() >= rivadesk::config::MIN_FIXED_PASSWORD,
                "RIVADESK_PASSWORD en az {} karakter olmalı",
                rivadesk::config::MIN_FIXED_PASSWORD
            );
            #[cfg(windows)]
            let _ = enigo::set_dpi_awareness();
            let cfg = Config::load()?;
            let host = Arc::new(Host::new(password, true, p2p::or_builtin(&cfg.relay), cfg.direct));
            *host.on_id.lock().unwrap() = Box::new(|id| {
                println!("kimlik: {}", proto::format_id(id));
                if let Ok(mut c) = Config::load() {
                    c.id = Some(id);
                    if let Err(e) = c.save() {
                        eprintln!("kimlik kaydedilemedi: {e:#}");
                    }
                }
            });
            println!("doğrudan bağlantı portu: {}", host.direct_port);
            // macOS'ta girdi ana iş parçacığının kuyruğunda uygulanır; onu serbest bırak.
            #[cfg(target_os = "macos")]
            {
                rt.spawn(host.run());
                dispatch2::dispatch_main()
            }
            #[cfg(not(target_os = "macos"))]
            {
                rt.block_on(host.run());
                Ok(())
            }
        }
    }
}
