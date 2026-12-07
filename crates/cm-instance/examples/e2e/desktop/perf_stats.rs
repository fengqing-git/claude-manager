//! `desktop-perf`'s numbers: the display program's timing log joined with this side's frame
//! records, per phase.

use std::collections::HashMap;
use std::fmt;
use std::ops::Range;
use std::path::Path;
use std::time::Instant;

use crate::desktop::host::{Captured, FrameRecord, Host};

pub struct Phase {
    pub name: String,
    pub start: Instant,
    pub end: Instant,
    pub first_frame: usize,
    pub last_frame: usize,
    /// When each input of the phase was sent.
    pub inputs: Vec<Instant>,
    /// The page's own report, for the phases it runs.
    pub note: String,
    pub cpu: Cpu,
    pub captured: Range<usize>,
}

/// Percent of one core, except `linux_busy` (of all of Linux's vCPUs).
#[derive(Debug, Default, Clone)]
pub struct Cpu {
    pub qemu: f64,
    pub harness: f64,
    pub linux_busy: f64,
    pub guest: Vec<(String, f64)>,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Summary {
    pub count: usize,
    pub median: f64,
    pub p95: f64,
    pub max: f64,
}

impl Summary {
    pub fn of(mut values: Vec<f64>) -> Self {
        values.retain(|value| value.is_finite());
        if values.is_empty() {
            return Self::default();
        }
        values.sort_by(f64::total_cmp);
        let at = |q: f64| values[((values.len() as f64 * q) as usize).min(values.len() - 1)];
        Self {
            count: values.len(),
            median: at(0.5),
            p95: at(0.95),
            max: values[values.len() - 1],
        }
    }
}

impl fmt::Display for Summary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.count == 0 {
            return write!(f, "—");
        }
        write!(
            f,
            "{:.1}/{:.1} (max {:.1})",
            self.median, self.p95, self.max
        )
    }
}

#[derive(Debug, Default, Clone, Copy)]
struct GuestFrame {
    send_t: Option<u64>,
    compose_us: u64,
    area: u64,
    full: u64,
    app_us: Option<u64>,
    commits: u64,
    /// This window's frames unanswered with this one (absent from display programs before
    /// two frames in flight: 1).
    in_flight: u64,
    wrote_t: Option<u64>,
    raw: u64,
    wire: u64,
    encode_us: u64,
    write_us: u64,
    done_t: Option<u64>,
}

#[derive(Default)]
struct GuestLog {
    frames: HashMap<(u32, u64), GuestFrame>,
    /// Time, copy µs, area.
    commits: Vec<(u64, u64, u64)>,
    inputs: Vec<(u64, String)>,
    sends: Vec<u64>,
}

fn fields(rest: &str) -> HashMap<&str, &str> {
    rest.split_whitespace()
        .filter_map(|word| word.split_once('='))
        .collect()
}

fn number<T: std::str::FromStr + Default>(fields: &HashMap<&str, &str>, key: &str) -> T {
    fields
        .get(key)
        .and_then(|value| value.parse().ok())
        .unwrap_or_default()
}

fn parse(log: &str) -> GuestLog {
    let mut parsed = GuestLog::default();
    for line in log.lines() {
        let mut words = line.splitn(3, ' ');
        let (Some(time), Some(kind), rest) = (words.next(), words.next(), words.next()) else {
            continue;
        };
        let Ok(time) = time.parse::<u64>() else {
            continue;
        };
        let rest = rest.unwrap_or_default();
        let values = fields(rest);
        let key = || (number::<u32>(&values, "w"), number::<u64>(&values, "s"));
        match kind {
            "send" => {
                let frame = parsed.frames.entry(key()).or_default();
                frame.send_t = Some(time);
                frame.compose_us = number(&values, "compose_us");
                frame.area = number(&values, "area");
                frame.full = number(&values, "full");
                let app: i64 = number(&values, "app_us");
                frame.app_us = u64::try_from(app).ok();
                frame.commits = number(&values, "commits");
                frame.in_flight = number::<u64>(&values, "in_flight").max(1);
                parsed.sends.push(time);
            }
            "wrote" => {
                let frame = parsed.frames.entry(key()).or_default();
                frame.wrote_t = Some(time);
                frame.raw = number(&values, "raw");
                frame.wire = number(&values, "wire");
                frame.encode_us = number(&values, "encode_us");
                frame.write_us = number(&values, "write_us");
            }
            "done" => {
                parsed.frames.entry(key()).or_default().done_t = Some(time);
            }
            "commit" => {
                parsed
                    .commits
                    .push((time, number(&values, "copy_us"), number(&values, "area")))
            }
            "input" => parsed.inputs.push((time, rest.to_owned())),
            _ => {}
        }
    }
    parsed
}

