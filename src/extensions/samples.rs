//! The optional examples use the same stdout protocol as an external provider.
use std::collections::HashMap;
use std::io::{self, Write};
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use serde::Deserialize;
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::System::Performance::*;
use windows::core::{HSTRING, PCWSTR};

const MEASUREMENT_WINDOW: Duration = Duration::from_millis(500);

pub(crate) fn run_example(name: &str, mode: &str, settings: &Path) -> Option<()> {
    if mode != super::SAMPLE {
        return None;
    }
    let language = std::env::var("STYLED_DOCK_LANGUAGE");
    crate::i18n::configure(language.as_deref().unwrap_or("en"));
    let label = crate::i18n::text;
    let (rates, panel) = match name {
        "network" => {
            let (received, sent) = network()?;
            let down = rate(received);
            let up = rate(sent);
            let panel = format!("↓ {} {down}\n↑ {} {up}", label("Download"), label("Upload"));
            (Some((down, up)), panel)
        }
        "disk" => {
            let drive = drive(settings)?;
            let rates = disk(&drive).map(|(read, write)| (rate(read), rate(write)));
            let unavailable = label("Unavailable");
            let (read, write) = rates
                .as_ref()
                .map_or((unavailable, unavailable), |(read, write)| {
                    (read.as_str(), write.as_str())
                });
            let panel = format!(
                "{}\n{} {read}\n{} {write}",
                crate::tr!("Drive: {drive}", drive = drive),
                label("Read"),
                label("Write")
            );
            (rates, panel)
        }
        _ => return None,
    };
    let text = rates.map_or_else(
        || "↓ —  ↑ —".to_owned(),
        |(down, up)| format!("↓ {down}  ↑ {up}"),
    );
    writeln!(io::stdout().lock(), "text = {text:?}\npanel = {panel:?}").ok()
}

fn rate(bytes_per_second: f64) -> String {
    if bytes_per_second >= 1024.0 * 1024.0 {
        format!("{:.1} MiB/s", bytes_per_second / (1024.0 * 1024.0))
    } else {
        format!("{:.1} KiB/s", bytes_per_second / 1024.0)
    }
}

fn octets() -> Option<HashMap<u64, (u64, u64)>> {
    crate::platform::interfaces::with_interfaces(|rows| {
        rows.iter()
            .filter(|row| {
                row.OperStatus == IfOperStatusUp
                    && row.InterfaceAndOperStatusFlags._bitfield & 1 != 0
            })
            .map(|row| {
                (
                    unsafe { row.InterfaceLuid.Value },
                    (row.InOctets, row.OutOctets),
                )
            })
            .collect()
    })
}

fn network() -> Option<(f64, f64)> {
    let first = octets()?;
    let started = Instant::now();
    thread::sleep(MEASUREMENT_WINDOW);
    let last = octets()?;
    let seconds = started.elapsed().as_secs_f64();
    let mut received = 0.0;
    let mut sent = 0.0;
    for (interface, (input, output)) in last {
        if let Some(&(previous_input, previous_output)) = first.get(&interface) {
            received += input.saturating_sub(previous_input) as f64 / seconds;
            sent += output.saturating_sub(previous_output) as f64 / seconds;
        }
    }
    Some((received, sent))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DiskSettings {
    drive: Option<String>,
}

fn drive(path: &Path) -> Option<String> {
    let drive = match super::manifest::read_text(path, 4096) {
        Ok(content) => toml::from_str::<DiskSettings>(&content).ok()?.drive,
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(_) => return None,
    }
    .unwrap_or_else(|| "C:".into())
    .to_ascii_uppercase();
    let bytes = drive.as_bytes();
    (bytes.len() == 2 && bytes[0].is_ascii_uppercase() && bytes[1] == b':').then_some(drive)
}

struct Query(PDH_HQUERY);

impl Drop for Query {
    fn drop(&mut self) {
        unsafe { PdhCloseQuery(self.0) };
    }
}

fn disk(drive: &str) -> Option<(f64, f64)> {
    unsafe {
        let mut query = PDH_HQUERY::default();
        if PdhOpenQueryW(PCWSTR::null(), 0, &mut query) != 0 {
            return None;
        }
        let query = Query(query);
        let counter = |name| {
            let mut counter = PDH_HCOUNTER::default();
            let path = HSTRING::from(format!(r"\LogicalDisk({drive})\Disk {name} Bytes/sec"));
            (PdhAddEnglishCounterW(query.0, &path, 0, &mut counter) == 0).then_some(counter)
        };
        let read = counter("Read")?;
        let write = counter("Write")?;
        if PdhCollectQueryData(query.0) != 0 {
            return None;
        }
        thread::sleep(MEASUREMENT_WINDOW);
        if PdhCollectQueryData(query.0) != 0 {
            return None;
        }
        Some((counter_value(read)?, counter_value(write)?))
    }
}

fn counter_value(counter: PDH_HCOUNTER) -> Option<f64> {
    let mut value = PDH_FMT_COUNTERVALUE::default();
    if unsafe { PdhGetFormattedCounterValue(counter, PDH_FMT_DOUBLE, None, &mut value) } != 0
        || value.CStatus > 1
    {
        return None;
    }
    let value = unsafe { value.Anonymous.doubleValue };
    value.is_finite().then_some(value.max(0.0))
}
