//! Model-based test of the file path (timeline, queue, encoder, temp file, publish), served to
//! tear (https://github.com/anomalyco/tear).
//!
//! The real [`Pipeline`] writes real GIFs into a real temporary folder from synthetic frames.
//! Only two things are made explicit inputs: the clock (each frame and Stop carry their instant)
//! and the encoder thread's progress, through a [`Gate`]: the encoder takes a frame from the queue
//! only on a `drain` step, so a full queue is something tear chooses instead of a race.
//! Write failures are real too: an exclusive byte-range lock on the `.part` file makes the
//! encoder's writes fail, and removing the folder makes publishing fail.
//!
//! ```sh
//! cargo build --example tear_pipeline
//! tear test --host target/debug/examples/tear_pipeline.exe --runs 500
//! ```

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use grif::encoder::{Gate, RgbaFrame, Step};
use grif::output::Stamp;
use grif::pipeline::{Finished, Pipeline, PipelineConfig};
use serde::{Deserialize, Serialize};
use tear_host::{
    Choice, Failure, GenDesc, Host, HostCtx, Hosts, Test, TestInfo, World, g, serve_tests,
};

const HOST: &str = "grif";
/// High-entropy changes overflow the encoder's 8 KiB buffer and exercise write failures.
/// An unchanged image may emit only a small transparent hold.
const W: u32 = 224;
const H: u32 = 160;
const FRAME_BYTES: usize = (W * H * 4) as usize;
/// Longest recording the settings allow (`max_duration_secs` is at most 600).
const MAX_MS: u64 = 600_000;
/// A push slower than this is treated as blocked (the watchdog then opens the gate).
const PUSH_LIMIT: Duration = Duration::from_secs(1);
/// Every session of a trial gets the same second, so their names collide.
const STAMP: Stamp = Stamp {
    year: 2026,
    month: 12,
    day: 11,
    hour: 10,
    minute: 20,
    second: 30,
};
/// Well-separated colors; content `k` is a fixed pattern of them shifted by `k`.
const PALETTE: [[u8; 3]; 4] = [[0, 0, 0], [255, 255, 255], [230, 30, 30], [30, 60, 230]];
const CONTENTS: u8 = 4;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Action {
    /// A new recording in the same folder (the next unique id).
    Start {
        fps: u32,
        budget: usize,
        max_frames: usize,
    },
    /// A frame arrives `dt_ms` after the previous one (equal content = a duplicate).
    Frame {
        content: u8,
        dt_ms: u64,
    },
    /// The encoder takes one frame from the queue, if there is one.
    Drain,
    /// Stop `dt_ms` after the last frame: finish and publish.
    Stop {
        dt_ms: u64,
    },
    /// Cancel: the pipeline is dropped.
    Cancel,
    /// Another process takes an exclusive lock on the `.part` file: writes to it fail.
    Lock,
    Unlock,
    /// The output folder is deleted with everything in it.
    RemoveDir,
    /// The user already has an entry with candidate name `n` (1 = `base.gif`, n = `base-n.gif`).
    Squat {
        n: u32,
        dir: bool,
    },
}

/// One entry of the folder, as the test expects or finds it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
enum Entry {
    File(Vec<u8>),
    Dir,
}

/// The recording being made.
struct Live {
    pipeline: Pipeline,
    cfg: PipelineConfig,
    now_ms: u64,
    last_push_ms: Option<u64>,
    /// Contents pushed, consecutive repeats collapsed.
    contents: Vec<u8>,
    /// Why finishing must fail, once something made it so.
    doomed: Option<&'static str>,
    /// Frames encoded since the last push: all were in the queue right after that push.
    drained_since_push: usize,
}

/// A decoded GIF frame: its delay in centiseconds and the content it shows, if recognized.
type Shown = (u16, Option<u8>);

/// What the last Stop produced, checked by `check` until the next Start.
struct Outcome {
    result: Result<Finished, String>,
    doomed: Option<&'static str>,
    stop_ms: u64,
    last_push_ms: Option<u64>,
    contents: Vec<u8>,
    /// Names in the folder just before publishing.
    taken: BTreeSet<String>,
    /// The published GIF, decoded right after Stop (the folder may be removed later).
    decoded: Option<Result<Vec<Shown>, String>>,
}

