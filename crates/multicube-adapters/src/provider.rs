use futures::{stream, Future, StreamExt};
use serde::{Deserialize, Serialize};
use std::{pin::Pin, time::Duration};
use tokio::time::{timeout, Instant};

/// Stable, non-secret description of one configured retrieval provider.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProviderDescriptor {
    pub id: String,
    pub priority: i32,
    pub required: bool,
    pub timeout_ms: u64,
}

/// Failure categories are deliberately bounded. Provider error bodies and URLs are never
/// copied into the public execution response because they can contain secrets or PII.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ProviderFailureKind {
    Timeout,
    Unavailable,
    Unauthorized,
    InvalidResponse,
    Configuration,
    Internal,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ProviderExecutionStatus {
    Completed,
    Failed,
    TimedOut,
    Skipped,
    Unauthorized,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderExecution<T> {
    pub provider_id: String,
    pub priority: i32,
    pub status: ProviderExecutionStatus,
    pub elapsed_ms: u128,
    pub item_count: usize,
    pub failure: Option<ProviderFailureKind>,
    pub items: Vec<T>,
}

pub type ProviderFuture<T> =
    Pin<Box<dyn Future<Output = Result<Vec<T>, ProviderFailureKind>> + Send + 'static>>;

/// Execute a pre-authorized set of providers with bounded concurrency and per-provider
/// deadlines. The caller MUST enforce caller/source ACLs before constructing tasks.
/// Results are returned in deterministic priority/id order, not completion order.
pub async fn run_bounded<T: Send + 'static>(
    tasks: Vec<(ProviderDescriptor, ProviderFuture<T>)>,
    max_parallel: usize,
) -> Vec<ProviderExecution<T>> {
    if tasks.is_empty() {
        return Vec::new();
    }
    let concurrency = max_parallel.max(1);
    let mut results = stream::iter(tasks.into_iter().map(|(descriptor, future)| async move {
        let started = Instant::now();
        let deadline = Duration::from_millis(descriptor.timeout_ms.max(1));
        let result = timeout(deadline, future).await;
        let elapsed_ms = started.elapsed().as_millis();
        match result {
            Ok(Ok(items)) => {
                let item_count = items.len();
                ProviderExecution {
                    provider_id: descriptor.id,
                    priority: descriptor.priority,
                    status: ProviderExecutionStatus::Completed,
                    elapsed_ms,
                    item_count,
                    failure: None,
                    items,
                }
            }
            Ok(Err(failure)) => ProviderExecution {
                provider_id: descriptor.id,
                priority: descriptor.priority,
                status: if failure == ProviderFailureKind::Unauthorized {
                    ProviderExecutionStatus::Unauthorized
                } else {
                    ProviderExecutionStatus::Failed
                },
                elapsed_ms,
                item_count: 0,
                failure: Some(failure),
                items: Vec::new(),
            },
            Err(_) => ProviderExecution {
                provider_id: descriptor.id,
                priority: descriptor.priority,
                status: ProviderExecutionStatus::TimedOut,
                elapsed_ms,
                item_count: 0,
                failure: Some(ProviderFailureKind::Timeout),
                items: Vec::new(),
            },
        }
    }))
    .buffer_unordered(concurrency)
    .collect::<Vec<_>>()
    .await;

    results.sort_by(|a, b| {
        a.priority
            .cmp(&b.priority)
            .then(a.provider_id.cmp(&b.provider_id))
    });
    results
}

#[cfg(test)]
mod tests {
    use super::*;

    fn descriptor(id: &str, priority: i32, timeout_ms: u64) -> ProviderDescriptor {
        ProviderDescriptor {
            id: id.into(),
            priority,
            required: false,
            timeout_ms,
        }
    }

    #[tokio::test]
    async fn records_success_and_failure_without_aborting_other_providers() {
        let tasks: Vec<(ProviderDescriptor, ProviderFuture<&'static str>)> = vec![
            (
                descriptor("b", 20, 500),
                Box::pin(async { Ok(vec!["evidence"]) }),
            ),
            (
                descriptor("a", 10, 500),
                Box::pin(async { Err(ProviderFailureKind::Unavailable) }),
            ),
        ];
        let results = run_bounded(tasks, 2).await;
        assert_eq!(results.len(), 2);
        assert_eq!(results[0].provider_id, "a");
        assert_eq!(results[0].status, ProviderExecutionStatus::Failed);
        assert_eq!(results[1].status, ProviderExecutionStatus::Completed);
        assert_eq!(results[1].item_count, 1);
    }

    #[tokio::test]
    async fn provider_timeout_is_reported_independently() {
        let tasks: Vec<(ProviderDescriptor, ProviderFuture<&'static str>)> = vec![(
            descriptor("slow", 1, 1),
            Box::pin(async {
                tokio::time::sleep(Duration::from_millis(25)).await;
                Ok(vec!["late"])
            }),
        )];
        let results = run_bounded(tasks, 1).await;
        assert_eq!(results[0].status, ProviderExecutionStatus::TimedOut);
        assert_eq!(results[0].failure, Some(ProviderFailureKind::Timeout));
    }

    #[tokio::test]
    async fn zero_parallelism_is_safely_clamped_to_one() {
        let tasks: Vec<(ProviderDescriptor, ProviderFuture<u8>)> =
            vec![(descriptor("one", 1, 100), Box::pin(async { Ok(vec![1]) }))];
        assert_eq!(run_bounded(tasks, 0).await[0].items, vec![1]);
    }
}
