//! 시간·대기·난수. 재시도·예산·간격·캐시 만료가 모두 이 세 trait을 거치므로,
//! 시험은 가짜를 넣어 실제로 자거나 기다리지 않고 결정적으로 확인한다.

use std::cell::Cell;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// 밀리초 시각. 벽시계(`SystemClock`, UNIX 시각)와 단조 시계(`MonotonicClock`, 실행 시작부터)가 있다.
pub trait Clock {
    fn now_ms(&self) -> i64;
}

pub trait Sleeper {
    fn sleep(&self, duration: Duration);
}

/// 재시도 대기에 섞는 무작위 값.
pub trait Jitter {
    /// `0..=max`의 값 하나.
    fn up_to(&self, max: u64) -> u64;
}

pub struct SystemClock;

impl Clock for SystemClock {
    fn now_ms(&self) -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
    }
}

/// 뒤로 가지 않는 시계. 만든 때부터 흐른 밀리초다. 실행 시간 예산처럼 경과 시간만 볼 때 쓴다
/// (벽시계는 사용자가 바꾸거나 동기화되며 뒤로 갈 수 있다).
pub struct MonotonicClock(Instant);

impl MonotonicClock {
    pub fn new() -> Self {
        Self(Instant::now())
    }
}

impl Default for MonotonicClock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for MonotonicClock {
    fn now_ms(&self) -> i64 {
        i64::try_from(self.0.elapsed().as_millis()).unwrap_or(i64::MAX)
    }
}

pub struct ThreadSleeper;

impl Sleeper for ThreadSleeper {
    fn sleep(&self, duration: Duration) {
        std::thread::sleep(duration);
    }
}

/// 암호용이 아닌 xorshift 난수. 재시도 대기를 프로세스끼리 흩는 데만 쓴다.
pub struct SystemJitter {
    state: Cell<u64>,
}

impl SystemJitter {
    pub fn new() -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos() as u64);
        let seed = nanos ^ (u64::from(std::process::id()) << 32) ^ 0x9E37_79B9_7F4A_7C15;
        Self {
            // xorshift는 0이 고정점이다.
            state: Cell::new(seed.max(1)),
        }
    }
}

impl Default for SystemJitter {
    fn default() -> Self {
        Self::new()
    }
}

impl Jitter for SystemJitter {
    fn up_to(&self, max: u64) -> u64 {
        let mut x = self.state.get();
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.state.set(x);
        match max.checked_add(1) {
            Some(range) => x % range,
            None => x,
        }
    }
}
