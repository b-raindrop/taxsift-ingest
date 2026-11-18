//! 실행 한 번이 쓰는 공용 도구를 한곳에 묶는다. 전송 wrapper(예산 → 재시도 → 간격), 캐시 파일 핸들,
//! 진단 기록이 같은 시계·대기·예산을 보게 해서 CLI가 조립 순서를 틀리지 않게 한다.

use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use crate::cache::{CacheOptions, ClientCache, StoreHandle, ThrottleTransport};
use crate::diagnostics::{Diagnostics, Snapshot};
use crate::http::{BudgetTransport, RetryTransport, RunBudget, Transport};
use crate::model::Source;
use crate::runtime::{Clock, Jitter, Sleeper};

pub struct Session {
    clock: Rc<dyn Clock>,
    monotonic: Rc<dyn Clock>,
    sleeper: Rc<dyn Sleeper>,
    jitter: Rc<dyn Jitter>,
    diagnostics: Rc<Diagnostics>,
    budget: Rc<RunBudget>,
    store: Rc<StoreHandle>,
    started_ms: i64,
}

impl Session {
    /// `cache_path`가 `None`이면 캐시 없이 동작한다. `clock`은 벽시계(캐시 시각, 요청 간격, `retrieved_at`),
    /// `monotonic`은 실행 시간 예산과 경과 시간에 쓰는 단조 시계다.
    pub fn new(
        clock: Rc<dyn Clock>,
        monotonic: Rc<dyn Clock>,
        sleeper: Rc<dyn Sleeper>,
        jitter: Rc<dyn Jitter>,
        cache_path: Option<PathBuf>,
        options: CacheOptions,
    ) -> Self {
        let diagnostics = Rc::new(Diagnostics::new());
        // 실행 시간 예산은 경과 시간만 보므로 단조 시계로 센다. 벽시계가 뒤로 가도 예산이 늘지 않는다.
        let budget = Rc::new(RunBudget::standard(Rc::clone(&monotonic)));
        let store = Rc::new(StoreHandle::new(
            cache_path,
            options,
            Rc::clone(&clock),
            Rc::clone(&diagnostics),
        ));
        let started_ms = monotonic.now_ms();
        Self {
            clock,
            monotonic,
            sleeper,
            jitter,
            diagnostics,
            budget,
            store,
            started_ms,
        }
    }

    /// 네트워크 쪽 전송을 감싼다. 시도마다 재시도 → 예산 → 간격 → 실제 전송 순으로 지난다.
    /// 재시도한 시도도 예산을 쓰고 간격 예약을 받는다.
    pub fn transport<T: Transport>(
        &self,
        inner: T,
        source: Source,
        min_interval: Duration,
    ) -> RetryTransport<BudgetTransport<ThrottleTransport<T>>> {
        let throttled = ThrottleTransport::new(
            inner,
            source,
            min_interval,
            Rc::clone(&self.store),
            Rc::clone(&self.clock),
            Rc::clone(&self.sleeper),
            Rc::clone(&self.diagnostics),
            Rc::clone(&self.budget),
        );
        let budgeted = BudgetTransport::new(
            throttled,
            Rc::clone(&self.budget),
            Rc::clone(&self.diagnostics),
        );
        RetryTransport::new(
            budgeted,
            Rc::clone(&self.sleeper),
            Rc::clone(&self.jitter),
            Rc::clone(&self.budget),
            Rc::clone(&self.diagnostics),
        )
    }

    /// 클라이언트가 읽기 전에 보는 캐시. `bypass`면 읽기를 건너뛰고 새 결과만 쓴다.
    pub fn client_cache(&self, bypass: bool) -> Rc<ClientCache> {
        Rc::new(ClientCache::new(
            Rc::clone(&self.store),
            Rc::clone(&self.clock),
            Rc::clone(&self.diagnostics),
            bypass,
        ))
    }

    /// 이번 실행의 진단 기록. 캐시를 거치지 않는 클라이언트(법령)가 받은 시각을 남기는 데 쓴다.
    pub fn diagnostics(&self) -> Rc<Diagnostics> {
        Rc::clone(&self.diagnostics)
    }

    pub fn snapshot(&self) -> Snapshot {
        self.diagnostics.snapshot()
    }

    /// 실행을 시작한 뒤 지난 시간(밀리초). 단조 시계로 센다.
    pub fn elapsed_ms(&self) -> u64 {
        u64::try_from(self.monotonic.now_ms().saturating_sub(self.started_ms)).unwrap_or(0)
    }

    /// 출력의 `retrieved_at`. 쓴 자료를 원천에서 받은 가장 이른 시각이고, 읽은 자료가 없으면 지금이다.
    pub fn retrieved_at_ms(&self) -> i64 {
        self.snapshot()
            .earliest_fetch_ms
            .unwrap_or_else(|| self.clock.now_ms())
    }
}
