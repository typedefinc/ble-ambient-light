//! Подключение к контроллеру и отправка команд.

use std::time::Duration;

use anyhow::{Context, Result};
use btleplug::api::{
    bleuuid::uuid_from_u16, Central, Characteristic, Manager as _, Peripheral as _, ScanFilter,
    WriteType,
};
use btleplug::platform::{Manager, Peripheral};
use futures::StreamExt;
use tokio::time::{sleep, timeout};

const GAMMA: f32 = 2.8;

pub struct Lamp {
    device: Peripheral,
    write_char: Characteristic,
    seq: u8,
}

impl Lamp {
    /// Ищет устройство по имени (до 10 секунд) и подключается к нему.
    pub async fn connect(name: &str) -> Result<Self> {
        let adapter = Manager::new()
            .await?
            .adapters()
            .await?
            .into_iter()
            .next()
            .context("Bluetooth-адаптер не найден")?;

        adapter.start_scan(ScanFilter::default()).await?;

        let mut found = None;
        'search: for _ in 0..20 {
            sleep(Duration::from_millis(500)).await;
            for p in adapter.peripherals().await? {
                let local_name = p.properties().await?.and_then(|props| props.local_name);
                if local_name.as_deref() == Some(name) {
                    found = Some(p);
                    break 'search;
                }
            }
        }
        adapter.stop_scan().await?;
        let device = found.with_context(|| format!("устройство {name} не найдено"))?;

        timeout(Duration::from_secs(15), device.connect())
            .await
            .context("таймаут подключения")??;
        device.discover_services().await?;

        let characteristic = |short: u16| {
            device
                .characteristics()
                .into_iter()
                .find(|c| c.uuid == uuid_from_u16(short))
                .with_context(|| format!("нет характеристики {short:04x}"))
        };
        let write_char = characteristic(0xff01)?;
        let notify_char = characteristic(0xff02)?;

        // Без подписки на уведомления Windows может отклонять запись.
        device.subscribe(&notify_char).await?;

        Ok(Self { device, write_char, seq: 0 })
    }

    /// Печатает рекламные данные и ответы на запрос состояния (ничего не меняет).
    pub async fn info(&mut self) -> Result<()> {
        if let Some(props) = self.device.properties().await? {
            println!("manufacturer data: {:02x?}", props.manufacturer_data);
            println!("service data:      {:02x?}", props.service_data);
        }

        let mut replies = self.device.notifications().await?;
        // Два варианта запроса: для разных семейств контроллеров.
        let queries: [&[u8]; 2] = [&[0x81, 0x8a, 0x8b, 0x96], &[0xea, 0x81, 0x8a, 0x8b, 0x59]];
        for query in queries {
            println!("\nЗапрос {query:02x?}");
            self.send_kind(0x0a, query).await?;
            while let Ok(Some(reply)) = timeout(Duration::from_secs(2), replies.next()).await {
                println!("байты: {:02x?}", reply.value);
                println!("текст: {}", String::from_utf8_lossy(&reply.value));
            }
        }
        Ok(())
    }

    async fn send(&mut self, command: &[u8]) -> Result<()> {
        self.send_kind(0x0b, command).await
    }

    /// Оборачивает команду в транспортный заголовок и отправляет.
    async fn send_kind(&mut self, kind: u8, command: &[u8]) -> Result<()> {
        let len = command.len() as u8;
        let mut packet = vec![0x00, self.seq, 0x80, 0x00, 0x00, len, len + 1, kind];
        packet.extend_from_slice(command);
        self.seq = self.seq.wrapping_add(1);

        self.device
            .write(&self.write_char, &packet, WriteType::WithoutResponse)
            .await?;
        Ok(())
    }

    pub async fn power(&mut self, on: bool) -> Result<()> {
        if on {
            self.send(&[0x71, 0x23, 0x0f, 0xa3]).await
        } else {
            self.send(&[0x71, 0x24, 0x0f, 0xa4]).await
        }
    }

    pub async fn set_rgb(&mut self, r: u8, g: u8, b: u8) -> Result<()> {
        let (h, s, v) = rgb_to_hsv(gamma_correct([r, g, b]));
        self.send(&[0x3b, 0xa1, h, s, v, 0, 0, 0, 0, 0, 0, 0, 0]).await
    }

    pub async fn disconnect(self) -> Result<()> {
        // Даём последней команде уйти до разрыва связи.
        sleep(Duration::from_millis(200)).await;
        self.device.disconnect().await?;
        Ok(())
    }
}

/// Гамма-коррекция относительно самого яркого канала: оттенок точнее, яркость та же.
fn gamma_correct(rgb: [u8; 3]) -> [f32; 3] {
    let max = rgb.into_iter().max().unwrap_or(0) as f32 / 255.0;
    if max == 0.0 {
        return [0.0; 3];
    }
    rgb.map(|c| max * (c as f32 / 255.0 / max).powf(GAMMA))
}

/// Формат лампы: оттенок / 2 (0..179), насыщенность 0..100, яркость 1..100.
fn rgb_to_hsv([r, g, b]: [f32; 3]) -> (u8, u8, u8) {
    let max = r.max(g).max(b);
    let delta = max - r.min(g).min(b);

    let hue = if delta == 0.0 {
        0.0
    } else if max == r {
        60.0 * ((g - b) / delta).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / delta + 2.0)
    } else {
        60.0 * ((r - g) / delta + 4.0)
    };
    let saturation = if max == 0.0 { 0.0 } else { delta / max };

    (
        ((hue / 2.0).round() as u16 % 180) as u8,
        (saturation * 100.0).round() as u8,
        (max * 100.0).round().max(1.0) as u8,
    )
}
