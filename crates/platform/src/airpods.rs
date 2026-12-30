//! Listen passively only while the island needs an estimate for a connected pair.
use crate::{Post, Result};
use smooth_core::airpods::{self, Levels, Scan, Target};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Weak};
use std::time::Instant;
use windows::Devices::Bluetooth::Advertisement::{BluetoothLEAdvertisementReceivedEventArgs, BluetoothLEAdvertisementWatcher, BluetoothLEManufacturerData};
use windows::Foundation::TypedEventHandler;
use windows::Storage::Streams::{DataReader, DataWriter};

const APPLE: u16 = 0x004c;

enum Event {
    Sample(u64, Levels, Instant),
    Stop,
}

pub struct Watch {
    pub target: Target,
    pub started: Instant,
    pub levels: Option<Levels>,
    stop: Sender<Event>,
    worker: Weak<()>,
}

impl Watch {
    /// Retry after a radio reset on the island's next refresh.
    pub fn stopped(&self) -> bool {
        self.worker.strong_count() == 0
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        let _ = self.stop.send(Event::Stop);
    }
}

fn listen(model: u16, tx: Sender<Event>) -> Result<BluetoothLEAdvertisementWatcher> {
    let watcher = BluetoothLEAdvertisementWatcher::new()?;
    let prefix = DataWriter::new()?;
    let [lo, hi] = model.to_le_bytes();
    prefix.WriteBytes(&[7, 25, 1, lo, hi])?;
    watcher.AdvertisementFilter()?.Advertisement()?.ManufacturerData()?.Append(&BluetoothLEManufacturerData::Create(APPLE, &prefix.DetachBuffer()?)?)?;
    let stop = tx.clone();
    watcher.Stopped(&TypedEventHandler::new(move |_, _| {
        let _ = stop.send(Event::Stop);
        Ok(())
    }))?;
    watcher.Received(&TypedEventHandler::<_, BluetoothLEAdvertisementReceivedEventArgs>::new(move |_, args| {
        let event = args.ok()?;
        for entry in event.Advertisement()?.GetManufacturerDataByCompanyId(APPLE)? {
            let buffer = entry.Data()?;
            if buffer.Length()? != 27 {
                continue;
            }
            let mut data = [0; 27];
            DataReader::FromBuffer(&buffer)?.ReadBytes(&mut data)?;
            if let Some(levels) = airpods::parse(model, &data) {
                let _ = tx.send(Event::Sample(event.BluetoothAddress()?, levels, Instant::now()));
            }
        }
        Ok(())
    }))?;
    watcher.Start()?;
    Ok(watcher)
}

/// The timestamp lets the shell discard messages queued before a disconnect.
pub fn watch(target: Target, post: Post<(Instant, Option<Levels>)>) -> Watch {
    let started = Instant::now();
    let (tx, rx) = channel();
    let stop = tx.clone();
    let active = Arc::new(());
    let worker = Arc::downgrade(&active);
    crate::util::thread("airpods", move || {
        let _active = active;
        let Ok(watcher) = listen(target.model, tx) else { return };
        let mut scan = Scan::default();
        let mut shown = None;
        loop {
            let (levels, deadline) = scan.current(Instant::now());
            if levels != shown {
                post((started, levels));
                shown = levels;
            }
            let event = match deadline {
                Some(at) => match rx.recv_timeout(at.saturating_duration_since(Instant::now())) {
                    Ok(event) => event,
                    Err(RecvTimeoutError::Timeout) => continue,
                    Err(RecvTimeoutError::Disconnected) => break,
                },
                None => match rx.recv() {
                    Ok(event) => event,
                    Err(_) => break,
                },
            };
            match event {
                Event::Sample(sender, levels, at) => scan.receive(sender, levels, at),
                Event::Stop => break,
            }
        }
        let _ = watcher.Stop();
        if shown.is_some() {
            post((started, None));
        }
    });
    Watch { target, started, stop, levels: None, worker }
}
