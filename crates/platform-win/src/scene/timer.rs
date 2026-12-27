//! Non-blocking Direct3D 11 GPU frame timer backed by a small ring of timestamp queries.
//!
//! Each ring slot holds one `D3D11_QUERY_TIMESTAMP_DISJOINT` query and two `D3D11_QUERY_TIMESTAMP`
//! queries (`start` and `end`). Slots are polled on later frames with
//! `D3D11_ASYNC_GETDATA_DONOTFLUSH`: pending slots are skipped (never waited on), and disjoint or
//! invalid frames are dropped. Ring bookkeeping and tick-to-nanosecond conversion stay pure so they
//! run under `cargo test` on every host.

/// Number of in-flight GPU frame timer query sets kept in the ring.
pub const TIMER_RING: usize = 4;

/// Raw Win32 `S_OK` / `S_FALSE` HRESULTs mirrored here for host-tested `GetData` classification.
pub const HRESULT_S_OK: i32 = 0;
pub const HRESULT_S_FALSE: i32 = 1;

/// Outcome of polling an `ID3D11Query` via `ID3D11DeviceContext::GetData(..., DONOTFLUSH)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueryPoll<T> {
    Ready(T),
    Pending,
    Error(i32),
}

/// Classifies a raw `ID3D11DeviceContext::GetData` HRESULT (`S_OK` ready, `S_FALSE` pending).
pub fn classify_get_data<T>(hr: i32, value: T) -> QueryPoll<T> {
    if hr == HRESULT_S_OK {
        QueryPoll::Ready(value)
    } else if hr == HRESULT_S_FALSE {
        QueryPoll::Pending
    } else {
        QueryPoll::Error(hr)
    }
}

/// Raw timestamp query triplet read back from one completed ring slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawTimestamps {
    pub start: u64,
    pub end: u64,
    pub frequency: u64,
    pub disjoint: bool,
}

/// Converts a D3D11 GPU timestamp interval into nanoseconds, returning `None` for disjoint frames,
/// zero frequency, reversed counters or u64 overflow.
pub const fn ticks_to_ns(start: u64, end: u64, frequency: u64, disjoint: bool) -> Option<u64> {
    if disjoint || frequency == 0 || end < start {
        return None;
    }
    let delta = end - start;
    let ns = (delta as u128 * 1_000_000_000) / (frequency as u128);
    if ns > u64::MAX as u128 {
        None
    } else {
        Some(ns as u64)
    }
}

/// Completed GPU frame timings collected in one non-blocking poll pass.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PollSummary {
    pub gpu_ns: u64,
    pub gpu_frames: u64,
    /// Frames whose clock changed its pace meanwhile.
    pub disjoint: u64,
    pub failed: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum SlotState {
    #[default]
    Free,
    Recording,
    Pending(u64),
}

/// Pure ring-buffer state machine for [`TIMER_RING`] in-flight GPU timestamp query sets.
#[derive(Clone, Debug)]
pub struct TimerRing {
    slots: [SlotState; TIMER_RING],
    next_seq: u64,
}

impl Default for TimerRing {
    fn default() -> Self {
        Self::new()
    }
}

impl TimerRing {
    pub const fn new() -> Self {
        Self {
            slots: [SlotState::Free; TIMER_RING],
            next_seq: 1,
        }
    }

    /// Number of submitted query slots currently awaiting GPU completion.
    pub fn in_flight(&self) -> usize {
        self.slots
            .iter()
            .filter(|s| matches!(s, SlotState::Pending(_)))
            .count()
    }

    /// Whether a slot is currently open between [`Self::begin_slot`] and [`Self::end_slot`].
    pub fn is_recording(&self) -> bool {
        self.slots.contains(&SlotState::Recording)
    }

    /// Claims a free slot to begin recording a frame's GPU timestamps, or returns `None` if a slot
    /// is already recording or all slots are still in flight (skip rather than stall).
    pub fn begin_slot(&mut self) -> Option<usize> {
        if self.is_recording() {
            return None;
        }
        let slot = self.slots.iter().position(|&s| s == SlotState::Free)?;
        self.slots[slot] = SlotState::Recording;
        Some(slot)
    }