struct Rig {
    dir: PathBuf,
    gate: Arc<Gate>,
    unique: u64,
    live: Option<Live>,
    lock: Option<File>,
    /// Everything the folder must hold besides the live `.part`: user entries and our GIFs.
    expected: BTreeMap<String, Entry>,
    outcome: Option<Outcome>,
    /// The slowest push of the trial and when it happened.
    blocked: Option<(Duration, usize)>,
    steps: usize,
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.lock.take();
        self.live.take();
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// A fixed noise of palette indices (splitmix64), which LZW can't shrink much.
fn pattern(x: u32, y: u32) -> usize {
    let mut z = (u64::from(y) << 32 | u64::from(x)).wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    ((z ^ (z >> 31)) % PALETTE.len() as u64) as usize
}

fn frame(content: u8) -> RgbaFrame {
    let mut data = Vec::with_capacity(FRAME_BYTES);
    for y in 0..H {
        for x in 0..W {
            let [r, g, b] = PALETTE[(pattern(x, y) + usize::from(content)) % PALETTE.len()];
            data.extend_from_slice(&[r, g, b, 255]);
        }
    }
    RgbaFrame {
        width: W,
        height: H,
        data,
    }
}

/// Which content a decoded frame shows, if every pixel matches one.
fn identify(rgba: &[u8]) -> Option<u8> {
    let nearest = |px: &[u8]| {
        PALETTE
            .iter()
            .position(|c| (0..3).all(|k| (i32::from(px[k]) - i32::from(c[k])).abs() <= 48))
    };
    let first = nearest(&rgba[..4])?;
    let content = (first + PALETTE.len() - pattern(0, 0)) % PALETTE.len();
    let all = (0..H).all(|y| {
        (0..W).all(|x| {
            let i = ((y * W + x) * 4) as usize;
            nearest(&rgba[i..i + 4]) == Some((pattern(x, y) + content) % PALETTE.len())
        })
    });
    all.then_some(content as u8)
}

fn round_cs(ms: u64) -> u64 {
    (ms + 5) / 10
}

fn candidate(n: u32) -> String {
    let base = STAMP.base_name();
    if n == 1 {
        format!("{base}.gif")
    } else {
        format!("{base}-{n}.gif")
    }
}

/// The folder's entry names, and whether each is a directory.
fn list(dir: &Path) -> Result<BTreeMap<String, bool>, String> {
    let mut out = BTreeMap::new();
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(out),
        Err(e) => return Err(format!("reading {}: {e}", dir.display())),
    };
    for e in entries {
        let e = e.map_err(|e| e.to_string())?;
        let is_dir = e.file_type().map_err(|e| e.to_string())?.is_dir();
        out.insert(e.file_name().to_string_lossy().into_owned(), is_dir);
    }
    Ok(out)
}

/// The entry at `path`, read only when the test expects it (a locked `.part` can't be read).
fn read_entry(path: &Path, is_dir: bool) -> Result<Entry, String> {
    if is_dir {
        Ok(Entry::Dir)
    } else {
        fs::read(path)
            .map(Entry::File)
            .map_err(|e| format!("reading {}: {e}", path.display()))
    }
}

fn env_err(e: impl std::fmt::Display) -> Failure {
    Failure::assert("environment", e.to_string())
}

/// Pushes with a watchdog: if the push blocks, the gate is opened so the encoder drains the
/// queue and the push can return, and the test sees how long it took.
fn timed_push(
    live: &mut Live,
    gate: &Arc<Gate>,
    f: RgbaFrame,
    t: Duration,
) -> (Result<(), String>, Duration) {
    let (done, wait) = mpsc::channel::<()>();
    let watchdog_gate = gate.clone();
    let watchdog = std::thread::spawn(move || {
        if let Err(mpsc::RecvTimeoutError::Timeout) = wait.recv_timeout(PUSH_LIMIT) {
            watchdog_gate.open();
        }
    });
    let t0 = Instant::now();
    let result = live.pipeline.push(f, t);
    let took = t0.elapsed();
    drop(done);
    let _ = watchdog.join();
    (result, took)
}

