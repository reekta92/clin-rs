//! Shared lifecycle for cancellable HTTP work; callers own destination policies.
use crate::operation::{ErrorCode, OperationError};
use anyhow::{Result, ensure};
use std::{
    future::Future,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

pub(crate) fn run<T>(
    cancelled: &AtomicBool,
    timeout: Duration,
    work: impl Future<Output = Result<T>>,
) -> Result<T> {
    ensure!(
        !cancelled.load(Ordering::Relaxed),
        OperationError::new(ErrorCode::Interrupted, "HTTP request cancelled")
    );
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let deadline = Instant::now() + timeout;
    let result = runtime.block_on(async {
        let mut work = std::pin::pin!(work);
        let check = || {
            ensure!(
                !cancelled.load(Ordering::Relaxed),
                OperationError::new(ErrorCode::Interrupted, "HTTP request cancelled")
            );
            ensure!(
                Instant::now() < deadline,
                OperationError::new(ErrorCode::Timeout, "HTTP request timed out")
            );
            Ok(())
        };
        let mut guarded = std::pin::pin!(std::future::poll_fn(|context| {
            if let Err(error) = check() {
                return std::task::Poll::Ready(Err(error));
            }
            work.as_mut()
                .poll(context)
                .map(|result| result.and_then(|value| check().map(|()| value)))
        }));
        loop {
            if let Ok(result) =
                tokio::time::timeout(Duration::from_millis(10), guarded.as_mut()).await
            {
                return result;
            }
        }
    });
    runtime.shutdown_timeout(Duration::from_millis(10));
    result
}

pub(crate) async fn read_bounded(mut response: reqwest::Response, limit: usize) -> Result<Vec<u8>> {
    ensure!(
        response
            .content_length()
            .is_none_or(|len| len <= limit as u64),
        OperationError::new(
            ErrorCode::InvalidInput,
            format!("HTTP response exceeds {limit} bytes")
        )
    );
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(reqwest::Error::without_url)?
    {
        ensure!(
            chunk.len() <= limit - bytes.len(),
            OperationError::new(
                ErrorCode::InvalidInput,
                format!("HTTP response exceeds {limit} bytes")
            )
        );
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expired_work_cannot_continue_after_yielding_or_report_late_success() {
        for yields in [true, false] {
            let continued = AtomicBool::new(false);
            let error = run(&AtomicBool::new(false), Duration::from_millis(10), async {
                std::thread::sleep(Duration::from_millis(20));
                if yields {
                    tokio::task::yield_now().await;
                }
                continued.store(true, Ordering::Relaxed);
                Ok(())
            })
            .unwrap_err();
            assert_eq!(crate::operation::error_code(&error), ErrorCode::Timeout);
            assert_eq!(continued.load(Ordering::Relaxed), !yields);
        }
    }

    #[test]
    fn pending_http_work_can_time_out_or_be_cancelled() {
        let cancelled = AtomicBool::new(false);
        let started = Instant::now();
        let error = run(
            &cancelled,
            Duration::from_millis(20),
            std::future::pending::<Result<()>>(),
        )
        .unwrap_err();
        assert!(error.to_string().contains("timed out"));
        assert_eq!(crate::operation::error_code(&error), ErrorCode::Timeout);
        assert!(started.elapsed() < Duration::from_secs(1));
        std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(20));
                cancelled.store(true, Ordering::Relaxed);
            });
            let error = run(
                &cancelled,
                Duration::from_secs(2),
                std::future::pending::<Result<()>>(),
            )
            .unwrap_err();
            assert!(error.to_string().contains("cancelled"));
            assert_eq!(crate::operation::error_code(&error), ErrorCode::Interrupted);
        });
    }
}