    /// Marks `slot` as submitted and awaiting GPU readback. Returns `false` if `slot` was not
    /// actively recording.
    pub fn end_slot(&mut self, slot: usize) -> bool {
        if slot >= TIMER_RING || self.slots[slot] != SlotState::Recording {
            return false;
        }
        self.slots[slot] = SlotState::Pending(self.next_seq);
        self.next_seq += 1;
        true
    }

    fn oldest_pending(&self) -> Option<usize> {
        self.slots
            .iter()
            .enumerate()
            .filter_map(|(i, s)| match *s {
                SlotState::Pending(seq) => Some((i, seq)),
                SlotState::Free | SlotState::Recording => None,
            })
            .min_by_key(|&(_, seq)| seq)
            .map(|(i, _)| i)
    }

    /// Polls pending slots oldest-first without blocking, stopping at the first slot that is not
    /// ready yet. The slots of disjoint, reversed and errored frames are freed as well.
    pub fn poll(
        &mut self,
        mut try_read: impl FnMut(usize) -> QueryPoll<RawTimestamps>,
    ) -> PollSummary {
        let mut summary = PollSummary::default();
        while let Some(slot) = self.oldest_pending() {
            match try_read(slot) {
                QueryPoll::Pending => break,
                QueryPoll::Ready(raw) => {
                    self.slots[slot] = SlotState::Free;
                    if let Some(ns) = ticks_to_ns(raw.start, raw.end, raw.frequency, raw.disjoint) {
                        summary.gpu_ns = summary.gpu_ns.saturating_add(ns);
                        summary.gpu_frames += 1;
                    } else if raw.disjoint {
                        summary.disjoint += 1;
                    } else {
                        summary.failed += 1;
                    }
                }
                QueryPoll::Error(_) => {
                    self.slots[slot] = SlotState::Free;
                    summary.failed += 1;
                }
            }
        }
        summary
    }
}

#[cfg(windows)]
mod sys {
    use windows::Win32::Foundation::{S_FALSE, S_OK};
    use windows::Win32::Graphics::Direct3D11::{
        D3D11_ASYNC_GETDATA_DONOTFLUSH, D3D11_QUERY, D3D11_QUERY_DATA_TIMESTAMP_DISJOINT,
        D3D11_QUERY_DESC, D3D11_QUERY_TIMESTAMP, D3D11_QUERY_TIMESTAMP_DISJOINT,
        ID3D11Asynchronous, ID3D11Device, ID3D11DeviceContext, ID3D11Query,
    };
    use windows::core::{HRESULT, Interface};

    use super::{
        HRESULT_S_FALSE, HRESULT_S_OK, PollSummary, QueryPoll, RawTimestamps, TIMER_RING,
        TimerRing, classify_get_data,
    };
    use crate::stats::COUNTERS;

    const _: () = {
        assert!(HRESULT_S_OK == S_OK.0);
        assert!(HRESULT_S_FALSE == S_FALSE.0);
    };

    struct QuerySlot {
        disjoint: ID3D11Query,
        start: ID3D11Query,
        end: ID3D11Query,
    }

    impl QuerySlot {
        fn new(device: &ID3D11Device) -> Result<Self, String> {
            Ok(Self {
                disjoint: create_query(device, D3D11_QUERY_TIMESTAMP_DISJOINT, "disjoint")?,
                start: create_query(device, D3D11_QUERY_TIMESTAMP, "timestamp-start")?,
                end: create_query(device, D3D11_QUERY_TIMESTAMP, "timestamp-end")?,
            })
        }
    }

    /// Ring of Direct3D 11 timestamp query sets that measures GPU frame execution time without
    /// ever flushing or waiting on the GPU.
    pub struct GpuTimer {
        slots: [QuerySlot; TIMER_RING],
        ring: TimerRing,
    }