impl Rig {
    fn act(&mut self, action: Action) -> Result<String, Failure> {
        self.steps += 1;
        match action {
            Action::Start {
                fps,
                budget,
                max_frames,
            } => {
                if self.live.is_some() {
                    return Err(no("already recording"));
                }
                self.outcome = None;
                self.unique += 1;
                self.gate = Gate::new();
                let mut cfg = PipelineConfig::new(W, H, fps);
                cfg.queue_budget = budget;
                cfg.queue_max_frames = max_frames;
                let pipeline =
                    Pipeline::with_gate(&self.dir, self.unique, cfg, Some(self.gate.clone()))
                        .map_err(env_err)?;
                self.live = Some(Live {
                    pipeline,
                    cfg,
                    now_ms: 0,
                    last_push_ms: None,
                    contents: Vec::new(),
                    doomed: None,
                    drained_since_push: 0,
                });
                Ok(format!("session {}", self.unique))
            }
            Action::Frame { content, dt_ms } => {
                let live = self.live.as_mut().ok_or_else(|| no("not recording"))?;
                live.now_ms += dt_ms;
                let t = Duration::from_millis(live.now_ms);
                let (result, took) = timed_push(live, &self.gate, frame(content), t);
                if self.blocked.is_none_or(|(d, _)| took > d) {
                    self.blocked = Some((took, self.steps));
                }
                live.last_push_ms = Some(live.now_ms);
                live.drained_since_push = 0;
                if live.contents.last() != Some(&content) {
                    live.contents.push(content);
                }
                match result {
                    Ok(()) => Ok(format!("pushed {content} at {} ms", live.now_ms)),
                    Err(e) => {
                        live.doomed.get_or_insert("a push failed");
                        Ok(format!("push failed: {e}"))
                    }
                }
            }
            Action::Drain => {
                let live = self.live.as_mut().ok_or_else(|| no("not recording"))?;
                let step = self.gate.step();
                match step {
                    Step::Encoded => live.drained_since_push += 1,
                    Step::Empty => {}
                    Step::Stopped => {
                        live.doomed.get_or_insert("the encoder stopped");
                    }
                }
                Ok(format!("{step:?}"))
            }
            Action::Stop { dt_ms } => {
                let mut live = self.live.take().ok_or_else(|| no("not recording"))?;
                let stop_ms = live.now_ms + dt_ms;
                if live.contents.is_empty() {
                    live.doomed.get_or_insert("no frames");
                }
                if self.lock.is_some() {
                    live.doomed.get_or_insert("the file is locked");
                }
                let taken = list(&self.dir)
                    .map_err(env_err)?
                    .into_keys()
                    .collect::<BTreeSet<_>>();
                let result = live.pipeline.finish(Duration::from_millis(stop_ms), STAMP);
                self.lock.take();
                let reply = match &result {
                    Ok(f) => {
                        let name = f.path.file_name().unwrap().to_string_lossy().into_owned();
                        // From now on it is a file the folder must keep as it is. A user entry
                        // already under that name stays expected, so overwriting it is caught.
                        if let Ok(bytes) = fs::read(&f.path) {
                            self.expected
                                .entry(name.clone())
                                .or_insert(Entry::File(bytes));
                        }
                        format!("saved {name}")
                    }
                    Err(e) => format!("failed: {e}"),
                };
                let decoded = result.as_ref().ok().map(|f| decode(&f.path));
                self.outcome = Some(Outcome {
                    decoded,
                    result,
                    doomed: live.doomed,
                    stop_ms,
                    last_push_ms: live.last_push_ms,
                    contents: live.contents,
                    taken,
                });
                Ok(reply)
            }
            Action::Cancel => {
                let live = self.live.take().ok_or_else(|| no("not recording"))?;
                drop(live);
                self.lock.take();
                Ok("cancelled".into())
            }
            Action::Lock => {
                let live = self.live.as_ref().ok_or_else(|| no("not recording"))?;
                let path = live
                    .pipeline
                    .temp_path()
                    .ok_or_else(|| no("no temp file"))?;
                let file = OpenOptions::new().write(true).open(path).map_err(env_err)?;
                file.lock().map_err(env_err)?;
                self.lock = Some(file);
                Ok("locked".into())
            }
            Action::Unlock => {
                self.lock.take().ok_or_else(|| no("not locked"))?;
                Ok("unlocked".into())
            }
            Action::RemoveDir => {
                self.lock.take();
                fs::remove_dir_all(&self.dir).map_err(env_err)?;
                self.expected.clear();
                if let Some(live) = self.live.as_mut() {
                    live.doomed.get_or_insert("the folder was removed");
                }
                Ok("folder removed".into())
            }
            Action::Squat { n, dir } => {
                let name = candidate(n);
                let path = self.dir.join(&name);
                fs::create_dir_all(&self.dir).map_err(env_err)?;
                let entry = if dir {
                    fs::create_dir(&path).map_err(env_err)?;
                    Entry::Dir
                } else {
                    let bytes = format!("user file {}", self.steps).into_bytes();
                    fs::write(&path, &bytes).map_err(env_err)?;
                    Entry::File(bytes)
                };
                self.expected.insert(name.clone(), entry);
                Ok(format!("squatted {name}"))
            }
        }
    }
}

