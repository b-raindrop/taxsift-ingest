//! 실행 한 번의 진단 기록. 전송 wrapper와 클라이언트가 쓰고 CLI가 읽어 출력의 `diagnostics`로 낸다.

use std::cell::RefCell;

/// 출력 계약 `diagnostics.cache`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CacheState {
    Hit,
    Miss,
    Partial,
    Bypass,
    Unavailable,
    None,
}

impl CacheState {
    pub fn as_str(self) -> &'static str {
        match self {
            CacheState::Hit => "hit",
            CacheState::Miss => "miss",
            CacheState::Partial => "partial",
            CacheState::Bypass => "bypass",
            CacheState::Unavailable => "unavailable",
            CacheState::None => "none",
        }
    }
}

/// 읽기 하나가 캐시를 거치지 못하고 네트워크로 간 이유.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetworkRead {
    /// 캐시를 찾았지만 없거나 만료됐다.
    Miss,
    /// `--no-cache`.
    Bypass,
    /// 캐시를 열거나 읽지 못했다.
    Unavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Snapshot {
    pub requests: u32,
    pub retries: u32,
    pub cache: CacheState,
    /// 쓴 자료를 원천에서 받은 시각 가운데 가장 이른 것(UNIX 밀리초). 원천을 읽지 않았으면 `None`.
    pub earliest_fetch_ms: Option<i64>,
}

#[derive(Default)]
struct State {
    requests: u32,
    retries: u32,
    hits: u32,
    misses: u32,
    bypass: bool,
    unavailable: bool,
    earliest_fetch_ms: Option<i64>,
    last_sent_ms: Option<i64>,
}

#[derive(Default)]
pub struct Diagnostics {
    state: RefCell<State>,
}

impl Diagnostics {
    pub fn new() -> Self {
        Self::default()
    }

    /// 네트워크 시도 한 번(재시도 포함).
    pub fn record_request(&self) {
        self.state.borrow_mut().requests += 1;
    }

    pub fn record_retry(&self) {
        self.state.borrow_mut().retries += 1;
    }

    /// 캐시에서 읽었다. `stored_at_ms`는 그 자료를 원천에서 처음 받은 시각이다.
    pub fn record_hit(&self, stored_at_ms: i64) {
        let mut state = self.state.borrow_mut();
        state.hits += 1;
        earliest(&mut state, stored_at_ms);
    }

    /// 읽기 하나가 네트워크로 가야 한다.
    pub fn record_network_read(&self, why: NetworkRead) {
        let mut state = self.state.borrow_mut();
        match why {
            NetworkRead::Miss => state.misses += 1,
            NetworkRead::Bypass => state.bypass = true,
            NetworkRead::Unavailable => state.unavailable = true,
        }
    }

    /// 네트워크로 받은 자료를 원천에 실제로 요청한 시각(`retrieved_at`에 쓴다).
    pub fn record_fetch_time(&self, fetched_at_ms: i64) {
        earliest(&mut self.state.borrow_mut(), fetched_at_ms);
    }

    /// 네트워크 시도를 실제로 내보낸 시각. 간격 대기와 재시도 대기가 끝난 뒤의 시각이다.
    pub fn record_sent(&self, sent_at_ms: i64) {
        self.state.borrow_mut().last_sent_ms = Some(sent_at_ms);
    }

    /// 가장 최근 시도를 내보낸 시각.
    pub fn last_sent_ms(&self) -> Option<i64> {
        self.state.borrow().last_sent_ms
    }

    /// 캐시를 열 수 없거나 쓰기·간격 예약에 실패했다. 명령은 캐시 없이 계속한다.
    pub fn mark_unavailable(&self) {
        self.state.borrow_mut().unavailable = true;
    }

    pub fn snapshot(&self) -> Snapshot {
        let state = self.state.borrow();
        let cache = if state.bypass {
            CacheState::Bypass
        } else if state.unavailable {
            CacheState::Unavailable
        } else {
            match (state.hits > 0, state.misses > 0) {
                (true, true) => CacheState::Partial,
                (true, false) => CacheState::Hit,
                (false, true) => CacheState::Miss,
                (false, false) => CacheState::None,
            }
        };
        Snapshot {
            requests: state.requests,
            retries: state.retries,
            cache,
            earliest_fetch_ms: state.earliest_fetch_ms,
        }
    }
}

fn earliest(state: &mut State, at_ms: i64) {
    state.earliest_fetch_ms = Some(state.earliest_fetch_ms.map_or(at_ms, |e| e.min(at_ms)));
}