    impl GpuTimer {
        pub fn new(device: &ID3D11Device) -> Result<Self, String> {
            let slots = [
                QuerySlot::new(device)?,
                QuerySlot::new(device)?,
                QuerySlot::new(device)?,
                QuerySlot::new(device)?,
            ];
            Ok(Self {
                slots,
                ring: TimerRing::new(),
            })
        }

        pub fn in_flight(&self) -> usize {
            self.ring.in_flight()
        }

        /// Non-blocking poll of any completed slots; does not touch `stats::COUNTERS`.
        pub fn poll(&mut self, context: &ID3D11DeviceContext) -> PollSummary {
            let slots = &self.slots;
            self.ring.poll(|slot| read_slot(context, &slots[slot]))
        }

        /// Non-blocking poll that feeds completed frames into `stats::COUNTERS.gpu_ns` and
        /// `stats::COUNTERS.gpu_frames`.
        pub fn poll_into_counters(&mut self, context: &ID3D11DeviceContext) -> PollSummary {
            let summary = self.poll(context);
            COUNTERS.record_gpu(summary.gpu_ns, summary.gpu_frames);
            summary
        }

        /// Drains any completed slots into `stats::COUNTERS`, then opens a free query slot around
        /// the current frame's GPU work. Returns `None` if every slot is still in flight.
        pub fn begin(&mut self, context: &ID3D11DeviceContext) -> Option<usize> {
            self.poll_into_counters(context);
            let slot = self.ring.begin_slot()?;
            let q = &self.slots[slot];
            // SAFETY: Disjoint queries bracket the frame with `Begin`/`End`; timestamp queries are
            // issued with `End` only per Direct3D 11 rules.
            unsafe {
                context.Begin(&q.disjoint);
                context.End(&q.start);
            }
            Some(slot)
        }

        /// Closes the query slot opened by [`Self::begin`].
        pub fn end(&mut self, context: &ID3D11DeviceContext, slot: usize) {
            if !self.ring.end_slot(slot) {
                return;
            }
            let q = &self.slots[slot];
            // SAFETY: Matches `Begin(&q.disjoint)` from [`Self::begin`].
            unsafe {
                context.End(&q.end);
                context.End(&q.disjoint);
            }
        }
    }

    fn create_query(
        device: &ID3D11Device,
        kind: D3D11_QUERY,
        label: &str,
    ) -> Result<ID3D11Query, String> {
        let desc = D3D11_QUERY_DESC {
            Query: kind,
            MiscFlags: 0,
        };
        let mut query = None;
        // SAFETY: `desc` is a valid `D3D11_QUERY_DESC`.
        unsafe { device.CreateQuery(&desc, Some(&mut query)) }
            .map_err(|e| format!("CreateQuery({label}): {e}"))?;
        query.ok_or_else(|| format!("CreateQuery({label}) returned null"))
    }

    fn read_slot(context: &ID3D11DeviceContext, slot: &QuerySlot) -> QueryPoll<RawTimestamps> {
        let disjoint = match get_query_data::<D3D11_QUERY_DATA_TIMESTAMP_DISJOINT>(
            context,
            &slot.disjoint,
            "disjoint",
        ) {
            QueryPoll::Ready(d) => d,
            QueryPoll::Pending => return QueryPoll::Pending,
            QueryPoll::Error(hr) => return QueryPoll::Error(hr),
        };
        if disjoint.Disjoint.as_bool() || disjoint.Frequency == 0 {
            return QueryPoll::Ready(RawTimestamps {
                start: 0,
                end: 0,
                frequency: disjoint.Frequency,
                disjoint: disjoint.Disjoint.as_bool(),
            });
        }
        let start = match get_query_data::<u64>(context, &slot.start, "timestamp-start") {
            QueryPoll::Ready(t) => t,
            QueryPoll::Pending => return QueryPoll::Pending,
            QueryPoll::Error(hr) => return QueryPoll::Error(hr),
        };
        let end = match get_query_data::<u64>(context, &slot.end, "timestamp-end") {
            QueryPoll::Ready(t) => t,
            QueryPoll::Pending => return QueryPoll::Pending,
            QueryPoll::Error(hr) => return QueryPoll::Error(hr),
        };
        QueryPoll::Ready(RawTimestamps {
            start,
            end,
            frequency: disjoint.Frequency,
            disjoint: false,
        })
    }