/// The trial at rest, for tear's recordings and viewer.
#[derive(Serialize)]
struct Snapshot {
    recording: Option<u64>,
    now_ms: Option<u64>,
    contents: Vec<u8>,
    doomed: Option<&'static str>,
    locked: bool,
    files: Vec<String>,
    outcome: Option<String>,
}

static TRIAL: AtomicU64 = AtomicU64::new(0);

struct PipelineHost;

impl Host for PipelineHost {
    type App = Rig;
    type Action = Action;
    type Reply = String;
    type Snap = Snapshot;

    fn open(&self, ctx: &HostCtx) -> Result<Rig, Failure> {
        let dir = std::env::temp_dir().join(format!(
            "grif-tear-pipeline-{}-{}-{}",
            std::process::id(),
            ctx.seed,
            TRIAL.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).map_err(env_err)?;
        Ok(Rig {
            dir,
            gate: Gate::new(),
            unique: 0,
            live: None,
            lock: None,
            expected: BTreeMap::new(),
            outcome: None,
            blocked: None,
            steps: 0,
        })
    }

    fn act(&self, rig: &mut Rig, action: Action, _: &HostCtx) -> Result<String, Failure> {
        rig.act(action)
    }

    fn observe(&self, rig: &Rig, _: &HostCtx) -> Option<Snapshot> {
        let live = rig.live.as_ref();
        Some(Snapshot {
            recording: live.map(|_| rig.unique),
            now_ms: live.map(|l| l.now_ms),
            contents: live.map(|l| l.contents.clone()).unwrap_or_default(),
            doomed: live.and_then(|l| l.doomed),
            locked: rig.lock.is_some(),
            files: list(&rig.dir)
                .map(|m| m.into_keys().collect())
                .unwrap_or_default(),
            outcome: rig.outcome.as_ref().map(|o| match &o.result {
                Ok(f) => format!("saved {}", f.path.display()),
                Err(e) => format!("failed: {e}"),
            }),
        })
    }

    fn close(&self, rig: Rig, _: &HostCtx) {
        drop(rig);
    }
}

fn no(why: &str) -> Failure {
    Failure::assert("choice", why)
}

fn fail(name: &str, message: String) -> Result<(), Failure> {
    Err(Failure::assert(name, message))
}

/// Milliseconds until the next event, at most `room`: fast (coalesced), ordinary, or a long
/// static stretch.
fn dt_gen(room: u64) -> GenDesc {
    let room = room as i64;
    let mut of = vec![(6, g::int(0, room.min(40)))];
    if room > 40 {
        of.push((6, g::int(41, room.min(400))));
    }
    if room > 400 {
        of.push((1, g::int(401, room.min(120_000))));
    }
    g::frequency(of)
}

struct PipelineTest;

impl Test for PipelineTest {
    type State = ();
    type Action = Action;

    fn info(&self) -> TestInfo {
        TestInfo {
            id: "pipeline".to_owned(),
            description: Some(
                "File path: frames, full queue, stop, cancel, write failures and name clashes"
                    .to_owned(),
            ),
            max_steps: Some(40),
            bug: None,
            services: None,
            hosts: vec![HOST.to_owned()],
            concurrency: None,
            allow_pending: None,
            processes: None,
        }
    }

    fn hosts(&self) -> Hosts {
        Hosts::new().host(HOST, PipelineHost)
    }

    fn state(&self) {}

