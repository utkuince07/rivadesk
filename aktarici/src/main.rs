//! `rivadesk relay` ile aynı aktarıcı. Kullanım: rivadesk-aktarici <kayıt dosyası> [adres]
#![allow(dead_code)]
#[path = "../../src/proto.rs"]
mod proto;
#[path = "../../src/relay.rs"]
mod relay;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let db = args.next().unwrap_or_else(|| "rivadesk-kimlikler.txt".into());
    let listen = args.next().unwrap_or_else(|| format!("[::]:{}", proto::RELAY_PORT));
    relay::Relay::run(&listen, db.into()).await
}