    fn get_query_data<T: Default>(
        context: &ID3D11DeviceContext,
        query: &ID3D11Query,
        label: &str,
    ) -> QueryPoll<T> {
        let mut data = T::default();
        let async_query: &ID3D11Asynchronous = query;
        // SAFETY: `ID3D11DeviceContext::GetData` in `windows` 0.62.2 maps `S_FALSE` to `Ok(())`
        // via `HRESULT::ok()`. Call the vtable slot directly so `S_FALSE` stays `Pending` and we
        // never read unpopulated output or stall/flush the GPU.
        let hr: HRESULT = unsafe {
            (Interface::vtable(context).GetData)(
                Interface::as_raw(context),
                Interface::as_raw(async_query),
                (&raw mut data).cast(),
                size_of::<T>() as u32,
                D3D11_ASYNC_GETDATA_DONOTFLUSH.0 as u32,
            )
        };
        let poll = classify_get_data(hr.0, data);
        if let QueryPoll::Error(code) = poll {
            eprintln!(
                "platform-win: GPU timer GetData({label}) failed: 0x{:08X}",
                code as u32
            );
        }
        poll
    }

    #[cfg(test)]
    mod tests {
        use std::time::Duration;

        use super::*;
        use crate::scene::gpu::test_support::{create_offscreen_target, create_warp_device};

        #[test]
        fn warp_gpu_timer_completes_queries_without_stalling() {
            let (device, context, _debug) = create_warp_device();
            let (_target, rtv, _staging) = create_offscreen_target(&device, 64, 64);
            let mut timer = GpuTimer::new(&device).expect("create GpuTimer on WARP");

            let slot = timer.begin(&context).expect("free timer slot");
            unsafe { context.ClearRenderTargetView(&rtv, &[0.0, 0.0, 0.0, 0.0]) };
            timer.end(&context, slot);
            assert_eq!(timer.in_flight(), 1);
            unsafe { context.Flush() };

            let mut total = PollSummary::default();
            for _ in 0..500 {
                let s = timer.poll(&context);
                total.gpu_ns += s.gpu_ns;
                total.gpu_frames += s.gpu_frames;
                total.disjoint += s.disjoint;
                if timer.in_flight() == 0 {
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            assert_eq!(timer.in_flight(), 0, "WARP GPU timer did not finish");
            assert_eq!(total.gpu_frames + total.disjoint, 1);
        }
    }
}

#[cfg(windows)]
pub use sys::GpuTimer;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ticks_to_ns_converts_frequencies_and_rejects_disjoint_or_invalid_inputs() {
        // 1 GHz clock: 1 tick = 1 ns.
        assert_eq!(
            ticks_to_ns(100, 1_600_100, 1_000_000_000, false),
            Some(1_600_000)
        );
        // 12 MHz iGPU clock: 18_000 ticks = 1.5 ms.
        assert_eq!(
            ticks_to_ns(5_000, 23_000, 12_000_000, false),
            Some(1_500_000)
        );
        // Zero delta on a valid non-disjoint query is 0 ns.
        assert_eq!(ticks_to_ns(42, 42, 10_000_000, false), Some(0));
        // Large u64 timestamps near u64::MAX without intermediate overflow.
        let base = u64::MAX - 50_000;
        assert_eq!(
            ticks_to_ns(base, base + 25_000, 25_000_000, false),
            Some(1_000_000)
        );
        // Disjoint, zero frequency, reversed timestamps and >u64::MAX ns are dropped.
        assert_eq!(ticks_to_ns(100, 200, 1_000_000, true), None);
        assert_eq!(ticks_to_ns(100, 200, 0, false), None);
        assert_eq!(ticks_to_ns(200, 100, 1_000_000, false), None);
        assert_eq!(ticks_to_ns(0, u64::MAX, 1, false), None);
    }