    fn choices(&self, w: &World<'_, ()>) -> Vec<Choice<Action>> {
        let rig = w.app::<Rig>(HOST);
        let mut out = Vec::new();
        let taken = list(&rig.dir).unwrap_or_default();
        for n in 1..=3 {
            if !taken.contains_key(&candidate(n)) {
                out.push(Choice::exact(Action::Squat { n, dir: false }));
                out.push(Choice::exact(Action::Squat { n, dir: true }));
            }
        }
        if !taken.is_empty() {
            out.push(Choice::exact(Action::RemoveDir));
        }
        let Some(live) = &rig.live else {
            out.push(
                Choice::generated(
                    "start",
                    g::object([
                        ("kind", g::constant("start")),
                        ("fps", g::element([5u32, 15, 30, 50])),
                        ("budget", g::int(0, 4 * FRAME_BYTES as i64 + 100)),
                        ("max_frames", g::int(0, 3)),
                    ]),
                )
                .weight(8),
            );
            return out;
        };
        let room = MAX_MS - live.now_ms;
        out.push(
            Choice::generated(
                "frame",
                g::object([
                    ("kind", g::constant("frame")),
                    ("content", g::int(0, i64::from(CONTENTS) - 1)),
                    ("dt_ms", dt_gen(room)),
                ]),
            )
            .weight(12),
        );
        out.push(Choice::exact(Action::Drain).weight(5));
        out.push(
            Choice::generated(
                "stop",
                g::object([("kind", g::constant("stop")), ("dt_ms", dt_gen(room))]),
            )
            .weight(2),
        );
        out.push(Choice::exact(Action::Cancel));
        if rig.lock.is_some() {
            out.push(Choice::exact(Action::Unlock).weight(2));
        } else if live.pipeline.temp_path().is_some_and(Path::exists) {
            out.push(Choice::exact(Action::Lock));
        }
        out
    }

    fn act(&self, w: &mut World<'_, ()>, action: Action) -> Result<(), Failure> {
        w.send(HOST, action);
        Ok(())
    }

