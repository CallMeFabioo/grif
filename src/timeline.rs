//! Recording timeline: turns timestamped frames into GIF frames with duration.
//!
//! - A frame stays pending until its duration is known (arrival of the next or stop).
//! - Durations derive from absolute boundaries in centiseconds (`round(end) - round(start)`),
//!   so rounding does not accumulate error over the recording.
//! - Frames arriving before the minimum interval replace the pending content
//!   without moving its start: the GIF always shows the most recent content and total time is preserved.
//! - The first frame starts at zero and the last lasts until the stop instant,
//!   including on a static screen (no new frames).

use std::time::Duration;

/// Browsers treat 0-1 cs delays as 10 cs; 2 cs is the smallest delay respected.
pub const MIN_DELAY_CS: u64 = 2;

/// A frame ready to encode, with its duration in centiseconds.
#[derive(Debug, PartialEq)]
pub struct Timed<F> {
    pub frame: F,
    pub delay_cs: u16,
    /// Start in centiseconds from the beginning of the recording (to return with [`Timeline::reclaim`]).
    pub start_cs: u64,
}

#[derive(Debug)]
pub struct Timeline<F> {
    min_interval_cs: u64,
    pending: Option<(F, u64)>,
    /// Frames whose content was replaced by newer content (coalesced).
    pub coalesced: u64,
}

fn to_cs(t: Duration) -> u64 {
    // Rounds to the nearest centisecond.
    ((t.as_micros() + 5_000) / 10_000) as u64
}

impl<F> Timeline<F> {
    /// `fps` defines the minimum interval between emitted frames.
    pub fn new(fps: u32) -> Self {
        let fps = u64::from(fps.clamp(1, 50));
        let min_interval_cs = (100 / fps).max(MIN_DELAY_CS);
        Self {
            min_interval_cs,
            pending: None,
            coalesced: 0,
        }
    }

    /// Receives a frame with time `t` relative to the start of the recording.
    /// Returns the previous frame, already with duration, when it completes.
    pub fn push(&mut self, frame: F, t: Duration) -> Option<Timed<F>> {
        let now = to_cs(t);
        match self.pending.take() {
            None => {
                self.pending = Some((frame, 0));
                None
            }
            Some((old, start)) => {
                if now < start + self.min_interval_cs {
                    self.coalesced += 1;
                    self.pending = Some((frame, start));
                    None
                } else {
                    self.pending = Some((frame, now));
                    Some(timed(old, start, now))
                }
            }
        }
    }

    /// True if `frame` is identical to the pending one: it can be ignored without losing time,
    /// since the pending one keeps holding until the next change.
    pub fn same_as_pending(&self, frame: &F) -> bool
    where
        F: PartialEq,
    {
        self.pending.as_ref().is_some_and(|(p, _)| p == frame)
    }

    /// Returns an emitted frame that could not be delivered (full queue): the current pending
    /// starts where it started, preserving total duration.
    pub fn reclaim(&mut self, emitted: Timed<F>) {
        self.coalesced += 1;
        if let Some((_, start)) = self.pending.as_mut() {
            *start = emitted.start_cs;
        }
    }

    /// Finishes at instant `stop`: the pending lasts until then (minimum of [`MIN_DELAY_CS`]).
    pub fn finish(self, stop: Duration) -> Option<Timed<F>> {
        let (frame, start) = self.pending?;
        let end = to_cs(stop).max(start + MIN_DELAY_CS);
        Some(timed(frame, start, end))
    }
}

fn timed<F>(frame: F, start: u64, end: u64) -> Timed<F> {
    Timed {
        frame,
        delay_cs: (end - start).min(u64::from(u16::MAX)) as u16,
        start_cs: start,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(v: u64) -> Duration {
        Duration::from_millis(v)
    }

    fn run(fps: u32, frames: &[u64], stop: u64) -> Vec<(u32, u16)> {
        let mut tl = Timeline::new(fps);
        let mut out = Vec::new();
        for (i, &t) in frames.iter().enumerate() {
            if let Some(d) = tl.push(i as u32, ms(t)) {
                out.push((d.frame, d.delay_cs));
            }
        }
        if let Some(d) = tl.finish(ms(stop)) {
            out.push((d.frame, d.delay_cs));
        }
        out
    }

    fn total(v: &[(u32, u16)]) -> u64 {
        v.iter().map(|x| u64::from(x.1)).sum()
    }

    #[test]
    fn static_screen_lasts_until_stop() {
        // A single frame and 2.5 s without changes: the GIF lasts 2.5 s.
        let out = run(15, &[30], 2500);
        assert_eq!(out, vec![(0, 250)]);
    }

    #[test]
    fn first_frame_starts_at_zero_and_last_extends_to_stop() {
        let out = run(15, &[40, 500, 1000], 3000);
        assert_eq!(out, vec![(0, 50), (1, 50), (2, 200)]);
        assert_eq!(total(&out), 300);
    }

    #[test]
    fn irregular_timestamps_do_not_accumulate_rounding_error() {
        // 1000 frames every 66.6 ms.
        let frames: Vec<u64> = (0..1000).map(|i| i * 666 / 10).collect();
        let stop = 1000 * 666 / 10;
        let out = run(15, &frames, stop);
        assert_eq!(total(&out), (stop + 5) / 10);
        assert!(out.iter().all(|f| f.1 == 6 || f.1 == 7));
    }

    #[test]
    fn fast_frames_are_coalesced_to_show_the_latest_content() {
        // 60 Hz with a 15 fps limit: total duration is preserved
        // and the final content (last frame) appears.
        let frames: Vec<u64> = (0..60).map(|i| i * 1000 / 60).collect();
        let out = run(15, &frames, 1000);
        assert_eq!(total(&out), 100);
        assert_eq!(out.last().unwrap().0, 59);
        assert!(out.len() <= 16, "at most ~15 fps: {}", out.len());
        assert!(out.iter().all(|f| u64::from(f.1) >= MIN_DELAY_CS));
    }

    #[test]
    fn immediate_stop_still_produces_a_valid_frame() {
        let out = run(15, &[0], 0);
        assert_eq!(out, vec![(0, MIN_DELAY_CS as u16)]);
        assert_eq!(run(15, &[], 1000), vec![]);
    }

    #[test]
    fn frame_returned_from_full_queue_extends_the_pending_frame() {
        let mut tl = Timeline::new(15);
        assert!(tl.push("a", ms(0)).is_none());
        let a = tl.push("b", ms(100)).unwrap();
        assert_eq!(a.delay_cs, 10);
        tl.reclaim(a);
        let b = tl.push("c", ms(300)).unwrap();
        assert_eq!((b.frame, b.start_cs, b.delay_cs), ("b", 0, 30));
        let c = tl.finish(ms(400)).unwrap();
        assert_eq!((c.frame, c.delay_cs), ("c", 10));
        assert_eq!(tl_coalesced_example(), 1);
    }

    #[test]
    fn identical_frame_to_pending_frame_is_detected() {
        let mut tl = Timeline::new(15);
        assert!(!tl.same_as_pending(&1));
        tl.push(1, ms(0));
        assert!(tl.same_as_pending(&1));
        assert!(!tl.same_as_pending(&2));
    }

    fn tl_coalesced_example() -> u64 {
        let mut tl = Timeline::new(15);
        tl.push(1, ms(0));
        let e = tl.push(2, ms(200)).unwrap();
        tl.reclaim(e);
        tl.coalesced
    }
}
