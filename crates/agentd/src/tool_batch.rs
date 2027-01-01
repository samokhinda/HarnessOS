//! A3 deterministic batch scheduler for tool calls.
//!
//! Tool calls in one model step keep model order in the result vector, but
//! calls explicitly marked `concurrency_safe` may overlap in a bounded pool.
//! Every exclusive call is a barrier: no parallel call from the same batch
//! starts until it settles. Abort stops replenishment and returns synthetic
//! results for calls that were never started, so transcript order stays valid.

use harnessos_toolhub::{codes, ToolError, ToolResult};
use serde_json::Value;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::thread;

/// Default bounded pool for concurrency-safe calls.
pub const DEFAULT_MAX_PARALLEL: usize = 10;

/// One admitted call in a batch.
#[derive(Debug, Clone)]
pub struct ToolCall {
    /// Correlation id (provider id when available, else a synthetic hash).
    pub id: String,
    /// Provider-assigned tool call id, when the model supplied one.
    pub call_id: Option<String>,
    pub name: String,
    pub arguments: Value,
    pub concurrency_safe: bool,
}

impl ToolCall {
    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        arguments: Value,
        concurrency_safe: bool,
    ) -> Self {
        Self {
            id: id.into(),
            call_id: None,
            name: name.into(),
            arguments,
            concurrency_safe,
        }
    }

    /// Build a call from the A0 definition table.
    pub fn from_definition(id: impl Into<String>, name: &str, arguments: Value) -> Self {
        let concurrency_safe = harnessos_toolhub::definition(name)
            .map(|definition| definition.concurrency_safe)
            .unwrap_or(false);
        Self::new(id, name, arguments, concurrency_safe)
    }
}

/// One settled (or skipped) call, always in the input order.
#[derive(Debug, Clone)]
pub struct ToolBatchResult {
    pub id: String,
    pub name: String,
    pub result: Result<ToolResult, String>,
}

/// Bounded scheduler; callers provide the actual executor so approval,
/// sandbox and observation remain in the agent loop.
#[derive(Debug, Clone)]
pub struct ToolBatchScheduler {
    max_parallel: usize,
}

impl Default for ToolBatchScheduler {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_PARALLEL)
    }
}

impl ToolBatchScheduler {
    pub fn new(max_parallel: usize) -> Self {
        Self {
            max_parallel: max_parallel.max(1),
        }
    }

    /// Run calls in model order. `execute` may run concurrently only for
    /// `concurrency_safe` calls; it must be thread-safe.
    pub fn run<F>(&self, calls: &[ToolCall], abort: &AtomicBool, execute: F) -> Vec<ToolBatchResult>
    where
        F: Fn(&ToolCall) -> Result<ToolResult, String> + Sync,
    {
        let mut results: Vec<Option<ToolBatchResult>> = Vec::with_capacity(calls.len());
        results.resize_with(calls.len(), || None);
        let mut index = 0usize;
        while index < calls.len() {
            if abort.load(Ordering::SeqCst) {
                for (offset, call) in calls[index..].iter().enumerate() {
                    results[index + offset] = Some(aborted(call));
                }
                break;
            }
            if !calls[index].concurrency_safe {
                results[index] = Some(execute_one(&calls[index], &execute));
                index += 1;
                continue;
            }
            let start = index;
            while index < calls.len() && calls[index].concurrency_safe {
                index += 1;
            }
            run_parallel(
                &calls[start..index],
                self.max_parallel,
                abort,
                &execute,
                &mut results[start..index],
            );
        }
        results
            .into_iter()
            .enumerate()
            .map(|(slot, value)| value.unwrap_or_else(|| aborted(&calls[slot])))
            .collect()
    }
}

fn execute_one<F>(call: &ToolCall, execute: &F) -> ToolBatchResult
where
    F: Fn(&ToolCall) -> Result<ToolResult, String>,
{
    ToolBatchResult {
        id: call.id.clone(),
        name: call.name.clone(),
        result: execute(call),
    }
}

fn run_parallel<F>(
    group: &[ToolCall],
    max_parallel: usize,
    abort: &AtomicBool,
    execute: &F,
    slots: &mut [Option<ToolBatchResult>],
) where
    F: Fn(&ToolCall) -> Result<ToolResult, String> + Sync,
{
    let next = AtomicUsize::new(0);
    let slots = Mutex::new(slots);
    thread::scope(|scope| {
        let workers = group.len().min(max_parallel);
        for _ in 0..workers {
            scope.spawn(|| loop {
                let index = next.fetch_add(1, Ordering::SeqCst);
                if index >= group.len() {
                    break;
                }
                let call = &group[index];
                let result = if abort.load(Ordering::SeqCst) {
                    aborted(call)
                } else {
                    execute_one(call, execute)
                };
                let mut guard = slots
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                guard[index] = Some(result);
            });
        }
    });
}

fn aborted(call: &ToolCall) -> ToolBatchResult {
    ToolBatchResult {
        id: call.id.clone(),
        name: call.name.clone(),
        result: Ok(ToolResult::failure(ToolError::new(
            codes::ABORTED,
            "tool batch aborted",
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::time::Duration;

    fn call(id: &str, safe: bool) -> ToolCall {
        ToolCall::new(id, "calc", serde_json::json!({"expression":"1+1"}), safe)
    }

    #[test]
    fn parallel_calls_overlap_and_keep_model_order() {
        let scheduler = ToolBatchScheduler::new(2);
        let abort = AtomicBool::new(false);
        let active = AtomicUsize::new(0);
        let peak = AtomicUsize::new(0);
        let calls = vec![call("a", true), call("b", true)];
        let results = scheduler.run(&calls, &abort, |_call| {
            let now = active.fetch_add(1, Ordering::SeqCst) + 1;
            peak.fetch_max(now, Ordering::SeqCst);
            thread::sleep(Duration::from_millis(30));
            active.fetch_sub(1, Ordering::SeqCst);
            Ok(ToolResult::text("ok"))
        });
        assert_eq!(results.len(), 2);
        assert_eq!(results[0].id, "a");
        assert_eq!(results[1].id, "b");
        assert!(peak.load(Ordering::SeqCst) >= 2, "calls did not overlap");
    }

    #[test]
    fn exclusive_call_is_a_barrier() {
        let scheduler = ToolBatchScheduler::new(2);
        let abort = AtomicBool::new(false);
        let active = AtomicUsize::new(0);
        let saw_overlap = AtomicBool::new(false);
        let calls = vec![
            call("safe-before", true),
            call("exclusive", false),
            call("safe-after", true),
        ];
        let results = scheduler.run(&calls, &abort, |_call| {
            if active.fetch_add(1, Ordering::SeqCst) > 0 {
                saw_overlap.store(true, Ordering::SeqCst);
            }
            thread::sleep(Duration::from_millis(10));
            active.fetch_sub(1, Ordering::SeqCst);
            Ok(ToolResult::text("ok"))
        });
        assert_eq!(results.len(), 3);
        assert!(!saw_overlap.load(Ordering::SeqCst));
    }

    #[test]
    fn abort_settles_skipped_calls() {
        let scheduler = ToolBatchScheduler::new(2);
        let abort = AtomicBool::new(true);
        let calls = vec![call("a", true), call("b", true)];
        let results = scheduler.run(&calls, &abort, |_call| Ok(ToolResult::text("ok")));
        assert!(results.iter().all(|result| {
            matches!(&result.result, Ok(value) if value.error.as_ref().map(|e| e.code) == Some(codes::ABORTED))
        }));
    }
}
