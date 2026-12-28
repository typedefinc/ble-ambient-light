//! Этап 2: управление подсветкой из командной строки.
//!
//!   cargo run -- test           проверка: красный, зелёный, синий, оранжевый
//!   cargo run -- color ff7a00   задать цвет
//!   cargo run -- on | off
//!   cargo run -- info           что сообщает о себе контроллер

mod lamp;

use std::time::Duration;

use anyhow::{bail, Context, Result};
use lamp::Lamp;
use tokio::time::sleep;

const DEVICE_NAME: &str = "IOTBT652";

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();

    // Разбираем аргументы до подключения, чтобы сразу сообщить об опечатке.
    let color = match args.as_slice() {
        ["color", hex] => Some(parse_hex(hex)?),
        ["test"] | ["on"] | ["off"] | ["info"] => None,
        _ => bail!("использование: test | info | color RRGGBB | on | off"),
    };

    println!("Подключаюсь к {DEVICE_NAME}...");
    let mut lamp = Lamp::connect(DEVICE_NAME).await?;
    println!("Подключено!");

    match (args[0], color) {
        ("info", _) => lamp.info().await?,
        ("on", _) => lamp.power(true).await?,
        ("off", _) => lamp.power(false).await?,
        ("color", Some([r, g, b])) => {
            lamp.power(true).await?;
            sleep(Duration::from_millis(200)).await;
            lamp.set_rgb(r, g, b).await?;
        }
        _ => {
            lamp.power(true).await?;
            for (name, [r, g, b]) in [
                ("красный", [255, 0, 0]),
                ("зелёный", [0, 255, 0]),
                ("синий", [0, 0, 255]),
                ("оранжевый", [255, 122, 0]),
            ] {
                sleep(Duration::from_secs(2)).await;
                println!("{name}");
                lamp.set_rgb(r, g, b).await?;
            }
        }
    }

    lamp.disconnect().await
}

fn parse_hex(text: &str) -> Result<[u8; 3]> {
    let value = u32::from_str_radix(text.trim_start_matches('#'), 16)
        .ok()
        .filter(|_| text.trim_start_matches('#').len() == 6)
        .context("цвет нужен в формате RRGGBB, например ff7a00")?;
    let [_, r, g, b] = value.to_be_bytes();
    Ok([r, g, b])
}
