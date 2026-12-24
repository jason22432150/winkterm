//! Controller-side accounting primitives; no process or sandbox is launched.
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BudgetFault {
    OutputLimit,
    StartupDeadline,
    IdleDeadline,
    RunDeadline,
    ClockRegression,
    InvalidLimits,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputStream {
    Stdout,
    Stderr,
}

/// Per-run cumulative limits, not a rate limiter or an OS resource quota.
/// Protocol bytes are never truncated or retained by this accounting layer.
#[derive(Debug)]
pub struct OutputBudget {
    remaining_stdout: usize,
    remaining_stderr: usize,
    remaining_total: usize,
    faulted: bool,
}

impl OutputBudget {
    pub fn new(stdout: usize, stderr: usize, total: usize) -> Result<Self, BudgetFault> {
        if stdout == 0 || stderr == 0 || total == 0 {
            return Err(BudgetFault::InvalidLimits);
        }
        Ok(Self {
            remaining_stdout: stdout,
            remaining_stderr: stderr,
            remaining_total: total,
            faulted: false,
        })
    }

    /// Charge before forwarding a chunk. A breach is sticky; no subsequent
    /// bytes may be admitted, even on the other stream.
    pub fn charge(&mut self, stream: OutputStream, bytes: usize) -> Result<(), BudgetFault> {
        let remaining = match stream {
            OutputStream::Stdout => &mut self.remaining_stdout,
            OutputStream::Stderr => &mut self.remaining_stderr,
        };
        if self.faulted || bytes > *remaining || bytes > self.remaining_total {
            self.faulted = true;
            return Err(BudgetFault::OutputLimit);
        }
        *remaining -= bytes;
        self.remaining_total -= bytes;
        Ok(())
    }
}

/// Monotonic startup, idle and absolute run deadlines. Only validated
/// controller-observed activity may refresh idle time; raw bytes cannot.
#[derive(Debug)]
pub struct RunDeadlines {
    started: Instant,
    last_activity: Instant,
    last_observed: Instant,
    startup: Duration,
    idle: Duration,
    run: Duration,
    ready: bool,
    fault: Option<BudgetFault>,
}

impl RunDeadlines {
    pub fn new(now: Instant, startup: Duration, idle: Duration, run: Duration) -> Result<Self, BudgetFault> {
        if startup.is_zero() || idle.is_zero() || run.is_zero() || startup > run {
            return Err(BudgetFault::InvalidLimits);
        }
        Ok(Self {
            started: now,
            last_activity: now,
            last_observed: now,
            startup,
            idle,
            run,
            ready: false,
            fault: None,
        })
    }

    pub fn check(&mut self, now: Instant) -> Result<(), BudgetFault> {
        if let Some(fault) = self.fault {
            return Err(fault);
        }
        let fault = if now < self.last_observed {
            Some(BudgetFault::ClockRegression)
        } else if now.duration_since(self.started) >= self.run {
            Some(BudgetFault::RunDeadline)
        } else if !self.ready && now.duration_since(self.started) >= self.startup {
            Some(BudgetFault::StartupDeadline)
        } else if self.ready && now.duration_since(self.last_activity) >= self.idle {
            Some(BudgetFault::IdleDeadline)
        } else {
            None
        };
        self.fault = fault;
        if let Some(fault) = fault {
            return Err(fault);
        }
        self.last_observed = now;
        Ok(())
    }

    pub fn mark_ready(&mut self, now: Instant) -> Result<(), BudgetFault> {
        self.check(now)?;
        if !self.ready {
            self.ready = true;
            self.last_activity = now;
        }
        Ok(())
    }

    pub fn validated_activity(&mut self, now: Instant) -> Result<(), BudgetFault> {
        self.check(now)?;
        if self.ready {
            self.last_activity = now;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn seconds(n: u64) -> Duration { Duration::from_secs(n) }
    fn deadlines(t: Instant) -> RunDeadlines {
        RunDeadlines::new(t, seconds(5), seconds(3), seconds(10)).unwrap()
    }
    #[test]
    fn exact_output_limit_then_sticky_fault() {
        let mut b = OutputBudget::new(4, 4, 6).unwrap();
        assert_eq!(b.charge(OutputStream::Stdout, 4), Ok(()));
        assert_eq!(b.charge(OutputStream::Stderr, 2), Ok(()));
        assert_eq!(b.charge(OutputStream::Stderr, 1), Err(BudgetFault::OutputLimit));
        assert_eq!(b.charge(OutputStream::Stdout, 0), Err(BudgetFault::OutputLimit));
    }
    #[test]
    fn stream_limit_independent_of_total() {
        let mut b = OutputBudget::new(2, 9, 10).unwrap();
        assert_eq!(b.charge(OutputStream::Stdout, usize::MAX), Err(BudgetFault::OutputLimit));
        assert_eq!(b.charge(OutputStream::Stderr, 1), Err(BudgetFault::OutputLimit));
    }
    #[test]
    fn zero_limits_rejected() {
        assert!(matches!(OutputBudget::new(0, 1, 1), Err(BudgetFault::InvalidLimits)));
        assert!(matches!(RunDeadlines::new(Instant::now(), seconds(2), seconds(1), seconds(1)), Err(BudgetFault::InvalidLimits)));
    }
    #[test]
    fn startup_cannot_be_extended_by_activity() {
        let t = Instant::now();
        let mut d = deadlines(t);
        d.validated_activity(t + seconds(4)).unwrap();
        assert_eq!(d.mark_ready(t + seconds(5)), Err(BudgetFault::StartupDeadline));
        assert_eq!(d.check(t + seconds(6)), Err(BudgetFault::StartupDeadline));
    }
    #[test]
    fn idle_expiry_cannot_be_revived() {
        let t = Instant::now();
        let mut d = deadlines(t);
        d.mark_ready(t + seconds(1)).unwrap();
        d.validated_activity(t + seconds(3)).unwrap();
        assert_eq!(d.validated_activity(t + seconds(6)), Err(BudgetFault::IdleDeadline));
    }
    #[test]
    fn repeated_ready_does_not_refresh_idle() {
        let t = Instant::now();
        let mut d = deadlines(t);
        d.mark_ready(t).unwrap();
        d.mark_ready(t + seconds(2)).unwrap();
        assert_eq!(d.check(t + seconds(3)), Err(BudgetFault::IdleDeadline));
    }
    #[test]
    fn absolute_deadline_survives_activity() {
        let t = Instant::now();
        let mut d = deadlines(t);
        d.mark_ready(t).unwrap();
        for n in [2, 4, 6, 8] {
            d.validated_activity(t + seconds(n)).unwrap();
        }
        assert_eq!(d.check(t + seconds(10)), Err(BudgetFault::RunDeadline));
    }
    #[test]
    fn clock_regression_fails_closed() {
        let t = Instant::now();
        let mut d = deadlines(t);
        d.check(t + seconds(1)).unwrap();
        assert_eq!(d.check(t), Err(BudgetFault::ClockRegression));
    }
}