    #[test]
    fn get_data_hresult_classification_distinguishes_ready_pending_and_error() {
        assert_eq!(classify_get_data(HRESULT_S_OK, 42u64), QueryPoll::Ready(42));
        assert_eq!(
            classify_get_data(HRESULT_S_FALSE, 42u64),
            QueryPoll::Pending
        );
        let removed = 0x887A_0005_u32 as i32;
        assert_eq!(classify_get_data(removed, 0u64), QueryPoll::Error(removed));
    }

    #[test]
    fn timer_ring_skips_when_full_polls_oldest_first_and_drops_disjoint_frames() {
        let mut ring = TimerRing::new();
        assert_eq!(ring.in_flight(), 0);
        assert!(!ring.is_recording());

        // Fill every slot in the ring.
        let mut acquired = Vec::new();
        for _ in 0..TIMER_RING {
            let slot = ring.begin_slot().expect("slot available");
            assert!(ring.is_recording());
            // Cannot begin a second slot before ending the open one.
            assert_eq!(ring.begin_slot(), None);
            assert!(ring.end_slot(slot));
            assert!(!ring.is_recording());
            acquired.push(slot);
        }
        assert_eq!(acquired, vec![0, 1, 2, 3]);
        assert_eq!(ring.in_flight(), TIMER_RING);
        // Ring full: skips without stalling or overwriting.
        assert_eq!(ring.begin_slot(), None);

        // Oldest slot still pending -> poll stops immediately without inspecting newer slots.
        let mut visited = Vec::new();
        let none_ready = ring.poll(|slot| {
            visited.push(slot);
            QueryPoll::Pending
        });
        assert_eq!(visited, vec![0]);
        assert_eq!(none_ready, PollSummary::default());
        assert_eq!(ring.in_flight(), TIMER_RING);

        // Slot 0 valid (1 ms), slot 1 disjoint, slot 2 error, slot 3 pending.
        visited.clear();
        let summary = ring.poll(|slot| {
            visited.push(slot);
            match slot {
                0 => QueryPoll::Ready(RawTimestamps {
                    start: 1000,
                    end: 2000,
                    frequency: 1_000_000,
                    disjoint: false,
                }),
                1 => QueryPoll::Ready(RawTimestamps {
                    start: 2000,
                    end: 3000,
                    frequency: 1_000_000,
                    disjoint: true,
                }),
                2 => QueryPoll::Error(-1),
                3 => QueryPoll::Pending,
                _ => unreachable!(),
            }
        });
        assert_eq!(visited, vec![0, 1, 2, 3]);
        assert_eq!(
            summary,
            PollSummary {
                gpu_ns: 1_000_000,
                gpu_frames: 1,
                disjoint: 1,
                failed: 1,
            }
        );
        assert_eq!(ring.in_flight(), 1);

        // Freed slots are immediately reusable while slot 3 stays untouched in flight.
        let reused = ring.begin_slot().expect("freed slot reused");
        assert_eq!(reused, 0);
        assert!(ring.end_slot(reused));
        assert_eq!(ring.in_flight(), 2);

        // Next poll visits slot 3 (older) before slot 0 (reused, newer).
        visited.clear();
        let final_summary = ring.poll(|slot| {
            visited.push(slot);
            QueryPoll::Ready(RawTimestamps {
                start: 0,
                end: 500,
                frequency: 1_000_000,
                disjoint: false,
            })
        });
        assert_eq!(visited, vec![3, 0]);
        assert_eq!(
            final_summary,
            PollSummary {
                gpu_ns: 1_000_000,
                gpu_frames: 2,
                ..Default::default()
            }
        );
        assert_eq!(ring.in_flight(), 0);
    }
}