struct Joined<'a> {
    host: &'a FrameRecord,
    guest: Option<GuestFrame>,
    /// From this side's answer that freed this frame's place (to the frame before it with one
    /// frame in flight, two before with two) to this frame's arrival.
    host_gap_ms: Option<f64>,
    /// The same stretch in Linux: from that answer's arrival to this frame written.
    guest_cycle_ms: Option<f64>,
}

impl Joined<'_> {
    fn transport_ms(&self) -> Option<f64> {
        Some(self.host_gap_ms? - self.guest_cycle_ms?)
    }
}

fn join<'a>(host: &'a Host, log: &GuestLog) -> Vec<Joined<'a>> {
    let records: HashMap<(u32, u64), &FrameRecord> = host
        .frame_log
        .iter()
        .map(|record| ((record.id, record.serial), record))
        .collect();
    let mut joined = Vec::new();
    for record in &host.frame_log {
        let guest = log.frames.get(&(record.id, record.serial)).copied();
        let behind = guest.map_or(1, |guest| guest.in_flight.max(1));
        let before = record
            .serial
            .checked_sub(behind)
            .and_then(|serial| records.get(&(record.id, serial)).copied());
        let host_gap_ms = before.map(|before| {
            record
                .arrived
                .saturating_duration_since(before.acked)
                .as_secs_f64()
                * 1000.0
        });
        let guest_cycle_ms = before.and_then(|before| {
            let done = log.frames.get(&(before.id, before.serial))?.done_t?;
            let wrote = guest?.wrote_t?;
            Some(wrote.saturating_sub(done) as f64 / 1000.0)
        });
        joined.push(Joined {
            host: record,
            guest,
            host_gap_ms,
            guest_cycle_ms,
        });
    }
    joined
}

fn ms(us: u64) -> f64 {
    us as f64 / 1000.0
}