    fn check(&self, w: &World<'_, ()>) -> Result<(), Failure> {
        let rig = w.app::<Rig>(HOST);

        if let Some((took, step)) = rig.blocked
            && took >= PUSH_LIMIT
        {
            return fail(
                "push-blocked",
                format!("a push at step {step} took {took:?}"),
            );
        }

        // The folder holds what the user put there, the GIFs we published, and at most the
        // live recording's temp file: nothing overwritten, no leftovers.
        let found = list(&rig.dir).map_err(env_err)?;
        for (name, want) in &rig.expected {
            let Some(&is_dir) = found.get(name) else {
                return fail("entry-lost", format!("{name} disappeared"));
            };
            if read_entry(&rig.dir.join(name), is_dir).map_err(env_err)? != *want {
                return fail("entry-overwritten", format!("{name} was changed"));
            }
        }
        let live_part = rig
            .live
            .as_ref()
            .and_then(|l| l.pipeline.temp_path())
            .and_then(Path::file_name)
            .map(|n| n.to_string_lossy().into_owned());
        for name in found.keys() {
            if rig.expected.contains_key(name) || live_part.as_ref() == Some(name) {
                continue;
            }
            let what = if name.ends_with(".part") {
                "leftover-part"
            } else {
                "stray-entry"
            };
            return fail(what, format!("unexpected {name} in the folder"));
        }

        if let Some(live) = &rig.live {
            let cfg = &live.cfg;
            let n = live.drained_since_push;
            let frames_ok = n <= cfg.queue_max_frames.max(1);
            let bytes_ok = n <= 1 || n * FRAME_BYTES <= cfg.queue_budget;
            if !frames_ok || !bytes_ok {
                return fail(
                    "queue-over-budget",
                    format!(
                        "{n} frames of {FRAME_BYTES} B were queued at once (budget {} B, max {} frames)",
                        cfg.queue_budget, cfg.queue_max_frames
                    ),
                );
            }
        }

        if let Some(o) = &rig.outcome {
            check_outcome(o)?;
        }
        Ok(())
    }
}

fn check_outcome(o: &Outcome) -> Result<(), Failure> {
    let f = match (&o.result, o.doomed) {
        (Err(_), Some(_)) => return Ok(()),
        (Ok(f), Some(why)) => {
            return fail(
                "published-despite-failure",
                format!("{} was published although {why}", f.path.display()),
            );
        }
        (Err(e), None) => return fail("unexpected-failure", format!("finish failed: {e}")),
        (Ok(f), None) => f,
    };

    let name = f.path.file_name().unwrap().to_string_lossy().into_owned();
    let n = (1..10_000).find(|&n| candidate(n) == name);
    let Some(n) = n else {
        return fail("name", format!("{name} is not a GIF name for the stamp"));
    };
    if o.taken.contains(&name) {
        return fail("name", format!("{name} already existed"));
    }
    if let Some(free) = (1..n).find(|&k| !o.taken.contains(&candidate(k))) {
        return fail(
            "name",
            format!("{name} chosen while {} was free", candidate(free)),
        );
    }

    let frames = match &o.decoded {
        Some(Ok(frames)) => frames,
        Some(Err(e)) => return fail("gif-invalid", e.clone()),
        None => return fail("gif-invalid", "not decoded".into()),
    };
    let total: u64 = frames.iter().map(|(d, _)| u64::from(*d)).sum();
    if frames.len() as u64 != f.stats.frames || total != f.stats.total_cs {
        return fail(
            "stats-mismatch",
            format!(
                "decoded {} frames / {total} cs, stats say {} / {}",
                frames.len(),
                f.stats.frames,
                f.stats.total_cs
            ),
        );
    }
    if let Some(d) = frames.iter().map(|(d, _)| *d).find(|&d| d < 2) {
        return fail("short-delay", format!("a frame lasts {d} cs"));
    }
    let stop = round_cs(o.stop_ms);
    let last_push = round_cs(o.last_push_ms.unwrap_or(0));
    let exact = stop >= last_push + 2;
    if total < stop || total > stop + 2 || (exact && total != stop) {
        return fail(
            "duration",
            format!(
                "the GIF lasts {total} cs, stop was at {stop} cs (last frame at {last_push} cs)"
            ),
        );
    }
    let mut shown = Vec::with_capacity(frames.len());
    for (i, (_, content)) in frames.iter().enumerate() {
        match content {
            Some(c) => shown.push(*c),
            None => return fail("content", format!("frame {i} shows no pushed content")),
        }
    }
    let mut pushed = o.contents.iter();
    if !shown.iter().all(|c| pushed.any(|p| p == c)) {
        return fail(
            "content-order",
            format!(
                "shown {shown:?} is not in the order pushed {:?}",
                o.contents
            ),
        );
    }
    if shown.last() != o.contents.last() {
        return fail(
            "final-content",
            format!(
                "the GIF ends on {:?}, the last frame pushed was {:?}",
                shown.last(),
                o.contents.last()
            ),
        );
    }
    Ok(())
}

/// Each frame's delay and content.
fn decode(path: &Path) -> Result<Vec<Shown>, String> {
    let mut opts = gif::DecodeOptions::new();
    opts.set_color_output(gif::ColorOutput::RGBA);
    opts.check_frame_consistency(true);
    let file = File::open(path).map_err(|e| e.to_string())?;
    let mut d = opts.read_info(file).map_err(|e| e.to_string())?;
    if (d.width(), d.height()) != (W as u16, H as u16) {
        return Err(format!("{}×{}", d.width(), d.height()));
    }
    let mut out = Vec::new();
    let mut canvas = vec![0u8; FRAME_BYTES];
    while let Some(f) = d.read_next_frame().map_err(|e| e.to_string())? {
        if f.dispose != gif::DisposalMethod::Keep {
            return Err(format!("unexpected frame disposal at {}", out.len()));
        }
        for y in 0..usize::from(f.height) {
            for x in 0..usize::from(f.width) {
                let src = (y * usize::from(f.width) + x) * 4;
                if f.buffer[src + 3] != 0 {
                    let dst = ((y + usize::from(f.top)) * W as usize + x + usize::from(f.left)) * 4;
                    canvas[dst..dst + 4].copy_from_slice(&f.buffer[src..src + 4]);
                }
            }
        }
        if out.is_empty() && canvas.as_chunks::<4>().0.iter().any(|p| p[3] != 255) {
            return Err("first frame does not cover the canvas".into());
        }
        out.push((f.delay, identify(&canvas)));
    }
    if out.is_empty() {
        return Err("no frames".into());
    }
    Ok(out)
}

fn main() {
    let tests: Vec<Box<dyn tear_host::ErasedTest>> = vec![Box::new(PipelineTest)];
    if let Err(err) = serve_tests(tests) {
        eprintln!("tear_pipeline host error: {err}");
        std::process::exit(1);
    }
}