/// One line per phase for the report.
pub fn report(scale: &str, host: &Host, phases: &[Phase], log: &str) -> Vec<String> {
    let log = parse(log);
    let joined = join(host, &log);
    let mut lines = Vec::new();
    for phase in phases {
        let frames = &joined[phase.first_frame..phase.last_frame.min(joined.len())];
        let seconds = (phase.end - phase.start).as_secs_f64().max(0.001);
        let count = frames.len();
        let active = match (frames.first(), frames.last()) {
            (Some(first), Some(last)) if count > 1 => {
                let span = last
                    .host
                    .arrived
                    .saturating_duration_since(first.host.arrived)
                    .as_secs_f64();
                (count - 1) as f64 / span.max(0.001)
            }
            _ => 0.0,
        };
        let intervals = Summary::of(
            frames
                .windows(2)
                .map(|pair| {
                    pair[1]
                        .host
                        .arrived
                        .saturating_duration_since(pair[0].host.arrived)
                        .as_secs_f64()
                        * 1000.0
                })
                .collect(),
        );
        let wire_total: usize = frames.iter().map(|frame| frame.host.wire).sum();
        let wire = Summary::of(
            frames
                .iter()
                .map(|frame| frame.host.wire as f64 / 1024.0)
                .collect(),
        );
        let raw = Summary::of(
            frames
                .iter()
                .filter_map(|frame| frame.guest.map(|guest| guest.raw as f64 / 1024.0))
                .collect(),
        );
        let area = Summary::of(
            frames
                .iter()
                .map(|frame| frame.host.area as f64 * 100.0 / frame.host.full.max(1) as f64)
                .collect(),
        );
        let guest = |pick: fn(&GuestFrame) -> Option<f64>| {
            Summary::of(
                frames
                    .iter()
                    .filter_map(|frame| frame.guest.as_ref().and_then(pick))
                    .collect(),
            )
        };
        let app = guest(|frame| frame.app_us.map(ms));
        let compose = guest(|frame| Some(ms(frame.compose_us)));
        let encode = guest(|frame| frame.wrote_t.map(|_| ms(frame.encode_us)));
        let write = guest(|frame| frame.wrote_t.map(|_| ms(frame.write_us)));
        let gap = Summary::of(
            frames
                .iter()
                .filter_map(|frame| frame.host_gap_ms)
                .collect(),
        );
        let cycle = Summary::of(
            frames
                .iter()
                .filter_map(|frame| frame.guest_cycle_ms)
                .collect(),
        );
        let transport = Summary::of(frames.iter().filter_map(Joined::transport_ms).collect());
        let decode = Summary::of(
            frames
                .iter()
                .map(|frame| frame.host.decode.as_secs_f64() * 1000.0)
                .collect(),
        );
        let guest_range = frames
            .iter()
            .filter_map(|frame| frame.guest.and_then(|guest| guest.send_t))
            .fold(None, |range: Option<(u64, u64)>, time| match range {
                None => Some((time, time)),
                Some((low, high)) => Some((low.min(time), high.max(time))),
            });
        let (commits, copy) = guest_range.map_or((0, Summary::default()), |(low, high)| {
            let inside: Vec<&(u64, u64, u64)> = log
                .commits
                .iter()
                .filter(|(time, _, _)| *time + 100_000 >= low && *time <= high)
                .collect();
            (
                inside.len(),
                Summary::of(inside.iter().map(|(_, copy, _)| ms(*copy)).collect()),
            )
        });
        let latency = Summary::of(
            phase
                .inputs
                .iter()
                .filter_map(|sent| {
                    host.frame_log
                        .iter()
                        .find(|frame| frame.arrived > *sent)
                        .map(|frame| frame.arrived.duration_since(*sent).as_secs_f64() * 1000.0)
                })
                .collect(),
        );
        let guest_latency = guest_range.map_or(Summary::default(), |(low, high)| {
            Summary::of(
                log.inputs
                    .iter()
                    .filter(|(time, _)| *time + 200_000 >= low && *time <= high)
                    .filter_map(|(time, _)| {
                        let next = log.sends.iter().find(|send| **send > *time)?;
                        Some(ms(next - time))
                    })
                    .collect(),
            )
        });
        let cpu = &phase.cpu;
        let processes: Vec<String> = cpu
            .guest
            .iter()
            .take(5)
            .map(|(name, percent)| format!("{name} {percent:.0}%"))
            .collect();
        lines.push(format!(
            "{name}: {count} frames in {seconds:.1} s ({overall:.1}/s overall, {active:.1}/s while drawing){note}; \
             frame interval ms {intervals}; wire KiB/frame {wire} = {rate:.1} MB/s, raw KiB {raw}; damage % of window {area}; \
             Linux ms: app draw {app}, shm copy {copy} over {commits} commits, compose {compose}, LZ4 {encode}, write {write}, cycle {cycle}; \
             transport ms (both ways) {transport}; answer→next frame ms {gap}; harness decode ms (debug build) {decode}; \
             input→frame ms {latency} (Linux part {guest_latency}); \
             CPU: QEMU {qemu:.0}% of a core, Linux {busy:.0}% of all vCPUs [{processes}], harness {harness:.0}%",
            name = phase.name,
            overall = count as f64 / seconds,
            note = if phase.note.is_empty() {
                String::new()
            } else {
                format!(" [page: {}]", phase.note)
            },
            rate = wire_total as f64 / seconds / 1e6,
            qemu = cpu.qemu,
            busy = cpu.linux_busy,
            harness = cpu.harness,
            processes = processes.join(", "),
        ));
    }
    lines.insert(0, format!("scale {scale}: Claude Desktop window and the stand-in conversation window; timings median/p95"));
    lines
}

/// Every frame, joined, for looking closer.
pub fn frames_csv(host: &Host, phases: &[Phase], log: &str) -> String {
    let log = parse(log);
    let joined = join(host, &log);
    let origin = phases
        .first()
        .map_or_else(Instant::now, |phase| phase.start);
    let mut csv = String::from(
        "phase,window,serial,arrived_ms,host_gap_ms,guest_cycle_ms,transport_ms,wire,raw,area,full,rects,decode_ms,app_ms,compose_ms,encode_ms,write_ms,commits\n",
    );
    for (index, frame) in joined.iter().enumerate() {
        let phase = phases
            .iter()
            .find(|phase| (phase.first_frame..phase.last_frame).contains(&index))
            .map_or("between", |phase| phase.name.as_str());
        let guest = frame.guest.unwrap_or_default();
        let option =
            |value: Option<f64>| value.map_or(String::new(), |value| format!("{value:.3}"));
        csv.push_str(&format!(
            "{phase},{},{},{:.3},{},{},{},{},{},{},{},{},{:.3},{},{:.3},{:.3},{:.3},{}\n",
            frame.host.id,
            frame.host.serial,
            frame
                .host
                .arrived
                .saturating_duration_since(origin)
                .as_secs_f64()
                * 1000.0,
            option(frame.host_gap_ms),
            option(frame.guest_cycle_ms),
            option(frame.transport_ms()),
            frame.host.wire,
            guest.raw,
            frame.host.area,
            frame.host.full,
            frame.host.rects,
            frame.host.decode.as_secs_f64() * 1000.0,
            option(guest.app_us.map(ms)),
            ms(guest.compose_us),
            ms(guest.encode_us),
            ms(guest.write_us),
            guest.commits,
        ));
    }
    csv
}

/// `[u32 width][u32 height][u32 rects]` then `x y width height len` per rectangle, then the
/// payload, all little-endian: frames for replaying through the page's decoder.
pub fn save_capture(path: &Path, captured: &Captured) -> anyhow::Result<()> {
    let mut bytes = Vec::with_capacity(captured.payload.len() + 64);
    for word in [
        captured.width,
        captured.height,
        u32::try_from(captured.rects.len())?,
    ] {
        bytes.extend_from_slice(&word.to_le_bytes());
    }
    for rect in &captured.rects {
        for word in [rect.x, rect.y, rect.width, rect.height, rect.len] {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
    }
    bytes.extend_from_slice(&captured.payload);
    std::fs::write(path, bytes)?;
    Ok(())
}

/// What sending a scroll as "move these rows, then the new strip" would cost, from consecutive
/// captured frames of one rectangle: the shift that matches the most rows and the LZ4 size of
/// the rows it leaves.
pub fn scroll_copy(frames: &[Captured]) -> Option<String> {
    let mut saved = Vec::new();
    let mut previous: Option<(cm_desktop_wire::FrameRect, Vec<u8>)> = None;
    for frame in frames {
        let [rect] = frame.rects.as_slice() else {
            previous = None;
            continue;
        };
        let pixels = cm_desktop_wire::unpack_rect(&frame.payload, rect.width, rect.height).ok()?;
        if let Some((before, old)) = previous.as_ref().filter(|(before, _)| {
            (before.x, before.y, before.width, before.height)
                == (rect.x, rect.y, rect.width, rect.height)
        }) {
            let row = before.width as usize * 4;
            let rows = before.height as usize;
            let hash = |bytes: &[u8]| {
                use std::hash::{Hash, Hasher};
                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                bytes.hash(&mut hasher);
                hasher.finish()
            };
            let old_rows: Vec<u64> = old.chunks(row).map(hash).collect();
            let new_rows: Vec<u64> = pixels.chunks(row).map(hash).collect();
            let (mut best_shift, mut best_matches) = (0i64, 0usize);
            for shift in -(rows as i64 / 2)..=(rows as i64 / 2) {
                let matches = (0..rows)
                    .filter(|&index| {
                        let from = index as i64 + shift;
                        (0..rows as i64).contains(&from)
                            && new_rows[index] == old_rows[from as usize]
                    })
                    .count();
                if matches > best_matches {
                    (best_shift, best_matches) = (shift, matches);
                }
            }
            let fresh: Vec<u8> = (0..rows)
                .filter(|&index| {
                    let from = index as i64 + best_shift;
                    !((0..rows as i64).contains(&from)
                        && new_rows[index] == old_rows[from as usize])
                })
                .flat_map(|index| pixels[index * row..(index + 1) * row].to_vec())
                .collect();
            let strip = cm_desktop_wire::pack_rect(&fresh).len();
            saved.push((best_shift, rows - best_matches, frame.payload.len(), strip));
        }
        previous = Some((*rect, pixels));
    }
    if saved.is_empty() {
        return None;
    }
    let sent: usize = saved.iter().map(|(_, _, sent, _)| sent).sum();
    let strips: usize = saved.iter().map(|(_, _, _, strip)| strip).sum();
    let shifts: Vec<String> = saved
        .iter()
        .take(6)
        .map(|(shift, fresh, _, _)| format!("{shift:+} rows, {fresh} new"))
        .collect();
    Some(format!(
        "{} frame pairs: LZ4 of the whole damage {} KiB/frame vs moved rows + new strip {} KiB/frame ({:.0}% less); e.g. {}",
        saved.len(),
        sent / saved.len() / 1024,
        strips / saved.len() / 1024,
        100.0 - strips as f64 * 100.0 / sent.max(1) as f64,
        shifts.join("; ")
    ))
}
